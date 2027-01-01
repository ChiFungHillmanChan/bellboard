//! Codex keeps one record per session: `<codex dir>/sessions/YYYY/MM/DD/rollout-*.jsonl`.
//! On macOS the system says which record a process has open. Elsewhere they are matched by
//! folder and time.

use crate::accounts::{real, Account};
use crate::others::{link, row, stamp, status_of, Stamp, START_SLACK_MS};
use crate::procs::{open_files, AgentProcess};
use crate::subagents::{QUIET_MS, SHOW_MAX};
use crate::transcript::{last_entries, one_line, scan_tail, time_ms, Tail};
use crate::usage::Limit;
use crate::types::{Doing, Meter, Session, Status, Subagent, SubagentState, DESKTOP};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};

/// How often the folder is searched for new records.
const LIST_MS: i64 = 2_000;
/// How often the conversations of the desktop app are read. It stays open all day, and nobody answers them here, so what
/// stands on the board may be some seconds old.
const DESKTOP_LIST_MS: i64 = 10_000;
/// For them alone the folders are searched when the app has opened something new, and else only so often, for the records of
/// its helpers: each search goes through the folders of every day.
const DESKTOP_SEARCH_MS: i64 = 60_000;
/// The desktop app keeps conversations open for days. One that has nothing to do is on the board for so long after its
/// last word.
const DESKTOP_MS: i64 = 3_600_000;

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
    /// Started in Codex's own desktop app.
    desktop: bool,
}

struct Record {
    path: PathBuf,
    written: i64,
    head: Head,
    /// Which of the folders it is in.
    place: usize,
}

type OpenFiles = Box<dyn Fn(&[u32]) -> Vec<PathBuf> + Send>;

pub struct CodexReader {
    /// Where the accounts keep their records. Accounts can share a folder through a link.
    places: Vec<(Vec<String>, PathBuf)>,
    /// The account of a process, once it is certain.
    owners: HashMap<u32, String>,
    heads: HashMap<PathBuf, Head>,
    records: Vec<Record>,
    listed_at: Option<i64>,
    /// Which session each process is on, by its id.
    linked: HashMap<u32, String>,
    /// The rows of the desktop app, and when they were read.
    desktop: Vec<Session>,
    desktop_at: Option<i64>,
    tails: HashMap<PathBuf, (Stamp, Tail)>,
    meters: HashMap<PathBuf, (Stamp, Option<Meter>)>,
    /// How much of the plan of each account is used, from its newest record that says so.
    pub limits: HashMap<String, (i64, Vec<Limit>)>,
    open_files: OpenFiles,
}

impl Default for CodexReader {
    fn default() -> Self {
        CodexReader {
            places: vec![],
            owners: HashMap::new(),
            heads: HashMap::new(),
            records: vec![],
            listed_at: None,
            linked: HashMap::new(),
            desktop: vec![],
            desktop_at: None,
            tails: HashMap::new(),
            meters: HashMap::new(),
            limits: HashMap::new(),
            open_files: Box::new(open_files),
        }
    }
}

impl CodexReader {
    pub fn look_in(&mut self, accounts: &[Account]) {
        let mut places: Vec<(Vec<String>, PathBuf)> = vec![];
        for account in accounts {
            let folder = account.folder.join("sessions");
            match places.iter_mut().find(|(_, there)| real(there) == real(&folder)) {
                Some((names, _)) => names.push(account.name.clone()),
                None => places.push((vec![account.name.clone()], folder)),
            }
        }
        if self.places != places {
            *self = CodexReader { places, open_files: std::mem::replace(&mut self.open_files, Box::new(open_files)), ..CodexReader::default() };
        }
    }

