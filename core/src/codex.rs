//! Codex keeps one record per session: `<codex dir>/sessions/YYYY/MM/DD/rollout-*.jsonl`.
//! The process does not say which record is its own, so they are matched by folder and time.

use crate::others::{same_folder, stamp, Stamp, START_SLACK_MS};
use crate::procs::AgentProcess;
use crate::subagents::{QUIET_MS, SHOW_MAX};
use crate::transcript::{one_line, scan_tail, time_ms, Tail};
use crate::types::{Doing, Session, Status, Subagent, SubagentState};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};

/// How often the folder is searched for new records.
const LIST_MS: i64 = 2_000;

/// The first line of a record. It never changes.
#[derive(Clone, Debug)]
struct Head {
    id: String,
    /// The session a subagent belongs to; its own id otherwise.
    root: String,
    cwd: String,
    created: i64,
    /// Its name, when this is a subagent.
    subagent: Option<String>,
    /// Started by a person in a terminal, not by an editor or another program.
    terminal: bool,
}

struct Record {
    path: PathBuf,
    written: i64,
    head: Head,
}

pub struct CodexReader {
    sessions_dir: PathBuf,
    heads: HashMap<PathBuf, Head>,
    records: Vec<Record>,
    listed_at: Option<i64>,
    linked: HashMap<u32, PathBuf>,
    tails: HashMap<PathBuf, (Stamp, Tail)>,
}

impl CodexReader {
    pub fn new(codex_dir: &Path) -> Self {
        CodexReader {
            sessions_dir: codex_dir.join("sessions"),
            heads: HashMap::new(),
            records: vec![],
            listed_at: None,
            linked: HashMap::new(),
            tails: HashMap::new(),
        }
    }

    /// Fills in what each Codex process is doing. `agents` pairs a process with its row.
    pub fn describe(&mut self, agents: &mut [(&AgentProcess, &mut Session)], now: i64) {
        if agents.is_empty() {
            *self = CodexReader { sessions_dir: std::mem::take(&mut self.sessions_dir), ..CodexReader::new(Path::new("")) };
            return;
        }
        if self.listed_at.is_none_or(|at| (now - at).abs() >= LIST_MS) {
            self.listed_at = Some(now);
            let oldest = agents.iter().map(|(p, _)| p.started_at).min().unwrap_or(now) - START_SLACK_MS;
            self.list(oldest);
            self.link(agents);
        }
        for (process, session) in agents.iter_mut() {
            let Some(path) = self.linked.get(&process.pid).cloned() else {
                session.status = Status::Idle; // Codex starts a record with the first prompt.
                continue;
            };
            let Some(head) = self.heads.get(&path).cloned() else { continue };
            let tail = self.tail(&path);
            session.status = if tail.ended { Status::Idle } else { Status::Busy };
            session.doing = tail.doing;
            session.cwd = head.cwd;
            let mut subagents = self.subagents(&head.id, now);
            session.subagent_total = subagents.len();
            session.subagent_running = subagents.iter().filter(|s| s.state == SubagentState::Running).count();
            subagents.truncate(SHOW_MAX);
            session.subagents = subagents;
            session.session_id = Some(head.id);
        }
    }

    fn list(&mut self, oldest: i64) {
        self.records.clear();
        let folders = |dirs: Vec<PathBuf>| -> Vec<PathBuf> {
            dirs.iter().flat_map(|d| fs::read_dir(d).into_iter().flatten().flatten()).map(|e| e.path()).collect()
        };
        let days = folders(folders(folders(vec![self.sessions_dir.clone()])));
        for file in days.iter().flat_map(|d| fs::read_dir(d).into_iter().flatten().flatten()) {
            let path = file.path();
            if path.extension().is_none_or(|e| e != "jsonl") {
                continue;
            }
            let Some((_, written)) = stamp(&path).filter(|(_, written)| *written >= oldest) else { continue };
            let head = match self.heads.get(&path) {
                Some(head) => head.clone(),
                None => match read_head(&path) {
                    Some(head) => head,
                    None => continue, // Not complete yet; the next look will find it.
                },
            };
            self.heads.insert(path.clone(), head.clone());
            self.records.push(Record { path, written, head });
        }
        let listed: HashSet<&PathBuf> = self.records.iter().map(|r| &r.path).collect();
        self.heads.retain(|path, _| listed.contains(path));
        self.tails.retain(|path, _| listed.contains(path));
    }

