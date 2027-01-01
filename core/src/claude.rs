//! Claude Code: status files, transcripts and subagents, with the CLI as fallback.

use crate::accounts::{Account, Shared};
use crate::asks::{ask_from, read_extras, Extras};
use crate::cli::{CliSource, Clis, NOT_INSTALLED};
use crate::monitor::{AgentAdapter, Health};
use crate::sessions::StatusFiles;
use crate::subagents::{to_ms, SubagentFolder};
use crate::tools::CLAUDE;
use crate::transcript::{expected_transcript, read_tail, search_transcript};
use crate::types::{Ask, Doing, Lamp, Session, Source, Status};
use crate::usage::QUESTION_ID;
use std::collections::{HashMap, HashSet};
use std::fs;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Given to the sessions that this app opens, through Claude Code's own `--settings`. It adds to
/// the user's settings for that session only and changes no file of theirs.
///
/// Claude Code writes a question into its record before the answer only when a hook wants to hear
/// about it; otherwise the record has it only afterwards, when nobody can answer it any more.
/// This hook does nothing, in every shell.
pub const SESSION_SETTINGS: &str = r#"{"hooks":{"PreToolUse":[{"matcher":"*","hooks":[{"type":"command","command":"exit 0"}]}]}}"#;

/// The same, and with a status line if there is one: see `status_line`.
pub fn session_settings(status_line: Option<Value>) -> String {
    let Some(line) = status_line else { return SESSION_SETTINGS.into() };
    let mut settings: Value = serde_json::from_str(SESSION_SETTINGS).unwrap_or_default();
    settings["statusLine"] = line;
    settings.to_string()
}

/// How long before every project folder is searched again for a missing transcript.
const SEARCH_AGAIN_MS: i64 = 20_000;

pub type Running = Box<dyn FnMut(&[u32]) -> HashMap<u32, i64> + Send>;

#[derive(Default)]
struct Known {
    transcript: Option<PathBuf>,
    searched_at: Option<i64>,
    stamp: Option<(u64, i64)>,
    doing: Option<Doing>,
    extras: Extras,
    subagents: SubagentFolder,
}

pub struct ClaudeAdapter {
    claude_dir: PathBuf,
    /// The folders of the other accounts. A conversation that goes on with another account stays
    /// in the file where it began.
    others: Vec<PathBuf>,
    files: StatusFiles,
    running: Running,
    cli: Arc<CliSource>,
    known: HashMap<String, Known>,
    source: Source,
}

impl ClaudeAdapter {
    pub fn new(claude_dir: PathBuf, cli: Arc<CliSource>, running: Running) -> Self {
        ClaudeAdapter { claude_dir, others: vec![], files: StatusFiles::default(), running, cli, known: HashMap::new(), source: Source::None }
    }
}

/// The sessions of every account. Each has a folder of its own with everything in it.
pub struct ClaudeAccounts {
    accounts: Shared,
    clis: Arc<Clis>,
    running: fn(&[u32]) -> HashMap<u32, i64>,
    open: Vec<(Account, ClaudeAdapter)>,
}

impl ClaudeAccounts {
    pub fn new(accounts: Shared, clis: Arc<Clis>, running: fn(&[u32]) -> HashMap<u32, i64>) -> Self {
        ClaudeAccounts { accounts, clis, running, open: vec![] }
    }
}

impl AgentAdapter for ClaudeAccounts {
    fn list_sessions(&mut self, now: i64) -> Vec<Session> {
        let accounts: Vec<Account> = self.accounts.lock().unwrap_or_else(|e| e.into_inner()).iter().filter(|a| a.tool == CLAUDE).cloned().collect();
        self.open.retain(|(a, _)| accounts.contains(a));
        for account in &accounts {
            if !self.open.iter().any(|(a, _)| a == account) {
                let adapter = ClaudeAdapter::new(account.folder.clone(), self.clis.of(account), Box::new(self.running));
                self.open.push((account.clone(), adapter));
            }
        }
        for (own, adapter) in &mut self.open {
            adapter.others = accounts.iter().filter(|a| *a != own).map(|a| a.folder.clone()).collect();
        }
        let sessions = self.open.iter_mut().flat_map(|(account, adapter)| {
            let mut sessions = adapter.list_sessions(now);
            for s in sessions.iter_mut().filter(|_| !account.name.is_empty()) {
                // One conversation can be in two accounts.
                s.key = s.key.replacen(CLAUDE, &account.id(), 1);
                s.account.clone_from(&account.name);
            }
            sessions
        });
        // Accounts can share a folder through a link, and then each of them finds the same agent.
        let mut seen = HashSet::new();
        sessions.filter(|s| (s.pid.is_none() && s.session_id.is_none()) || seen.insert((s.pid, s.session_id.clone(), s.job.clone()))).collect()
    }