    /// Fills in what each Codex process is doing. `agents` pairs a process with its row. `known`:
    /// the accounts of processes that this app has started itself. Answers the rows of the desktop app, whose helpers are
    /// the `servers`: only what that has open itself, as the system says.
    pub fn describe(&mut self, agents: &mut [(&AgentProcess, &mut Session)], servers: &[&AgentProcess], known: &HashMap<u32, String>, now: i64) -> Vec<Session> {
        if agents.is_empty() && servers.is_empty() {
            *self = CodexReader { places: std::mem::take(&mut self.places), open_files: std::mem::replace(&mut self.open_files, Box::new(open_files)), ..CodexReader::default() };
            return vec![];
        }
        self.owners.retain(|pid, _| agents.iter().any(|(p, _)| p.pid == *pid));
        self.owners.extend(known.iter().map(|(pid, name)| (*pid, name.clone())));
        let due = |last: Option<i64>, pause: i64| last.is_none_or(|at| (now - at).abs() >= pause);
        let oldest = agents.iter().map(|(p, _)| p.started_at).chain(servers.iter().map(|p| p.started_at.min(now - DESKTOP_MS))).min().unwrap_or(now) - START_SLACK_MS;
        let looks_at_app = !servers.is_empty() && due(self.desktop_at, DESKTOP_LIST_MS);
        let open = if looks_at_app { self.open_by(servers) } else { HashSet::new() };
        let for_app = looks_at_app && (due(self.listed_at, DESKTOP_SEARCH_MS) || open.iter().any(|file| self.is_new(file, oldest)));
        if for_app || (!agents.is_empty() && due(self.listed_at, LIST_MS)) {
            self.listed_at = Some(now);
            self.list(oldest);
            self.link(agents);
        }
        for (process, session) in agents.iter_mut() {
            let owner = self.owners.get(&process.pid);
            session.account = owner.cloned().unwrap_or_default();
            // Codex starts a record with the first prompt. Until then it is only open.
            let Some(id) = self.linked.get(&process.pid) else { continue };
            let Some(record) = self.records.iter().find(|r| r.head.id == *id && self.may(process.pid, r.place)) else { continue };
            if owner.is_none() {
                session.account = self.places[record.place].0.first().cloned().unwrap_or_default();
            }
            let (path, head) = (record.path.clone(), record.head.clone());
            self.fill(session, path, head, now);
        }
        if looks_at_app {
            (self.desktop, self.desktop_at) = (self.in_app(servers, &open, now), Some(now));
        } else if servers.is_empty() {
            (self.desktop, self.desktop_at) = (vec![], None);
        }
        self.desktop.clone()
    }

    /// What the record of a session says of it.
    fn fill(&mut self, session: &mut Session, path: PathBuf, head: Head, now: i64) {
        let tail = self.tail(&path);
        session.status = status_of(&tail);
        session.meter = self.meter(&path, &session.account);
        session.record = Some(path);
        session.doing = tail.doing;
        session.cwd = head.cwd;
        let mut subagents = self.subagents(&head.id, now);
        session.subagent_total = subagents.len();
        session.subagent_running = subagents.iter().filter(|s| s.state == SubagentState::Running).count();
        subagents.truncate(SHOW_MAX);
        session.subagents = subagents;
        session.session_id = Some(head.id);
    }

    /// The records that the helpers of the desktop app have open.
    fn open_by(&self, servers: &[&AgentProcess]) -> HashSet<PathBuf> {
        let pids: Vec<u32> = servers.iter().flat_map(|p| p.pids.clone()).collect();
        if pids.is_empty() {
            return HashSet::new();
        }
        let places: Vec<PathBuf> = self.places.iter().map(|(_, dir)| real(dir)).collect();
        let is_record = |file: &PathBuf| file.extension().is_some_and(|e| e == "jsonl") && places.iter().any(|dir| file.starts_with(dir));
        (self.open_files)(&pids).into_iter().filter(is_record).collect()
    }

    /// Whether somebody has worked on this record, and the last search has not found it. The name of a record has its id.
    fn is_new(&self, file: &Path, oldest: i64) -> bool {
        self.records.iter().all(|r| r.path.file_name() != file.file_name()) && stamp(file).is_some_and(|(_, written)| written >= oldest)
    }

    /// A row for each conversation of the desktop app that works, or did a while ago, among the records that it has `open`.
    /// One that was only looked at has no word since then, and is not among ours. Many share one program, so a row has no
    /// number of a process: nothing here can stop it, type to it, or take it over.
    fn in_app(&mut self, servers: &[&AgentProcess], open: &HashSet<PathBuf>, now: i64) -> Vec<Session> {
        let Some(server) = servers.iter().min_by_key(|p| p.started_at) else { return vec![] };
        let is_open = |r: &&Record| r.head.desktop && r.head.subagent.is_none() && !open.is_empty() && fs::canonicalize(&r.path).is_ok_and(|real| open.contains(&real));
        let found: Vec<_> = self.records.iter().filter(is_open).map(|r| (r.path.clone(), r.head.clone(), r.written, self.places[r.place].0.first().cloned())).collect();
        let mut rows = vec![];
        for (path, head, written, account) in found {
            let mut session = Session { key: format!("{}:{DESKTOP}-{}", server.tool.id, head.id), kind: DESKTOP.into(), pid: None, account: account.unwrap_or_default(), started_at: Some(head.created), ..row(server) };
            // The search that has found it can be a minute old.
            let written = stamp(&path).map_or(written, |(_, at)| at);
            self.fill(&mut session, path, head, now);
            // The app was closed in the middle of this one, and has only opened it again.
            let cut_off = session.status == Status::Busy && written < server.started_at;
            if !cut_off && (session.status == Status::Busy || (session.status == Status::Idle && now - written < DESKTOP_MS)) {
                rows.push(session);
            }
        }
        rows
    }

