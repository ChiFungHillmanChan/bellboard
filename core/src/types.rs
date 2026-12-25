use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Busy,
    Idle,
    Waiting,
    Shell,
    Blocked,
    /// Running, by a tool that does not say what it is doing.
    Open,
    Unknown,
}

impl Status {
    pub fn parse(text: &str) -> Status {
        match text {
            // Background sessions say "working" where the others say "busy".
            "busy" | "working" => Status::Busy,
            "idle" => Status::Idle,
            "waiting" => Status::Waiting,
            "shell" => Status::Shell,
            "blocked" => Status::Blocked,
            _ => Status::Unknown,
        }
    }
}

/// Where a list of sessions came from, best first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    Files,
    Cli,
    None,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Doing {
    pub text: String,
    /// Milliseconds since 1970.
    pub at: Option<i64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum SubagentState {
    Running,
    Quiet,
    Finished,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Subagent {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub description: String,
    pub model: String,
    pub state: SubagentState,
    pub last_at: Option<i64>,
    pub doing: Option<Doing>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Session {
    /// The id of its tool in `tools::TOOLS`.
    pub tool: &'static str,
    /// Unique on the board, and the same for as long as the session lives.
    pub key: String,
    pub pid: Option<u32>,
    pub session_id: Option<String>,
    pub name: String,
    pub cwd: String,
    pub kind: String,
    pub status: Status,
    pub waiting_for: Option<String>,
    pub started_at: Option<i64>,
    pub doing: Option<Doing>,
    pub subagents: Vec<Subagent>,
    pub subagent_total: usize,
    pub subagent_running: usize,
    pub source: Source,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ProjectGroup {
    pub root: String,
    pub project: String,
    pub sessions: Vec<Session>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Counts {
    pub working: usize,
    pub waiting: usize,
    pub idle: usize,
    pub stalled: usize,
    pub open: usize,
}

/// A tool as the window shows it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ToolInfo {
    pub id: &'static str,
    pub name: &'static str,
    pub installed: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Lang {
    /// Follow the computer's language.
    Auto,
    Zh,
    En,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    pub lang: Lang,
    pub refresh_ms: u64,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { lang: Lang::Auto, refresh_ms: 1000 }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub home: String,
    /// The Claude folder being read, so an empty board can say where it looked.
    pub folder: String,
    pub groups: Vec<ProjectGroup>,
    pub counts: Counts,
    pub settings: Settings,
    pub tools: Vec<ToolInfo>,
    pub source: Source,
    pub last_error: Option<String>,
}

/// Sent on every refresh, changed or not, so the window can tell fresh data from old.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Beat {
    pub at: i64,
    pub ms: f64,
    pub every_ms: u64,
    pub rss_mb: u64,
    pub cpu_pct: f32,
}