    /// Of the usual account: another one that has never been used is nothing to be warned about.
    fn health(&self) -> Health {
        let usual = self.open.iter().find(|(a, _)| a.name.is_empty());
        usual.map_or(Health { source: Source::Files, last_error: None }, |(_, adapter)| adapter.health())
    }
}

/// What this session asks at this very moment, read again from its files: the board can be a
/// second or more behind, and a key must never answer something newer than what was read.
pub fn asks_now(claude_dir: &Path, s: &Session) -> Option<Ask> {
    let file = fs::read(claude_dir.join("sessions").join(format!("{}.json", s.pid?))).ok()?;
    let v: Value = serde_json::from_slice(&file).ok()?;
    if v["status"] != "waiting" || v["sessionId"].as_str() != s.session_id.as_deref() {
        return None;
    }
    ask_from(v["waitingFor"].as_str().unwrap_or(""), &read_extras(s.record.as_ref()?).pending, s.subagent_running)
}

/// Whether this session waits for an answer at this very moment, also when it is not certain what it
/// asks. Something that is typed for the input line must not go to a question. A version that writes no
/// file for it is only known as the board shows it.
pub fn waits_now(claude_dir: &Path, s: &Session) -> bool {
    let file = s.pid.and_then(|pid| fs::read(claude_dir.join("sessions").join(format!("{pid}.json"))).ok());
    file.map_or(s.lamp() == Lamp::Waiting, |file| serde_json::from_slice::<Value>(&file).map_or(true, |v| v["status"] == "waiting"))
}

/// Whether this session has nothing to do at this very moment. The board can still show it like that when it has just begun:
/// while the file is half written, the last state that could be read stays. Then nobody can tell, and it counts as busy.
pub fn idle_now(claude_dir: &Path, s: &Session) -> bool {
    let file = s.pid.and_then(|pid| fs::read(claude_dir.join("sessions").join(format!("{pid}.json"))).ok());
    s.lamp() == Lamp::Idle && file.is_none_or(|file| serde_json::from_slice::<Value>(&file).is_ok_and(|v| v["status"] == "idle"))
}

