//! `<claude dir>/sessions/<pid>.json`: one status file per running Claude Code session.
//! The format is internal to Claude Code, so nothing here may fail on a surprise.

use crate::tools::CLAUDE;
use crate::types::{Session, Source, Status};
use serde_json::Value;
use std::collections::HashMap;
use std::fs;
use std::io::ErrorKind;
use std::path::Path;

/// How long a process may appear to start after its own status file was written before we
/// conclude that the pid was reused by some other program.
const PID_REUSE_SLACK_MS: i64 = 60_000;

/// `<pid>.json` only. The `.key` files beside them are secrets and are never opened.
pub fn is_status_file(name: &str) -> bool {
    match name.strip_suffix(".json") {
        Some(stem) => !stem.is_empty() && stem.bytes().all(|b| b.is_ascii_digit()),
        None => false,
    }
}

pub(crate) fn text(v: &Value, field: &str) -> String {
    v[field].as_str().unwrap_or("").to_string()
}

pub(crate) fn millis(v: &Value, field: &str) -> Option<i64> {
    v[field].as_f64().filter(|n| *n > 0.0).map(|n| n as i64)
}

/// The fields that the status files and `claude agents --json` share.
pub(crate) fn session_from(v: &Value, status: &str, source: Source) -> Session {
    let pid = v["pid"].as_u64().and_then(|p| u32::try_from(p).ok());
    let session_id = v["sessionId"].as_str().filter(|s| !s.is_empty()).map(str::to_string);
    let key = match (&session_id, pid) {
        (Some(id), _) => format!("claude:{id}"),
        (None, Some(pid)) => format!("claude:pid{pid}"),
        (None, None) => format!("claude:{}", text(v, "id")),
    };
    let kind = text(v, "kind");
    Session {
        tool: CLAUDE,
        account: String::new(),
        key,
        pid,
        session_id,
        name: text(v, "name"),
        cwd: text(v, "cwd"),
        kind: if kind.is_empty() { "interactive".into() } else { kind },
        status: Status::parse(status),
        waiting_for: v["waitingFor"].as_str().map(str::to_string),
        started_at: millis(v, "startedAt"),
        since: None,
        doing: None,
        subagents: vec![],
        subagent_total: 0,
        subagent_running: 0,
        source,
        job: v["id"].as_str().filter(|_| v["kind"] == "background").map(str::to_string),
        ask: None,
        says: None,
        meter: None,
        terminal: None,
        record: None,
    }
}

/// How many refreshes in a row an unreadable file may keep its session on the board.
const MAX_MISSES: u32 = 5;

struct Kept {
    session: Session,
    updated: Option<i64>,
    misses: u32,
}

/// Claude Code rewrites its status files in place, so now and then one is read half-written
/// (or, on Windows, while a virus scanner holds it). That must not make the session blink.
#[derive(Default)]
pub struct StatusFiles {
    last_good: HashMap<u32, Kept>,
}

impl StatusFiles {
    /// `running` takes pids and returns the start time (ms) of each one that is alive.
    /// `None` means the folder could not be read, which is different from "no sessions".
    pub fn read(&mut self, dir: &Path, running: &mut dyn FnMut(&[u32]) -> HashMap<u32, i64>) -> Option<Vec<Session>> {
        let mut kept: HashMap<u32, Kept> = HashMap::new();
        for entry in fs::read_dir(dir).ok()?.flatten() {
            let name = entry.file_name();
            let Some(name) = name.to_str().filter(|n| is_status_file(n)) else { continue };
            let Ok(pid) = name.trim_end_matches(".json").parse::<u32>() else { continue };
            let content = fs::read(entry.path());
            if content.as_ref().is_err_and(|e| e.kind() == ErrorKind::NotFound) {
                continue; // The session ended a moment ago.
            }
            match content.ok().and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok()) {
                Some(v) => {
                    let Some(status) = v["status"].as_str() else { continue };
                    let session = session_from(&v, status, Source::Files);
                    if session.pid == Some(pid) {
                        kept.insert(pid, Kept { session, updated: millis(&v, "updatedAt"), misses: 0 });
                    }
                }
                None => {
                    if let Some(old) = self.last_good.remove(&pid).filter(|old| old.misses < MAX_MISSES) {
                        kept.insert(pid, Kept { misses: old.misses + 1, ..old });
                    }
                }
            }
        }
        let pids: Vec<u32> = kept.keys().copied().collect();
        let alive = if pids.is_empty() { HashMap::new() } else { running(&pids) };
        kept.retain(|pid, k| match (alive.get(pid), k.updated) {
            (Some(started), Some(updated)) => *started <= updated.saturating_add(PID_REUSE_SLACK_MS),
            (Some(_), None) => true,
            (None, _) => false,
        });
        let mut sessions: Vec<Session> = kept.values().map(|k| k.session.clone()).collect();
        sessions.sort_by_key(|s| s.pid);
        self.last_good = kept;
        Some(sessions)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::FakeHome;
    use serde_json::json;