    /// Whether this process can have a record in this place.
    fn may(&self, pid: u32, place: usize) -> bool {
        self.owners.get(&pid).is_none_or(|owner| self.places[place].0.contains(owner))
    }

    fn list(&mut self, oldest: i64) {
        self.records.clear();
        let folders = |dirs: Vec<PathBuf>| -> Vec<PathBuf> {
            dirs.iter().flat_map(|d| fs::read_dir(d).into_iter().flatten().flatten()).map(|e| e.path()).collect()
        };
        let days = self.places.iter().enumerate().flat_map(|(place, (_, dir))| folders(folders(folders(vec![dir.clone()]))).into_iter().map(move |day| (place, day)));
        let files: Vec<(usize, PathBuf)> = days.flat_map(|(place, day)| fs::read_dir(day).into_iter().flatten().flatten().map(move |file| (place, file.path()))).collect();
        for (place, path) in files {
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
            self.records.push(Record { path, written, head, place });
        }
        let listed: HashSet<&PathBuf> = self.records.iter().map(|r| &r.path).collect();
        self.heads.retain(|path, _| listed.contains(path));
        self.tails.retain(|path, _| listed.contains(path));
        self.meters.retain(|path, _| listed.contains(path));
    }

    fn link(&mut self, agents: &[(&AgentProcess, &mut Session)]) {
        let own = |r: &&Record| r.head.subagent.is_none() && r.head.terminal;
        let mut unsure: Vec<&AgentProcess> = vec![];
        for (process, _) in agents {
            let open: HashSet<PathBuf> = (self.open_files)(&process.pids).into_iter().collect();
            // Nothing outside a process says which account it uses, except the files that it has open.
            if self.places.len() > 1 && !self.owners.contains_key(&process.pid) {
                let place = self.places.iter().find(|(names, dir)| names.len() == 1 && open.iter().any(|file| file.starts_with(real(dir))));
                self.owners.extend(place.map(|(names, _)| (process.pid, names[0].clone())));
            }
            let real = |path: &Path| fs::canonicalize(path).is_ok_and(|real| open.contains(&real));
            // A subagent's record is open as well, and so can be an earlier session's.
            let record = if open.is_empty() { None } else { self.records.iter().filter(own).filter(|r| real(&r.path)).max_by_key(|r| r.head.created) };
            match record {
                Some(record) => drop(self.linked.insert(process.pid, record.head.id.clone())),
                None => unsure.push(process),
            }
        }
        let taken: HashSet<&String> = self.linked.iter().filter(|(pid, _)| !unsure.iter().any(|p| p.pid == **pid)).map(|(_, id)| id).collect();
        let free = |r: &&Record| own(r) && !taken.contains(&r.head.id);
        let records: Vec<_> = self
            .records
            .iter()
            .filter(free)
            .map(|r| crate::others::Record { id: r.head.id.clone(), folder: r.head.cwd.clone(), created: r.head.created, written: r.written, place: r.place })
            .collect();
        let mut guesses: HashMap<u32, String> = self.linked.iter().filter(|(pid, _)| unsure.iter().any(|p| p.pid == **pid)).map(|(pid, id)| (*pid, id.clone())).collect();
        link(&mut guesses, &unsure, &records, |pid, place| self.may(pid, place));
        self.linked.retain(|pid, _| agents.iter().any(|(p, _)| p.pid == *pid) && !unsure.iter().any(|p| p.pid == *pid));
        self.linked.extend(guesses);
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

    fn meter(&mut self, path: &Path, account: &str) -> Option<Meter> {
        let now = stamp(path)?;
        if let Some((_, meter)) = self.meters.get(path).filter(|(at, _)| *at == now) {
            return *meter;
        }
        let entries = last_entries(path, 300_000);
        let counts = || entries.iter().rev().map(|e| &e["payload"]).filter(|p| p["type"] == "token_count");
        let meter = counts().find_map(|p| Some(Meter { used: p["info"]["last_token_usage"]["total_tokens"].as_u64()?, window: p["info"]["model_context_window"].as_u64() }));
        let limits = counts().map(|p| recorded_limits(&p["rate_limits"])).find(|list| !list.is_empty());
        if let Some(limits) = limits.filter(|_| self.limits.get(account).is_none_or(|(at, _)| *at <= now.1)) {
            self.limits.insert(account.into(), (now.1, limits));
        }
        let meter = meter.or(self.meters.get(path).and_then(|(_, before)| *before));
        self.meters.insert(path.to_path_buf(), (now, meter));
        meter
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
                Some(Subagent { id: head.id, kind: String::new(), description: head.subagent?, model: String::new(), state, last_at, doing, record: Some(path) })
            })
            .collect();
        all.sort_by(|a, b| (a.state, &a.id).cmp(&(b.state, &b.id)));
        all
    }
}