    fn link(&mut self, agents: &[(&AgentProcess, &mut Session)]) {
        let mut taken: HashSet<PathBuf> = HashSet::new();
        self.linked.clear();
        // Newest process first: two in one folder then each get the record made after their start.
        for (process, _) in agents.iter().rev() {
            let start = process.started_at - START_SLACK_MS;
            let free = |r: &&Record| r.head.subagent.is_none() && r.head.terminal && !taken.contains(&r.path) && r.written >= start;
            let here = |r: &&Record| free(r) && same_folder(&r.head.cwd, &process.cwd);
            let new = self.records.iter().filter(here).filter(|r| r.head.created >= start).max_by_key(|r| r.head.created);
            let resumed = || self.records.iter().filter(here).max_by_key(|r| r.written);
            // `codex --cd other/folder`: only when no other process runs in that folder.
            let elsewhere = || {
                let unclaimed = |r: &&Record| r.head.created >= start && !agents.iter().any(|(p, _)| same_folder(&p.cwd, &r.head.cwd));
                self.records.iter().filter(free).filter(unclaimed).max_by_key(|r| r.head.created)
            };
            if let Some(record) = new.or_else(resumed).or_else(elsewhere) {
                taken.insert(record.path.clone());
                self.linked.insert(process.pid, record.path.clone());
            }
        }
    }

    fn tail(&mut self, path: &Path) -> Tail {
        let Some(now) = stamp(path) else { return Tail::default() };
        if let Some((at, tail)) = self.tails.get(path) {
            if *at == now {
                return tail.clone();
            }
        }
        let before = self.tails.remove(path).and_then(|(_, tail)| tail.doing);
        let mut tail = scan_tail(path, now.0, read_line).unwrap_or_default();
        tail.doing = tail.doing.or(before);
        self.tails.insert(path.to_path_buf(), (now, tail.clone()));
        tail
    }

    fn subagents(&mut self, session: &str, now: i64) -> Vec<Subagent> {
        let mine = |r: &&Record| r.head.root == session && r.head.id != session;
        let found: Vec<(PathBuf, Head)> = self.records.iter().filter(mine).map(|r| (r.path.clone(), r.head.clone())).collect();
        let mut all: Vec<Subagent> = found
            .into_iter()
            .filter_map(|(path, head)| {
                let tail = self.tail(&path);
                let last_at = stamp(&path).map(|(_, at)| at);
                let state = match last_at {
                    _ if tail.ended => SubagentState::Finished,
                    Some(at) if now - at <= QUIET_MS => SubagentState::Running,
                    _ => SubagentState::Quiet,
                };
                let doing = tail.doing.filter(|_| state == SubagentState::Running);
                Some(Subagent { id: head.id, kind: String::new(), description: head.subagent?, model: String::new(), state, last_at, doing })
            })
            .collect();
        all.sort_by(|a, b| (a.state, &a.id).cmp(&(b.state, &b.id)));
        all
    }
}

fn read_head(path: &Path) -> Option<Head> {
    let mut line = vec![];
    BufReader::new(File::open(path).ok()?.take(4_000_000)).read_until(b'\n', &mut line).ok()?;
    let entry: Value = serde_json::from_slice(&line).ok()?;
    let meta = &entry["payload"];
    if entry["type"] != "session_meta" {
        return None;
    }
    let id = meta["id"].as_str()?.to_string();
    let subagent = meta["source"].get("subagent").map(|_| {
        let name = meta["agent_path"].as_str().and_then(|p| p.rsplit('/').next()).or(meta["agent_nickname"].as_str());
        name.unwrap_or("subagent").to_string()
    });
    Some(Head {
        root: meta["session_id"].as_str().unwrap_or(&id).to_string(),
        cwd: meta["cwd"].as_str().unwrap_or("").to_string(),
        created: time_ms(&meta["timestamp"]).or(time_ms(&entry["timestamp"]))?,
        terminal: !matches!(meta["source"].as_str(), Some("vscode" | "mcp" | "app-server" | "app_server")),
        id,
        subagent,
    })
}