    fn read_session_files(dir: &Path, running: &mut dyn FnMut(&[u32]) -> HashMap<u32, i64>) -> Option<Vec<Session>> {
        StatusFiles::default().read(dir, running)
    }
    fn all_alive(pids: &[u32]) -> HashMap<u32, i64> {
        pids.iter().map(|p| (*p, 0)).collect()
    }

    #[test]
    fn only_pid_json_files_are_status_files() {
        assert!(is_status_file("123.json"));
        for name in ["123.key", "abc.json", "123.json.bak", "../1.json", ".json", "12 3.json", "123.abc.key"] {
            assert!(!is_status_file(name), "{name}");
        }
    }

    #[test]
    fn reads_a_live_session() {
        let home = FakeHome::new();
        home.session(101, json!({ "sessionId": "s-1", "name": "fix login", "cwd": "/Users/me/shop", "kind": "interactive", "status": "busy", "startedAt": 1798000000000i64 }));
        let list = read_session_files(&home.sessions_dir, &mut all_alive).unwrap();
        assert_eq!(
            serde_json::to_value(&list).unwrap(),
            json!([{
                "tool": "claude", "key": "claude:s-1", "pid": 101, "sessionId": "s-1", "name": "fix login", "cwd": "/Users/me/shop",
                "kind": "interactive", "status": "busy", "waitingFor": null, "startedAt": 1798000000000i64, "since": null, "doing": null,
                "subagents": [], "subagentTotal": 0, "subagentRunning": 0, "source": "files",
            }])
        );
    }

    #[test]
    fn skips_dead_pids_missing_status_broken_json_and_key_files() {
        let home = FakeHome::new();
        home.session(101, json!({ "status": "idle" }));
        home.session(102, json!({ "status": "busy" }));
        home.session(103, json!({ "name": "no status" }));
        home.raw("104.json", "{not json");
        home.raw("105.key", "secret");
        home.raw("106.json", "null");
        let list = read_session_files(&home.sessions_dir, &mut |pids| {
            pids.iter().filter(|p| **p != 102).map(|p| (*p, 0)).collect()
        });
        assert_eq!(list.unwrap().iter().map(|s| s.pid).collect::<Vec<_>>(), [Some(101)]);
    }

    #[test]
    fn a_reused_pid_is_not_a_session() {
        let home = FakeHome::new();
        home.session(101, json!({ "status": "busy", "updatedAt": 1_000_000 }));
        let at = |started: i64| {
            read_session_files(&home.sessions_dir, &mut |pids| pids.iter().map(|p| (*p, started)).collect()).unwrap().len()
        };
        assert_eq!(at(900_000), 1);
        assert_eq!(at(9_000_000), 0);
    }

    #[test]
    fn unknown_status_and_missing_fields_get_safe_values() {
        let home = FakeHome::new();
        home.session(101, json!({ "status": "dreaming" }));
        let s = &read_session_files(&home.sessions_dir, &mut all_alive).unwrap()[0];
        assert_eq!((s.status, s.key.as_str(), s.name.as_str(), s.kind.as_str()), (Status::Unknown, "claude:pid101", "", "interactive"));
        assert_eq!((s.session_id.clone(), s.started_at), (None, None));
    }

    #[test]
    fn a_missing_folder_is_none_and_an_empty_one_is_empty() {
        let home = FakeHome::new();
        assert!(read_session_files(Path::new("/nope/sessions"), &mut all_alive).is_none());
        assert!(read_session_files(&home.sessions_dir, &mut all_alive).unwrap().is_empty());
    }

    #[test]
    fn an_absurd_time_does_not_overflow() {
        let home = FakeHome::new();
        home.session(101, json!({ "status": "busy", "updatedAt": 1e300 }));
        assert_eq!(read_session_files(&home.sessions_dir, &mut all_alive).unwrap().len(), 1);
    }
}
