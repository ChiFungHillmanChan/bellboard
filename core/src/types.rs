use crate::accounts::Rule;
use crate::attention::Event;
use crate::signals::Says;
use crate::status::State;
use crate::transcript::one_line;
use crate::usage::Usage;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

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

/// The state as a person thinks of it. `lampOf` in web/format.js has the same rule.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lamp {
    Working,
    Waiting,
    Idle,
    Open,
    Stalled,
    Unknown,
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
    /// The file with its conversation, when that stands among those of the sessions, as with Codex. Those of
    /// Claude Code have a folder of their own: see `subagents::record_of`.
    #[serde(skip)]
    pub record: Option<PathBuf>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Choice {
    pub label: String,
    pub description: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Question {
    pub text: String,
    /// More than one choice may be picked.
    pub multi: bool,
    pub choices: Vec<Choice>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum AskKind {
    Question,
    Permission,
}

/// What an agent is waiting for.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Ask {
    /// An answer is sent only while this is still what the agent asks.
    pub id: String,
    pub kind: AskKind,
    pub tool: String,
    /// For a permission: the whole request.
    pub text: String,
    pub questions: Vec<Question>,
    /// Words that the agent's own menu shows. A key is sent only when they are on the screen.
    pub shown: String,
    /// One key answers it. Otherwise it has to be answered in the terminal.
    pub simple: bool,
}

/// How full the context of a session is, in tokens.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Meter {
    pub used: u64,
    pub window: Option<u64>,
}

/// An account of a tool, for the window and the icon's menu.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountInfo {
    pub id: String,
    pub tool: &'static str,
    /// Empty for the usual one.
    pub name: String,
    /// What the user calls it. Empty where they have said nothing: then it is called by its name.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub label: String,
    /// It has the setup of the usual one: see `setup`.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub shares: bool,
    /// New agents of this tool use it, where no rule says something else.
    pub chosen: bool,
    /// Another program keeps its folder and opens it: see `Account::of_cswap`. It is shown, and not offered for new agents.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub watched: bool,
    #[serde(flatten)]
    pub usage: Usage,
    /// The name of an account before this one on the list that has the same sign-in: what one of them uses counts for both.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub same: Option<String>,
    /// So much of a limit is used that the user may want to change to another one before it is full. Nothing once it is.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub near: Option<Near>,
    /// It is at one of its limits. One whose limits are each for some kinds of models only is full when no kind has room.
    /// This and the two below are filled in by `accounts::see_limits`.
    pub full: bool,
    /// When it is free again, in seconds, if that is known.
    pub until: Option<i64>,
    /// The name of the other account of this tool that has the most room. The usual one has an empty name.
    pub next: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Near {
    /// Of the limit that is fullest.
    pub percent: f64,
    /// When there is room again, in seconds, if that is known.
    pub until: Option<i64>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Session {
    /// The id of its tool in `tools::TOOLS`.
    pub tool: &'static str,
    /// The name of its account. Empty for the usual one.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub account: String,
    /// Unique on the board, and the same for as long as the session lives.
    pub key: String,
    pub pid: Option<u32>,
    pub session_id: Option<String>,
    pub name: String,
    pub cwd: String,
    /// "interactive", "background" or `DESKTOP`.
    pub kind: String,
    pub status: Status,
    pub waiting_for: Option<String>,
    pub started_at: Option<i64>,
    /// When it became what it is now, if this app was there to see it.
    pub since: Option<i64>,
    pub doing: Option<Doing>,
    pub subagents: Vec<Subagent>,
    pub subagent_total: usize,
    pub subagent_running: usize,
    pub source: Source,
    /// The short id that Claude Code's own `stop`, `attach` and `rm` take.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub job: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ask: Option<Ask>,
    /// What it says about itself in its terminal, if that is inside this app.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub says: Option<Says>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub meter: Option<Meter>,
    /// The terminal inside this app that it runs in.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub terminal: Option<u32>,
    /// The file with the conversation.
    #[serde(skip)]
    pub record: Option<PathBuf>,
}

/// The `kind` of a conversation in the maker's own desktop app. It can be read here, and nothing else: this app does not
/// stop it, type to it or go on with it.
pub const DESKTOP: &str = "desktop";

impl Session {
    pub fn lamp(&self) -> Lamp {
        match self.status {
            Status::Busy | Status::Shell => Lamp::Working,
            Status::Waiting => Lamp::Waiting,
            // A background session that stopped still says "blocked". Nobody can answer it.
            Status::Blocked if self.pid.is_none() => Lamp::Stalled,
            Status::Blocked => Lamp::Waiting,
            Status::Idle => Lamp::Idle,
            Status::Open => Lamp::Open,
            Status::Unknown => Lamp::Unknown,
        }
    }

    /// What it asks, or the last thing it said.
    pub fn ask_line(&self) -> String {
        let asks = self.ask.as_ref().map(|a| a.questions.first().map_or(&a.text, |q| &q.text));
        let says = self.says.as_ref().filter(|s| s.state == State::Blocked && !s.text.is_empty()).map(|s| &s.text);
        one_line(asks.or(says).or(self.doing.as_ref().map(|d| &d.text)).map_or("", |t| t), 200)
    }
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

/// A tool as the window shows it, and what this app can do with it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolInfo {
    pub id: &'static str,
    pub name: &'static str,
    pub installed: bool,
    /// Where its program was found.
    pub path: Option<String>,
    /// Its state, questions, conversation and use are read. Of the others it is known that they are open.
    pub full: bool,
    /// It can be started with its maker's own remote control on.
    pub phone: bool,
    /// What switches that on in a session that is open.
    pub remote: Option<&'static str>,
    /// It can have several accounts side by side.
    pub accounts: bool,
    /// What the folder of its usual account is called then. That of another one has its name after that, and a hyphen between.
    pub home: Option<&'static str>,
    /// The command with which the user signs in to it, in a terminal of this app: their own words to their own program.
    pub login: Option<String>,
    /// What they type in it then, where it does not ask by itself.
    pub login_inside: Option<&'static str>,
    /// It keeps several sign-ins itself: what the user types to change to another one.
    pub changes: Option<&'static str>,
    /// Another account of it can have the setup of the usual one.
    pub shares: bool,
    /// The user has added it, and can take it away.
    pub own: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Lang {
    /// Follow the computer's language.
    Auto,
    Zh,
    En,
}

/// Which news becomes a notification of the computer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Notify {
    Off,
    Waiting,
    /// Also when an agent finishes.
    All,
}

/// What closing the window does. The agents inside it end when the app ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OnClose {
    Ask,
    Stay,
    Quit,
}