/// Codex writes the limits of the plan down with every answer.
fn recorded_limits(v: &Value) -> Vec<Limit> {
    let one = |name: &&str| {
        let limit = &v[*name];
        Some(Limit { models: String::new(), minutes: limit["window_minutes"].as_u64()?, percent: limit["used_percent"].as_f64()?, resets_at: limit["resets_at"].as_i64() })
    };
    let mut list: Vec<Limit> = ["primary", "secondary"].iter().filter_map(one).collect();
    list.sort_by_key(|l| l.minutes);
    list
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
        desktop: meta["originator"] == "Codex Desktop",
        id,
        subagent,
    })
}

pub(crate) fn read_line(entry: &Value) -> Option<Tail> {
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

/// What the user typed, if this line is that.
pub(crate) fn said_by_user(entry: &Value) -> Option<String> {
    let item = &entry["payload"]["item"];
    let words = item["content"].as_array().into_iter().flatten().filter_map(|c| c["text"].as_str());
    (item["type"] == "UserMessage").then(|| words.collect::<Vec<_>>().join(" "))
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
    use crate::testkit::usual;
    use crate::tools::{by_id, CODEX};
    use serde_json::json;

    const T0: i64 = 1_798_192_800_000; // 2026-12-25T10:00:00Z

    struct Codex(tempfile::TempDir, CodexReader);
    impl Codex {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let mut reader = CodexReader { open_files: Box::new(|_| vec![]), ..CodexReader::default() };
            reader.look_in(&[Account { folder: dir.path().into(), ..usual(CODEX) }]);
            Codex(dir, reader)
        }
        /// With a second account, in "lab".
        fn and_lab() -> Self {
            let mut codex = Codex::new();
            let folder = codex.0.path().to_path_buf();
            codex.1.look_in(&[Account { folder: folder.clone(), ..usual(CODEX) }, Account { name: "lab".into(), folder: folder.join("lab"), ..usual(CODEX) }]);
            codex
        }
        /// `minute` is when it was created, after ten o'clock.
        fn record(&self, id: &str, minute: u32, cwd: &str, extra: Value, lines: &[Value]) -> PathBuf {
            self.record_in("", id, minute, cwd, extra, lines)
        }
        fn record_in(&self, account: &str, id: &str, minute: u32, cwd: &str, extra: Value, lines: &[Value]) -> PathBuf {
            let day = self.0.path().join(account).join("sessions/2026/12/25");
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
            self.1.describe(&mut pairs, &[], &HashMap::new(), now);
            rows
        }
        /// The rows of the desktop app, whose helper has these files open.
        fn in_app(&mut self, open: &[&PathBuf], now: i64) -> Vec<Session> {
            self.in_app_since(0, open, now)
        }
        fn in_app_since(&mut self, started: i64, open: &[&PathBuf], now: i64) -> Vec<Session> {
            let open: Vec<PathBuf> = open.iter().map(|path| path.canonicalize().unwrap()).collect();
            self.1.open_files = Box::new(move |pids| if pids == [90] { open.clone() } else { vec![] });
            self.1.describe(&mut [], &[&AgentProcess { serves: true, started_at: started, ..process(90, 0, "") }], &HashMap::new(), now)
        }
        /// The accounts and the conversations. `known`: what this app has started itself.
        fn whose(&mut self, processes: &[AgentProcess], known: &[(u32, &str)], now: i64) -> Vec<(String, String)> {
            let mut rows: Vec<Session> = processes.iter().map(row).collect();
            let known = known.iter().map(|(pid, name)| (*pid, name.to_string())).collect();
            self.1.describe(&mut processes.iter().zip(rows.iter_mut()).collect::<Vec<_>>(), &[], &known, now);
            rows.into_iter().map(|s| (s.account, s.session_id.unwrap_or_default())).collect()
        }
    }
    fn process(pid: u32, minute: i64, cwd: &str) -> AgentProcess {
        AgentProcess { cwd: cwd.into(), ..crate::testkit::process(by_id("codex").unwrap(), pid, T0 + minute * 60_000) }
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
        let count = json!({ "type": "event_msg", "payload": { "type": "token_count", "info": { "last_token_usage": { "total_tokens": 50_000 }, "model_context_window": 200_000 },
            "rate_limits": { "primary": { "used_percent": 14.0, "window_minutes": 10_080, "resets_at": 1_798_323_587 } } } });
        codex.record("a", 1, "/w/shop", json!({}), &[event("task_started"), count]);
        assert_eq!(codex.see(&[process(7, 0, "/w/shop")], now() + 2_500)[0].meter, Some(Meter { used: 50_000, window: Some(200_000) }));
        assert_eq!(codex.1.limits.get("").map(|(_, l)| (l.len(), l[0].percent, l[0].minutes)), Some((1, 14.0, 10_080)));

        codex.record("a", 1, "/w/shop", json!({}), &[event("task_started"), run, event("task_complete"), event("token_count")]);
        let s = &codex.see(&[process(7, 0, "/w/shop")], now() + 5_000)[0];
        assert_eq!((s.status, s.doing.as_ref().unwrap().text.as_str()), (Status::Idle, "Bash  cargo test"));
    }

    #[test]
    fn what_the_desktop_app_has_open_is_on_the_board_and_can_only_be_looked_at() {
        let mut codex = Codex::new();
        let app = json!({ "source": "vscode", "originator": "Codex Desktop" });
        let run = item(json!({ "type": "CommandExecution", "command": ["/bin/zsh", "-lc", "cargo test"] }));
        let works = codex.record("works", 1, "/w/shop", app.clone(), &[event("task_started"), run.clone()]);
        let rests = codex.record("rests", 2, "/w/notes", app.clone(), &[event("task_started"), run.clone(), event("task_complete")]);
        let silent = codex.record("silent", 3, "/w/notes", app.clone(), &[]);
        codex.record("closed", 4, "/w/shop", app.clone(), &[event("task_started"), run.clone()]);
        let editor = codex.record("editor", 5, "/w/shop", json!({ "source": "vscode", "originator": "codex_vscode" }), &[event("task_started"), run.clone()]);
        let helper = codex.record("helper", 6, "/w/shop", json!({ "source": { "subagent": {} }, "originator": "Codex Desktop", "session_id": "works" }), &[event("task_started"), run]);
        let open = [&works, &rests, &silent, &editor, &helper];
        let mut rows = codex.in_app(&open, now());
        rows.sort_by_key(|s| s.started_at);
        assert_eq!(rows.iter().map(|s| (s.key.as_str(), s.status, s.cwd.as_str(), s.subagent_total)).collect::<Vec<_>>(), [("codex:desktop-works", Status::Busy, "/w/shop", 1), ("codex:desktop-rests", Status::Idle, "/w/notes", 0)]);
        assert!(rows.iter().all(|s| s.kind == DESKTOP && s.pid.is_none() && s.terminal.is_none() && s.record.is_some()), "there is nothing to stop or to type to");
        assert_eq!(rows[0].doing.as_ref().unwrap().text, "Bash  cargo test");

        // An hour later the one that has nothing to do is gone, and the other one works on.
        let later = codex.in_app(&open, now() + DESKTOP_MS + 60_000);
        assert_eq!(later.iter().map(|s| s.session_id.as_deref().unwrap()).collect::<Vec<_>>(), ["works"]);
        // The app was closed while that one worked. It is open again, and nobody works on it now.
        let again = codex.in_app_since(now() + 60_000, &open, now() + 70_000);
        assert_eq!(again.iter().map(|s| s.session_id.as_deref().unwrap()).collect::<Vec<_>>(), ["rests"]);
        // The app is closed, or the system does not say what it has open.
        assert_eq!(codex.in_app(&[], now() + 2 * DESKTOP_MS).len(), 0);
        assert_eq!(codex.see(&[process(7, 0, "/w/shop")], now() + 3 * DESKTOP_MS)[0].session_id, None, "nor does an agent in a terminal get one of them");
    }

    #[test]
    fn the_conversations_of_the_desktop_app_are_read_every_ten_seconds() {
        let (mut codex, at) = (Codex::new(), now());
        let run = item(json!({ "type": "CommandExecution", "command": ["/bin/zsh", "-lc", "cargo test"] }));
        let works = |codex: &mut Codex, id: &str| codex.record(id, 1, "/w/shop", json!({ "source": "vscode", "originator": "Codex Desktop" }), &[event("task_started"), run.clone()]);
        let one = works(&mut codex, "one");
        assert_eq!(codex.in_app(&[&one], at).len(), 1);
        let two = works(&mut codex, "two");
        assert_eq!([LIST_MS, DESKTOP_LIST_MS].map(|later| codex.in_app(&[&one, &two], at + later).len()), [1, 2]);
    }

    /// The folders of every day are gone through once in a minute, as long as what the app has open says nothing new.
    #[test]
    fn what_the_desktop_app_has_open_says_when_to_search_its_folders() {
        let (mut codex, at) = (Codex::new(), now());
        let run = item(json!({ "type": "CommandExecution", "command": ["/bin/zsh", "-lc", "cargo test"] }));
        let works = |codex: &mut Codex, id: &str, more: Value| codex.record(id, 1, "/w/shop", more, &[event("task_started"), run.clone()]);
        let app = json!({ "source": "vscode", "originator": "Codex Desktop" });
        let old = works(&mut codex, "old", app.clone());
        let long_ago = std::time::SystemTime::now() - std::time::Duration::from_secs(40 * 3_600);
        File::options().write(true).open(&old).unwrap().set_modified(long_ago).unwrap();
        let one = works(&mut codex, "one", app.clone());
        let open = [&old, &one];
        let started = at - 60_000;
        let see = |codex: &mut Codex, later: i64| codex.in_app_since(started, &open, at + later).iter().map(|s| (s.session_id.clone().unwrap(), s.subagent_total)).collect::<Vec<_>>();
        assert_eq!(see(&mut codex, 0), [("one".to_string(), 0)], "nobody has worked on the old one for long");

        // Its helper writes a record that the app does not keep open.
        works(&mut codex, "helper", json!({ "source": { "subagent": {} }, "originator": "Codex Desktop", "session_id": "one" }));
        assert_eq!([10_000, 20_000, 50_000].map(|later| see(&mut codex, later)[0].1), [0, 0, 0]);
        assert_eq!(see(&mut codex, 60_000), [("one".to_string(), 1)]);
        // The app had the old one open all the time, and now somebody goes on with it: that is seen at once.
        works(&mut codex, "old", app);
        let mut both = see(&mut codex, 70_000);
        both.sort();
        assert_eq!(both, [("old".to_string(), 0), ("one".to_string(), 1)]);
    }

    #[test]
    fn before_the_first_prompt_there_is_no_record() {
        let mut codex = Codex::new();
        assert_eq!(codex.see(&[process(7, 0, "/w/shop")], now())[0].status, Status::Open);
        codex.record("a", 1, "/w/shop", json!({}), &[]);
        assert_eq!(codex.see(&[process(7, 0, "/w/shop")], now() + 5_000)[0].status, Status::Open, "it has said nothing yet");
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
    fn two_accounts_in_one_folder_keep_their_own_conversations() {
        let is = |account: &str, id: &str| (account.to_string(), id.to_string());
        // The usual one was opened first, and got its first prompt last. No files can be seen open.
        let both = [process(1, 0, "/w/shop"), process(2, 5, "/w/shop")];
        let mut codex = Codex::and_lab();
        codex.record_in("lab", "of-lab", 6, "/w/shop", json!({}), &[]);
        assert_eq!(codex.whose(&both, &[], now()), [is("", ""), is("lab", "of-lab")]);
        codex.record("of-usual", 10, "/w/shop", json!({}), &[]);
        assert_eq!(codex.whose(&both, &[], now() + 5_000), [is("", "of-usual"), is("lab", "of-lab")]);
        // The usual one had a conversation here and has ended. One of the lab's never shows that.
        let mut codex = Codex::and_lab();
        codex.record("of-usual", 1, "/w/shop", json!({}), &[]);
        let lab = [process(3, 0, "/w/shop")];
        assert_eq!(codex.whose(&lab, &[(3, "lab")], now()), [is("lab", "")]);
        // An open file says it too, also when it was thought to be something else before.
        let mut codex = Codex::and_lab();
        codex.record("of-usual", 1, "/w/shop", json!({}), &[]);
        assert_eq!(codex.whose(&lab, &[], now()), [is("", "of-usual")]);
        let open = codex.record_in("lab", "of-lab", 2, "/w/shop", json!({}), &[]).canonicalize().unwrap();
        codex.1.open_files = Box::new(move |_| vec![open.clone()]);
        assert_eq!(codex.whose(&lab, &[], now() + 5_000), [is("lab", "of-lab")]);
    }

    #[cfg(unix)]
    #[test]
    fn accounts_that_share_their_records_through_a_link() {
        let mut codex = Codex::new();
        codex.record("a", 1, "/w/shop", json!({}), &[]);
        let base = codex.0.path().to_path_buf();
        fs::create_dir(base.join("lab")).unwrap();
        std::os::unix::fs::symlink(base.join("sessions"), base.join("lab/sessions")).unwrap();
        codex.1.look_in(&[Account { folder: base.clone(), ..usual(CODEX) }, Account { name: "lab".into(), folder: base.join("lab"), ..usual(CODEX) }]);
        assert_eq!(codex.whose(&[process(7, 0, "/w/shop")], &[(7, "lab")], now()), [("lab".to_string(), "a".to_string())]);
    }

    #[test]
    fn a_resumed_session_is_an_older_record_written_to_again() {
        let mut codex = Codex::new();
        codex.record("old", 1, "/w/shop", json!({}), &[]);
        assert_eq!(codex.see(&[process(7, 30, "/w/shop")], now())[0].session_id, None);
        let resumed = AgentProcess { resumed: true, ..process(7, 30, "/w/shop") };
        assert_eq!(codex.see(&[resumed], now() + 5_000)[0].session_id.as_deref(), Some("old"));
    }

    #[test]
    fn the_record_a_process_has_open_is_its_own_whatever_the_folder_says() {
        let mut codex = Codex::new();
        let open = codex.record("mine", 1, "/w/elsewhere", json!({}), &[event("task_complete")]).canonicalize().unwrap();
        codex.record("newer", 5, "/w/shop", json!({}), &[]);
        codex.1.open_files = Box::new(move |pids| if pids.contains(&70) { vec![open.clone()] } else { vec![] });
        let npm = AgentProcess { pids: vec![7, 70], ..process(7, 0, "/w/shop") };
        let rows = codex.see(&[npm, process(8, 4, "/w/shop")], now());
        assert_eq!(rows.iter().map(|s| s.session_id.as_deref()).collect::<Vec<_>>(), [Some("mine"), Some("newer")]);
        assert_eq!(rows[0].cwd, "/w/elsewhere");
    }

    #[test]
    fn subagents_belong_to_their_session() {
        let mut codex = Codex::new();
        codex.record("main", 1, "/w/shop", json!({}), &[event("task_started")]);
        let child = |name: &str| json!({ "session_id": "main", "agent_path": format!("/root/{name}"), "source": { "subagent": { "thread_spawn": {} } } });
        codex.record("s1", 2, "/w/shop", child("tests"), &[event("task_started"), item(json!({ "type": "AgentMessage", "content": [{ "type": "text", "text": "Reading" }] }))]);
        let docs = codex.record("s2", 3, "/w/shop", child("docs"), &[event("task_complete")]);
        let s = &codex.see(&[process(7, 0, "/w/shop")], now())[0];
        assert_eq!(s.subagents[1].record.as_ref(), Some(&docs), "it stands among the records of the sessions");
        let sent = serde_json::to_value(s).unwrap();
        assert_eq!((&sent["subagents"][1]["description"], &sent["subagents"][1]["record"], &sent["record"]), (&json!("docs"), &Value::Null, &Value::Null), "the page gets no path of a file");
        assert!(!sent["subagents"].to_string().contains("jsonl"), "under no other name either: {sent}");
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