fn read_line(entry: &Value) -> Option<Tail> {
    let p = &entry["payload"];
    let say = |text: String| Some(Tail { doing: Some(Doing { text, at: time_ms(&entry["timestamp"]) }), ended: false }).filter(|t| t.doing.as_ref().is_some_and(|d| !d.text.is_empty()));
    let busy = || Some(Tail::default());
    match (entry["type"].as_str()?, p["type"].as_str()?) {
        ("event_msg", "task_complete" | "turn_aborted") => Some(Tail { doing: None, ended: true }),
        ("event_msg", "task_started") => busy(),
        ("event_msg", "item_completed") => {
            let item = &p["item"];
            let words = || item["content"].as_array().into_iter().flatten().find_map(|c| c["text"].as_str()).unwrap_or("");
            match item["type"].as_str()? {
                "AgentMessage" => say(one_line(words(), 160)),
                "UserMessage" => say(format!("› {}", one_line(words(), 160))),
                "CommandExecution" => say(format!("Bash  {}", command(&item["command"]))),
                "McpToolCall" => say(format!("{}  {}", item["server"].as_str().unwrap_or(""), item["tool"].as_str().unwrap_or(""))),
                "ImageView" => say(format!("Read  {}", item["path"].as_str().unwrap_or(""))),
                "FileChange" => {
                    let files = item["changes"].as_object().map(|c| c.keys().cloned().collect::<Vec<_>>().join(", "));
                    say(format!("Edit  {}", one_line(&files.unwrap_or_default(), 200)))
                }
                _ => busy(),
            }
        }
        ("response_item", "custom_tool_call") => say(tool_script(p["name"].as_str().unwrap_or(""), p["input"].as_str().unwrap_or(""))),
        ("response_item", "function_call") => {
            let arguments: Value = serde_json::from_str(p["arguments"].as_str().unwrap_or("")).unwrap_or_default();
            let detail = ["cmd", "command", "task_name", "title", "message", "target"].iter().find(|k| !arguments[**k].is_null());
            let detail = detail.map(|k| command(&arguments[*k])).unwrap_or_default();
            say(format!("{}  {detail}", p["name"].as_str().unwrap_or("")).trim().to_string())
        }
        ("response_item", _) => busy(),
        _ => None,
    }
}

/// A command is a string, or a list such as ["/bin/zsh", "-lc", "the command"].
fn command(value: &Value) -> String {
    let words: Vec<&str> = match value {
        Value::Array(words) => words.iter().filter_map(Value::as_str).collect(),
        _ => vec![value.as_str().unwrap_or("")],
    };
    match words[..] {
        [_, "-lc" | "-c" | "-Command", script] => one_line(script, 200),
        _ => one_line(&words.join(" "), 200),
    }
}

