//! Every tool except Claude Code. They are found as running programs. Codex and Antigravity
//! also keep records that say what they are doing; for the rest the board only says "open".

use crate::antigravity::AntigravityReader;
use crate::codex::CodexReader;
use crate::monitor::{AgentAdapter, Health};
use crate::procs::AgentProcess;
use crate::subagents::to_ms;
use crate::tools::{ANTIGRAVITY, CODEX};
use crate::types::{Session, Source, Status};
use std::fs;
use std::path::Path;

/// Start times are whole seconds, and a record can be stamped just before its process.
pub(crate) const START_SLACK_MS: i64 = 2_000;

/// Size and modified time (ms). Both, because either can stay the same across a write.
pub(crate) type Stamp = (u64, i64);

pub(crate) fn stamp(path: &Path) -> Option<Stamp> {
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
        doing: None,
        subagents: vec![],
        subagent_total: 0,
        subagent_running: 0,
        source: Source::Files,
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
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::by_id;

    #[test]
    fn a_tool_without_records_is_simply_open() {
        let grok = AgentProcess { tool: by_id("grok").unwrap(), pid: 9, cwd: "/w/shop".into(), started_at: 5_000 };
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
}