impl AgentAdapter for ClaudeAdapter {
    fn list_sessions(&mut self, now: i64) -> Vec<Session> {
        let mut files = self.files.read(&self.claude_dir.join("sessions"), &mut self.running);
        let mut cli = self.cli.state();
        for list in files.iter_mut().chain([&mut cli.list]) {
            list.retain(|s| s.session_id.as_deref() != Some(QUESTION_ID));
        }
        self.source = match &files {
            Some(list) if !list.is_empty() => Source::Files,
            _ if !cli.list.is_empty() => Source::Cli,
            Some(_) => Source::Files,
            None if cli.worked => Source::Cli,
            None => Source::None,
        };
        let mut sessions = files.unwrap_or_default();
        if sessions.is_empty() {
            sessions = cli.list;
            // This list can be two minutes old: drop what has ended since.
            let pids: Vec<u32> = sessions.iter().filter_map(|s| s.pid).collect();
            if !pids.is_empty() {
                let alive = (self.running)(&pids);
                sessions.retain(|s| s.pid.is_none_or(|pid| alive.contains_key(&pid)));
            }
        } else {
            // The short id that `claude stop` and `claude attach` want is only in this list.
            for s in sessions.iter_mut().filter(|s| s.kind == "background" && s.job.is_none()) {
                s.job = cli.list.iter().find(|c| c.key == s.key).and_then(|c| c.job.clone());
            }
            let extra = cli.list.into_iter().filter(|c| c.pid.is_none() && !sessions.iter().any(|s| s.key == c.key));
            let extra: Vec<Session> = extra.collect();
            sessions.extend(extra);
        }

        for session in &mut sessions {
            let Some(id) = session.session_id.clone() else { continue };
            let known = self.known.entry(id.clone()).or_default();
            if known.transcript.is_none() {
                known.transcript = expected_transcript(&self.claude_dir, &id, &session.cwd);
            }
            if known.transcript.is_none() && known.searched_at.is_none_or(|at| (now - at).abs() >= SEARCH_AGAIN_MS) {
                known.searched_at = Some(now);
                known.transcript = std::iter::once(&self.claude_dir).chain(&self.others).find_map(|dir| search_transcript(dir, &id));
            }
            let Some(path) = &known.transcript else { continue };
            match fs::metadata(path) {
                Ok(meta) => {
                    let stamp = Some((meta.len(), meta.modified().map_or(0, to_ms)));
                    if stamp != known.stamp {
                        known.stamp = stamp;
                        known.extras = read_extras(path);
                        known.doing = read_tail(path, meta.len()).and_then(|tail| tail.doing).or(known.doing.take());
                    }
                }
                Err(_) => {
                    known.transcript = None;
                    continue;
                }
            }
            let list = known.subagents.list(path, now);
            session.doing = known.doing.clone();
            session.meter = known.extras.meter;
            session.record = Some(path.clone());
            if session.status == Status::Waiting {
                session.ask = ask_from(session.waiting_for.as_deref().unwrap_or(""), &known.extras.pending, list.running);
            }
            session.subagents = list.items;
            session.subagent_total = list.total;
            session.subagent_running = list.running;
        }
        self.known.retain(|id, _| sessions.iter().any(|s| s.session_id.as_ref() == Some(id)));
        sessions
    }