/// Codex wraps most commands in a line of JavaScript: `text(await tools.exec_command({cmd:"ls"}))`.
fn tool_script(name: &str, input: &str) -> String {
    let command = input.split_once("cmd:").and_then(|(_, rest)| {
        let rest = rest.trim_start();
        let quote = rest.chars().next().filter(|c| "\"'`".contains(*c))?;
        let mut text = String::new();
        let mut chars = rest[1..].chars();
        while let Some(c) = chars.next() {
            match c {
                '\\' => match chars.next()? {
                    'n' | 't' => text.push(' '),
                    other => text.push(other),
                },
                c if c == quote => return Some(text),
                c => text.push(c),
            }
        }
        None
    });
    match command {
        Some(command) => format!("Bash  {}", one_line(&command, 200)),
        None => format!("{name}  {}", one_line(input, 120)).trim().to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::others::row;
    use crate::tools::by_id;
    use serde_json::json;

    const T0: i64 = 1_798_192_800_000; // 2026-12-25T10:00:00Z

    struct Codex(tempfile::TempDir, CodexReader);
    impl Codex {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let reader = CodexReader::new(dir.path());
            Codex(dir, reader)
        }
        /// `minute` is when it was created, after ten o'clock.
        fn record(&self, id: &str, minute: u32, cwd: &str, extra: Value, lines: &[Value]) -> PathBuf {
            let day = self.0.path().join("sessions/2026/12/25");
            fs::create_dir_all(&day).unwrap();
            let time = format!("2026-12-25T10:{minute:02}:00.000Z");
            let mut meta = json!({ "id": id, "session_id": id, "timestamp": time, "cwd": cwd, "source": "cli" });
            meta.as_object_mut().unwrap().extend(extra.as_object().cloned().unwrap_or_default());
            let mut text = json!({ "timestamp": time, "type": "session_meta", "payload": meta }).to_string() + "\n";
            for line in lines {
                text += &(line.to_string() + "\n");
            }
            let path = day.join(format!("rollout-{id}.jsonl"));
            fs::write(&path, text).unwrap();
            path
        }
        fn see(&mut self, processes: &[AgentProcess], now: i64) -> Vec<Session> {
            let mut rows: Vec<Session> = processes.iter().map(row).collect();
            let mut pairs: Vec<_> = processes.iter().zip(rows.iter_mut()).collect();
            self.1.describe(&mut pairs, now);
            rows
        }
    }
    fn process(pid: u32, minute: i64, cwd: &str) -> AgentProcess {
        AgentProcess { tool: by_id("codex").unwrap(), pid, cwd: cwd.into(), started_at: T0 + minute * 60_000 }
    }
    fn item(item: Value) -> Value {
        json!({ "timestamp": "2026-12-25T10:00:05.000Z", "type": "event_msg", "payload": { "type": "item_completed", "item": item } })
    }
    fn event(kind: &str) -> Value {
        json!({ "timestamp": "2026-12-25T10:00:09.000Z", "type": "event_msg", "payload": { "type": kind } })
    }
    fn now() -> i64 {
        crate::subagents::to_ms(std::time::SystemTime::now())
    }

    #[test]
    fn working_then_idle() {
        let mut codex = Codex::new();
        let run = item(json!({ "type": "CommandExecution", "command": ["/bin/zsh", "-lc", "cargo test"] }));
        codex.record("a", 1, "/w/shop", json!({}), &[event("task_started"), run.clone()]);
        let s = &codex.see(&[process(7, 0, "/w/shop")], now())[0];
        assert_eq!((s.status, s.session_id.as_deref()), (Status::Busy, Some("a")));
        assert_eq!(s.doing, Some(Doing { text: "Bash  cargo test".into(), at: Some(T0 + 5_000) }));

        codex.record("a", 1, "/w/shop", json!({}), &[event("task_started"), run, event("task_complete"), event("token_count")]);
        let s = &codex.see(&[process(7, 0, "/w/shop")], now() + 5_000)[0];
        assert_eq!((s.status, s.doing.as_ref().unwrap().text.as_str()), (Status::Idle, "Bash  cargo test"));
    }

    #[test]
    fn before_the_first_prompt_there_is_no_record() {
        let mut codex = Codex::new();
        assert_eq!(codex.see(&[process(7, 0, "/w/shop")], now())[0].status, Status::Idle);
    }

    #[test]
    fn two_in_one_folder_each_get_their_own_record() {
        let mut codex = Codex::new();
        codex.record("first", 1, "/w/shop", json!({}), &[]);
        codex.record("second", 6, "/w/shop", json!({}), &[]);
        codex.record("other-folder", 7, "/w/notes", json!({}), &[]);
        codex.record("editor", 8, "/w/shop", json!({ "source": "vscode" }), &[]);
        let ids = |rows: Vec<Session>| rows.into_iter().map(|s| s.session_id.unwrap_or_default()).collect::<Vec<_>>();
        let rows = codex.see(&[process(1, 0, "/w/shop"), process(2, 5, "/w/shop"), process(3, 6, "/w/notes")], now());
        assert_eq!(ids(rows), ["first", "second", "other-folder"]);
    }

    #[test]
    fn a_resumed_session_is_an_older_record_written_to_again() {
        let mut codex = Codex::new();
        codex.record("old", 1, "/w/shop", json!({}), &[]);
        assert_eq!(codex.see(&[process(7, 30, "/w/shop")], now())[0].session_id.as_deref(), Some("old"));
    }

    #[test]
    fn subagents_belong_to_their_session() {
        let mut codex = Codex::new();
        codex.record("main", 1, "/w/shop", json!({}), &[event("task_started")]);
        let child = |name: &str| json!({ "session_id": "main", "agent_path": format!("/root/{name}"), "source": { "subagent": { "thread_spawn": {} } } });
        codex.record("s1", 2, "/w/shop", child("tests"), &[event("task_started"), item(json!({ "type": "AgentMessage", "content": [{ "type": "text", "text": "Reading" }] }))]);
        codex.record("s2", 3, "/w/shop", child("docs"), &[event("task_complete")]);
        let s = &codex.see(&[process(7, 0, "/w/shop")], now())[0];
        assert_eq!((s.session_id.as_deref(), s.subagent_total, s.subagent_running), (Some("main"), 2, 1));
        let seen: Vec<_> = s.subagents.iter().map(|a| (a.description.as_str(), a.state)).collect();
        assert_eq!(seen, [("tests", SubagentState::Running), ("docs", SubagentState::Finished)]);
    }

    #[test]
    fn commands_are_shown_without_their_wrapping() {
        assert_eq!(tool_script("exec", r#"text(await tools.exec_command({cmd:"git \"x\"\nls"}))"#), "Bash  git \"x\" ls");
        assert_eq!(tool_script("exec", "await eval(load('say'))"), "exec  await eval(load('say'))");
        assert_eq!(tool_script("exec", "{cmd:"), "exec  {cmd:");
        assert_eq!(command(&json!("ls -la")), "ls -la");
        assert_eq!(command(&json!(["git", "status"])), "git status");
    }
}
