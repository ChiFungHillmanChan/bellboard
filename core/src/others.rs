//! Every tool except Claude Code. They are found as running programs. Codex and Antigravity
//! also keep records that say what they are doing; for the rest the board only says "open".

use crate::antigravity::AntigravityReader;
use crate::codex::CodexReader;
use crate::monitor::{AgentAdapter, Health};
use crate::procs::AgentProcess;
use crate::subagents::to_ms;
use crate::tools::{ANTIGRAVITY, CODEX};
use crate::transcript::Tail;
use crate::types::{Limit, Session, Source, Status};
use std::collections::HashMap;
use std::fs;
use std::path::Path;

/// Start times are whole seconds, and a record can be stamped just before its process.
pub(crate) const START_SLACK_MS: i64 = 2_000;

/// Size and modified time (ms). Both, because either can stay the same across a write.
pub type Stamp = (u64, i64);

pub fn stamp(path: &Path) -> Option<Stamp> {
    let meta = fs::metadata(path).ok()?;
    Some((meta.len(), to_ms(meta.modified().ok()?)))
}

/// The same folder, even through a link such as /tmp.
pub(crate) fn same_folder(a: &str, b: &str) -> bool {
    if a.is_empty() || b.is_empty() {
        return false;
    }
    a == b || matches!((fs::canonicalize(a), fs::canonicalize(b)), (Ok(a), Ok(b)) if a == b)
}

/// A session that a tool has recorded.
#[derive(Clone, Debug)]
pub(crate) struct Record {
    pub id: String,
    pub folder: String,
    pub created: i64,
    pub written: i64,
}

/// Finds out which session each process is on, from folders and times. It keeps an answer
/// for as long as it holds, and leaves out a process rather than guess.
pub(crate) fn link(linked: &mut HashMap<u32, String>, agents: &[&AgentProcess], records: &[Record]) {
    linked.retain(|pid, id| agents.iter().any(|a| a.pid == *pid) && records.iter().any(|r| r.id == *id));
    let mut records: Vec<&Record> = records.iter().collect();
    records.sort_by_key(|r| r.created);
    let written = |id: &String| records.iter().find(|r| r.id == *id).map_or(0, |r| r.written);
    for record in &records {
        if linked.values().any(|id| *id == record.id) {
            continue;
        }
        // Someone in this folder who was already running when it was made.
        let here: Vec<&&AgentProcess> = agents.iter().filter(|a| same_folder(&a.cwd, &record.folder)).collect();
        let could = || here.iter().filter(|a| a.started_at - START_SLACK_MS <= record.created);
        let free = could().filter(|a| !linked.contains_key(&a.pid)).max_by_key(|a| a.started_at);
        // Nobody free: one of them began a new session. It is the one whose old session is quiet.
        let moved = || could().filter(|a| linked.get(&a.pid).is_some_and(|id| written(id) <= record.written)).min_by_key(|a| linked.get(&a.pid).map(written));
        if let Some(agent) = free.or_else(moved) {
            linked.insert(agent.pid, record.id.clone());
        }
    }
    // Asked to go on with an earlier session: the last one written to since.
    for agent in agents.iter().filter(|a| a.resumed) {
        if linked.contains_key(&agent.pid) {
            continue;
        }
        let free = |r: &&&Record| !linked.values().any(|id| *id == r.id) && same_folder(&r.folder, &agent.cwd);
        let record = records.iter().filter(free).filter(|r| r.written >= agent.started_at - START_SLACK_MS).max_by_key(|r| r.written);
        if let Some(record) = record {
            linked.insert(agent.pid, record.id.clone());
        }
    }
}

/// A turn that has begun and not ended is work; a record that says nothing yet proves nothing.
pub(crate) fn status_of(tail: &Tail) -> Status {
    match (tail.ended, &tail.doing) {
        (true, _) => Status::Idle,
        (false, Some(_)) => Status::Busy,
        (false, None) => Status::Open,
    }
}

pub type Scan = Box<dyn FnMut() -> Vec<AgentProcess> + Send>;

pub struct OtherTools {
    scan: Scan,
    codex: CodexReader,
    antigravity: AntigravityReader,
}

impl OtherTools {
    pub fn new(scan: Scan, codex_dir: &Path, antigravity_dir: &Path) -> Self {
        OtherTools { scan, codex: CodexReader::new(codex_dir), antigravity: AntigravityReader::new(antigravity_dir.into()) }
    }
}