    fn health(&self) -> Health {
        let last_error = self.cli.state().last_error;
        // Someone who only uses other tools has nothing to be warned about.
        if self.source == Source::None && last_error.as_deref() == Some(NOT_INSTALLED) {
            return Health { source: Source::Files, last_error: None };
        }
        Health { source: self.source, last_error }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::{append, assistant_text, assistant_tool, FakeHome};
    use serde_json::json;

    const NOW: i64 = 1_798_193_000_000;

    fn make(home: &FakeHome, answer: Result<&str, &str>) -> ClaudeAdapter {
        let answer = answer.map(str::to_string).map_err(str::to_string);
        let cli = Arc::new(CliSource::new(Box::new(move || answer.clone())));
        cli.refresh();
        ClaudeAdapter::new(home.claude_dir.clone(), cli, Box::new(|pids| pids.iter().map(|p| (*p, 0)).collect()))
    }
    fn keys(list: &[Session]) -> Vec<(&str, Source)> {
        list.iter().map(|s| (s.key.as_str(), s.source)).collect()
    }

    #[test]
    fn files_first_plus_background_sessions_only_the_cli_knows() {
        let home = FakeHome::new();
        home.session(101, json!({ "sessionId": "s-1", "status": "busy" }));
        let mut a = make(&home, Ok(r#"[{"sessionId":"s-1","pid":101,"status":"busy"},{"sessionId":"bg-9","pid":null,"status":"blocked","kind":"background"}]"#));
        assert_eq!(keys(&a.list_sessions(NOW)), [("claude:s-1", Source::Files), ("claude:bg-9", Source::Cli)]);
        assert_eq!(a.health(), Health { source: Source::Files, last_error: None });

        home.session(102, json!({ "sessionId": "bg-1", "status": "busy", "kind": "background" }));
        let mut a = make(&home, Ok(r#"[{"id":"ab12","sessionId":"bg-1","pid":102,"status":"busy","kind":"background"}]"#));
        assert_eq!(a.list_sessions(NOW)[1].job.as_deref(), Some("ab12"));
    }

    /// It would be there for a second or two every ten minutes, and then a notification would say that it is done.
    #[test]
    fn the_question_how_much_is_used_is_no_agent() {
        let home = FakeHome::new();
        home.session(101, json!({ "sessionId": QUESTION_ID, "status": "busy" }));
        let listed = format!(r#"[{{"sessionId":"{QUESTION_ID}","pid":101,"status":"busy"}},{{"sessionId":"c-1","pid":55,"status":"idle"}}]"#);
        let mut a = make(&home, Ok(&listed));
        assert_eq!(keys(&a.list_sessions(NOW)), [("claude:c-1", Source::Cli)], "it does not stand for the files of the others either");
        home.session(102, json!({ "sessionId": "s-1", "status": "busy" }));
        assert_eq!(keys(&a.list_sessions(NOW)), [("claude:s-1", Source::Files)]);
    }

    #[test]
    fn falls_back_to_the_cli_when_the_folder_is_gone() {
        let home = FakeHome::new();
        fs::remove_dir_all(&home.sessions_dir).unwrap();
        let mut a = make(&home, Ok(r#"[{"sessionId":"c-1","pid":55,"status":"idle"}]"#));
        assert_eq!(keys(&a.list_sessions(NOW)), [("claude:c-1", Source::Cli)]);
        assert_eq!(a.health(), Health { source: Source::Cli, last_error: None });
        a.running = Box::new(|_| HashMap::new());
        assert!(a.list_sessions(NOW).is_empty(), "a session that ended since the last CLI answer is dropped");
    }

    #[test]
    fn nothing_readable_is_none_with_the_reason() {
        let home = FakeHome::new();
        fs::remove_dir_all(&home.sessions_dir).unwrap();
        let mut a = make(&home, Err("not found"));
        assert!(a.list_sessions(NOW).is_empty());
        assert_eq!(a.health(), Health { source: Source::None, last_error: Some("not found".into()) });
    }

    #[test]
    fn every_account_and_a_conversation_that_went_on_with_another() {
        let (home, work) = (FakeHome::new(), FakeHome::new());
        home.session(101, json!({ "sessionId": "s-1", "status": "busy" }));
        work.session(102, json!({ "sessionId": "s-2", "status": "busy" }));
        let began = home.transcript("/w", "s-2", &[assistant_text("From before.")]);
        let account = |name: &str, home: &FakeHome| Account { name: name.into(), folder: home.claude_dir.clone(), ..crate::testkit::usual(CLAUDE) };
        let accounts = Shared::new(vec![account("", &home), account("work", &work)].into());
        let clis = Arc::new(Clis::new(|_| Box::new(|| Ok("[]".into()))));
        let mut a = ClaudeAccounts::new(accounts.clone(), clis, |pids| pids.iter().map(|p| (*p, 0)).collect());
        let list = a.list_sessions(NOW);
        let seen: Vec<_> = list.iter().map(|s| (s.key.as_str(), s.account.as_str(), s.record.as_ref())).collect();
        assert_eq!(seen, [("claude:s-1", "", None), ("claude@work:s-2", "work", Some(&began))], "it stays in the file where it began");
        accounts.lock().unwrap().pop();
        assert_eq!(keys(&a.list_sessions(NOW)), [("claude:s-1", Source::Files)], "its folder is gone");
        // One that shares the folder of the usual one through a link.
        accounts.lock().unwrap().push(account("same", &home));
        assert_eq!(keys(&a.list_sessions(NOW)), [("claude:s-1", Source::Files)]);
    }

    #[test]
    fn a_computer_without_claude_code_is_not_a_problem() {
        let home = FakeHome::new();
        fs::remove_dir_all(&home.claude_dir).unwrap();
        let mut a = make(&home, Err(NOT_INSTALLED));
        assert!(a.list_sessions(NOW).is_empty());
        assert_eq!(a.health(), Health { source: Source::Files, last_error: None });
    }

    #[test]
    fn an_empty_but_readable_folder_is_not_an_error() {
        let home = FakeHome::new();
        let mut a = make(&home, Ok("[]"));
        assert!(a.list_sessions(NOW).is_empty());
        assert_eq!(a.health(), Health { source: Source::Files, last_error: None });
    }

    #[test]
    fn cli_garbage_keeps_the_last_good_list() {
        let cli = CliSource::new(Box::new({
            let answers = std::sync::Mutex::new(vec!["Usage: claude …", r#"[{"sessionId":"c-1","status":"idle"}]"#]);
            move || Ok(answers.lock().unwrap().pop().unwrap().to_string())
        }));
        cli.refresh();
        cli.refresh();
        assert_eq!(cli.state().list.len(), 1);
        assert!(cli.state().last_error.is_some());
    }

    #[test]
    fn attaches_doing_and_subagents_and_keeps_the_last_good_line() {
        let home = FakeHome::new();
        home.session(101, json!({ "sessionId": "s-1", "status": "busy", "cwd": "/Users/me/shop" }));
        let path = home.transcript("/Users/me/shop", "s-1", &[assistant_tool("Bash", json!({ "command": "bun test" }))]);
        home.subagent(&path, "a1", Some(json!({})), &[assistant_text("x")]);
        let mut a = make(&home, Ok("[]"));
        let doing = |a: &mut ClaudeAdapter| a.list_sessions(NOW)[0].doing.clone().unwrap().text;
        assert_eq!(doing(&mut a), "Bash  bun test");
        assert_eq!(a.list_sessions(NOW)[0].subagent_total, 1);

        fs::write(&path, "{\"type\":\"assistant\",\"message\":{\"content\":[{\"type\":\"te").unwrap();
        assert_eq!(doing(&mut a), "Bash  bun test");
    }

    #[test]
    fn a_newer_question_is_seen_before_the_board_shows_it() {
        let ask = |id: &str, command: &str| json!({ "type": "assistant", "message": { "content": [{ "type": "tool_use", "id": id, "name": "Bash", "input": { "command": command } }] } });
        let home = FakeHome::new();
        home.session(101, json!({ "sessionId": "s-1", "status": "waiting", "waitingFor": "permission prompt", "cwd": "/w" }));
        let path = home.transcript("/w", "s-1", &[ask("t1", "ls")]);
        let s = make(&home, Ok("[]")).list_sessions(NOW).remove(0);
        assert_eq!(s.ask.as_ref().unwrap().id, "t1");
        assert_eq!(asks_now(&home.claude_dir, &s), s.ask);
        let done = json!({ "type": "user", "message": { "content": [{ "type": "tool_result", "tool_use_id": "t1", "content": "ok" }] } });
        append(&path, &format!("{done}\n{}\n", ask("t2", "git push --force")));
        assert_eq!(asks_now(&home.claude_dir, &s).unwrap().id, "t2");
        home.session(101, json!({ "sessionId": "s-1", "status": "busy", "cwd": "/w" }));
        assert_eq!(asks_now(&home.claude_dir, &s), None);
    }

    #[test]
    fn whether_it_waits_for_an_answer_at_this_moment() {
        let home = FakeHome::new();
        home.session(101, json!({ "sessionId": "s-1", "status": "idle", "cwd": "/w" }));
        let s = make(&home, Ok("[]")).list_sessions(NOW).remove(0);
        assert!(!waits_now(&home.claude_dir, &s));
        home.session(101, json!({ "sessionId": "s-1", "status": "waiting", "waitingFor": "something new", "cwd": "/w" }));
        assert_eq!((asks_now(&home.claude_dir, &s), waits_now(&home.claude_dir, &s)), (None, true), "a question that this app cannot show is one too");
        home.session(101, json!({ "sessionId": "s-2", "status": "waiting", "cwd": "/w" }));
        assert!(waits_now(&home.claude_dir, &s), "it has gone on to another conversation since");
        home.raw("101.json", "{\"pid\":101,\"sta");
        assert!(waits_now(&home.claude_dir, &s), "being written now, so nobody can tell");
        std::fs::remove_file(home.sessions_dir.join("101.json")).unwrap();
        assert!(!waits_now(&home.claude_dir, &s), "a version that writes no such file");
        let asks = Session { status: Status::Waiting, ..s };
        assert!(waits_now(&home.claude_dir, &asks), "then it is as the board shows it");
        assert!(waits_now(&home.claude_dir, &Session { pid: None, ..asks }));
    }

    #[test]
    fn whether_it_has_nothing_to_do_at_this_moment() {
        let home = FakeHome::new();
        home.session(101, json!({ "sessionId": "s-1", "status": "idle", "cwd": "/w" }));
        let s = make(&home, Ok("[]")).list_sessions(NOW).remove(0);
        assert!(idle_now(&home.claude_dir, &s));
        for status in ["busy", "shell", "waiting", "something new"] {
            home.session(101, json!({ "sessionId": "s-1", "status": status, "cwd": "/w" }));
            assert!(!idle_now(&home.claude_dir, &s), "{status}");
        }
        home.raw("101.json", "{\"pid\":101,\"sta");
        assert!(!idle_now(&home.claude_dir, &s), "being written now, so nobody can tell");
        std::fs::remove_file(home.sessions_dir.join("101.json")).unwrap();
        assert!(idle_now(&home.claude_dir, &s), "a version that writes no such file is as the board shows it");
        assert!(!idle_now(&home.claude_dir, &Session { status: Status::Busy, ..s }));
    }

    #[test]
    fn re_reads_when_the_size_changes_even_if_the_time_does_not() {
        let home = FakeHome::new();
        home.session(101, json!({ "sessionId": "s-1", "status": "busy", "cwd": "/Users/me/shop" }));
        let path = home.transcript("/Users/me/shop", "s-1", &[assistant_text("first")]);
        let mut a = make(&home, Ok("[]"));
        a.list_sessions(NOW);
        let modified = fs::metadata(&path).unwrap().modified().unwrap();
        append(&path, &format!("{}\n", assistant_text("second")));
        fs::File::options().append(true).open(&path).unwrap().set_modified(modified).unwrap();
        assert_eq!(a.list_sessions(NOW)[0].doing.as_ref().unwrap().text, "second");
    }

    #[test]
    fn a_transcript_that_appears_later_shows_at_once() {
        let home = FakeHome::new();
        home.session(101, json!({ "sessionId": "s-1", "status": "busy", "cwd": "/Users/me/shop" }));
        let mut a = make(&home, Ok("[]"));
        assert_eq!(a.list_sessions(NOW)[0].doing, None);
        home.transcript("/Users/me/shop", "s-1", &[assistant_text("hello")]);
        assert_eq!(a.list_sessions(NOW + 1_000)[0].doing.as_ref().unwrap().text, "hello");
    }

    #[test]
    fn a_status_file_caught_half_written_keeps_its_session_for_a_moment() {
        let home = FakeHome::new();
        home.session(101, json!({ "sessionId": "s-1", "status": "busy" }));
        let mut a = make(&home, Ok("[]"));
        assert_eq!(a.list_sessions(NOW).len(), 1);
        home.raw("101.json", "");
        assert_eq!(keys(&a.list_sessions(NOW)), [("claude:s-1", Source::Files)]);
        for _ in 0..10 {
            a.list_sessions(NOW);
        }
        assert!(a.list_sessions(NOW).is_empty(), "but not for ever");
        home.session(101, json!({ "sessionId": "s-1", "status": "idle" }));
        assert_eq!(a.list_sessions(NOW).len(), 1);
    }

    #[test]
    fn an_old_cli_answer_is_dropped_when_the_cli_stops_working() {
        let home = FakeHome::new();
        fs::remove_dir_all(&home.sessions_dir).unwrap();
        let answers = std::sync::Mutex::new(vec![Ok(r#"[{"sessionId":"bg","status":"blocked"}]"#.to_string())]);
        let cli = Arc::new(CliSource::new(Box::new(move || answers.lock().unwrap().pop().unwrap_or(Err("broken".to_string())))));
        cli.refresh();
        cli.refresh();
        let later = |s: u64| std::time::Instant::now() + std::time::Duration::from_secs(s);
        let state = cli.state_at(later(150));
        assert_eq!((state.list.len(), state.worked), (1, true), "while the window is closed the next answer takes two minutes");
        let gone = (0, false, Some("broken".to_string()));
        let now = |s: u64| { let state = cli.state_at(later(s)); (state.list.len(), state.worked, state.last_error) };
        assert_eq!(now(600), gone, "it is too old, whoever has not asked");
        cli.refresh();
        cli.refresh();
        assert_eq!(now(0), gone, "three times in a row it has not answered");
    }
}