/// Of which accounts the bar of the window says how much of their plan is used. All of it is one click away in any case.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ShowUse {
    /// Only of those that are near a limit. 0.4.1 called this `near` and wrote it into every file without being asked:
    /// with a name of its own here, that is read as no choice.
    Limit,
    All,
    Off,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    pub lang: Lang,
    pub refresh_ms: u64,
    pub notify: Notify,
    pub on_close: OnClose,
    /// Look for a newer version once a day.
    pub updates: bool,
    /// Ask the tools how much of a plan is used.
    pub usage: bool,
    /// Show that beside the icon in the menu bar.
    pub bar_usage: bool,
    /// Start new agents with their maker's own remote control on, where there is one. A request for a new
    /// agent can say something else.
    pub phone_new: bool,
    /// This many agents may work at once before a new one is asked about, or waits. 0: no limit.
    pub most_working: u8,
    /// The same while memory or the processor is nearly full. Their use is read only while this is on.
    pub hold_busy: bool,
    /// What the window shows by itself. The page alone draws by these; nothing is read or asked for them.
    pub show_use: ShowUse,
    /// A row of the board says what its agent did last.
    pub show_step: bool,
    /// And how long it has been open, and when it did that.
    pub show_times: bool,
    /// And how full its context is.
    pub show_meter: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            lang: Lang::Auto,
            refresh_ms: 1000,
            notify: Notify::Waiting,
            on_close: OnClose::Ask,
            updates: true,
            usage: true,
            bar_usage: false,
            phone_new: false,
            most_working: 0,
            hold_busy: false,
            show_use: ShowUse::All,
            show_step: true,
            show_times: false,
            show_meter: true,
        }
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
    pub accounts: Vec<AccountInfo>,
    /// Which account new agents use in a folder, and below it.
    pub rules: Vec<Rule>,
    /// The rules, the choice and the accounts that were added could not be read. So there can be more than stands here.
    pub accounts_unread: bool,
    /// What happened lately, oldest first.
    pub events: Vec<Event>,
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
    /// The window is neither hidden nor minimized. The page draws nothing while it is.
    pub visible: bool,
    /// It is the window that the user works in.
    pub front: bool,
}