/// What is known from the process alone.
pub(crate) fn row(process: &AgentProcess) -> Session {
    Session {
        tool: process.tool.id,
        key: format!("{}:{}-{}", process.tool.id, process.pid, process.started_at),
        pid: Some(process.pid),
        session_id: None,
        name: String::new(),
        cwd: process.cwd.clone(),
        kind: "interactive".into(),
        status: Status::Open,
        waiting_for: None,
        started_at: Some(process.started_at),
        since: None,
        doing: None,
        subagents: vec![],
        subagent_total: 0,
        subagent_running: 0,
        source: Source::Files,
        job: None,
        ask: None,
        says: None,
        meter: None,
        terminal: None,
        record: None,
    }
}

impl AgentAdapter for OtherTools {
    fn list_sessions(&mut self, now: i64) -> Vec<Session> {
        let processes = (self.scan)();
        let mut sessions: Vec<Session> = processes.iter().map(row).collect();
        let (mut codex, mut antigravity) = (vec![], vec![]);
        for pair in processes.iter().zip(sessions.iter_mut()) {
            match pair.0.tool.id {
                CODEX => codex.push(pair),
                ANTIGRAVITY => antigravity.push(pair),
                _ => {}
            }
        }
        self.codex.describe(&mut codex, now);
        self.antigravity.describe(&mut antigravity);
        sessions
    }

    fn health(&self) -> Health {
        Health { source: Source::Files, last_error: None }
    }

    fn limits(&self) -> Vec<Limit> {
        self.codex.limit.into_iter().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::process;
    use crate::tools::by_id;

    #[test]
    fn a_tool_without_records_is_simply_open() {
        let grok = AgentProcess { cwd: "/w/shop".into(), ..process(by_id("grok").unwrap(), 9, 5_000) };
        let mut others = OtherTools::new(Box::new(move || vec![grok.clone()]), Path::new("/nope"), Path::new("/nope"));
        let s = &others.list_sessions(10_000)[0];
        assert_eq!((s.tool, s.key.as_str(), s.status, s.cwd.as_str()), ("grok", "grok:9-5000", Status::Open, "/w/shop"));
    }

    #[test]
    fn links_to_the_same_folder_match() {
        let dir = tempfile::tempdir().unwrap();
        let real = dir.path().canonicalize().unwrap();
        assert!(same_folder(dir.path().to_str().unwrap(), real.to_str().unwrap()));
        assert!(!same_folder("", "") && !same_folder("/nope/a", "/nope/b"));
        assert!(same_folder("/nope/a", "/nope/a"));
    }

    fn linked(kept: &mut HashMap<u32, String>, agents: &[(u32, i64)], records: &[(&str, i64, i64)]) -> Vec<String> {
        let agents: Vec<AgentProcess> = agents.iter().map(|(pid, at)| AgentProcess { cwd: "/w".into(), ..process(by_id("codex").unwrap(), *pid, *at) }).collect();
        let records: Vec<Record> = records.iter().map(|(id, created, written)| Record { id: id.to_string(), folder: "/w".into(), created: *created, written: *written }).collect();
        link(kept, &agents.iter().collect::<Vec<_>>(), &records);
        agents.iter().map(|a| kept.get(&a.pid).cloned().unwrap_or_default()).collect()
    }

    #[test]
    fn a_new_agent_never_takes_the_session_of_a_working_one() {
        let kept = &mut HashMap::new();
        // The second agent has no prompt yet, and the first one goes on writing.
        assert_eq!(linked(kept, &[(1, 0), (2, 50_000)], &[("a", 10_000, 90_000)]), ["a", ""]);
        // Now it has one of its own, and typing in either changes nothing.
        assert_eq!(linked(kept, &[(1, 0), (2, 50_000)], &[("a", 10_000, 95_000), ("b", 92_000, 93_000)]), ["a", "b"]);
        assert_eq!(linked(kept, &[(1, 0), (2, 50_000)], &[("a", 10_000, 95_000), ("b", 92_000, 99_000)]), ["a", "b"]);
        // The first one begins a new session.
        assert_eq!(linked(kept, &[(1, 0), (2, 50_000)], &[("a", 10_000, 95_000), ("b", 92_000, 99_000), ("c", 100_000, 100_000)]), ["c", "b"]);
        // It ends. Its sessions go to nobody.
        assert_eq!(linked(kept, &[(2, 50_000)], &[("a", 10_000, 95_000), ("b", 92_000, 99_000)]), ["b"]);
        assert_eq!(linked(&mut HashMap::new(), &[(3, 200_000)], &[("a", 10_000, 95_000), ("b", 92_000, 210_000)]), [""], "written after the start, but not asked to go on with it");
    }
}
