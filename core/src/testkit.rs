//! A throwaway `.claude` folder. Tests never read the real one and never start the real `claude`.

use serde_json::{json, Value};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

pub const AT: &str = "2026-12-25T10:00:00.000Z";

pub fn assistant_text(text: &str) -> Value {
    json!({ "type": "assistant", "timestamp": AT, "message": { "content": [{ "type": "text", "text": text }] } })
}
pub fn assistant_tool(name: &str, input: Value) -> Value {
    json!({ "type": "assistant", "timestamp": AT, "message": { "content": [{ "type": "tool_use", "name": name, "input": input }] } })
}
pub fn user_text(text: &str) -> Value {
    json!({ "type": "user", "timestamp": AT, "message": { "content": text } })
}

fn jsonl(lines: &[Value]) -> String {
    lines.iter().map(|l| format!("{l}\n")).collect()
}

pub fn append(path: &Path, text: &str) {
    fs::OpenOptions::new().append(true).open(path).unwrap().write_all(text.as_bytes()).unwrap();
}

pub struct FakeHome {
    _base: tempfile::TempDir,
    pub claude_dir: PathBuf,
    pub sessions_dir: PathBuf,
}

impl FakeHome {
    pub fn new() -> Self {
        let base = tempfile::tempdir().unwrap();
        let claude_dir = base.path().join(".claude");
        let sessions_dir = claude_dir.join("sessions");
        fs::create_dir_all(&sessions_dir).unwrap();
        fs::create_dir_all(claude_dir.join("projects")).unwrap();
        FakeHome { _base: base, claude_dir, sessions_dir }
    }

    pub fn session(&self, pid: u32, mut fields: Value) {
        fields["pid"] = json!(pid);
        self.raw(&format!("{pid}.json"), &fields.to_string());
    }

    pub fn raw(&self, name: &str, content: &str) {
        fs::write(self.sessions_dir.join(name), content).unwrap();
    }

    pub fn transcript(&self, cwd: &str, session_id: &str, lines: &[Value]) -> PathBuf {
        let dir = self.claude_dir.join("projects").join(crate::transcript::project_slug(cwd));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join(format!("{session_id}.jsonl"));
        fs::write(&path, jsonl(lines)).unwrap();
        path
    }

    pub fn subagent(&self, transcript: &Path, id: &str, meta: Option<Value>, lines: &[Value]) -> PathBuf {
        let dir = transcript.with_extension("").join("subagents");
        fs::create_dir_all(&dir).unwrap();
        if let Some(meta) = meta {
            fs::write(dir.join(format!("agent-{id}.meta.json")), meta.to_string()).unwrap();
        }
        let path = dir.join(format!("agent-{id}.jsonl"));
        fs::write(&path, jsonl(lines)).unwrap();
        path
    }
}

/// An empty home and a shell of the system, for a test that starts the shell as the app does: it reads every
/// start-up file, and those of whoever runs the tests are not for it. Which home and which shell is in the
/// environment. That is one for all tests of this program, so those that need it wait for each other.
#[cfg(unix)]
pub struct EmptyHome {
    _dir: tempfile::TempDir,
    _alone: std::sync::MutexGuard<'static, ()>,
}

#[cfg(unix)]
pub fn empty_home() -> EmptyHome {
    static ALONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let alone = ALONE.lock().unwrap_or_else(|e| e.into_inner());
    let dir = tempfile::tempdir().unwrap();
    let shell = ["/bin/zsh", "/bin/bash"].into_iter().find(|shell| Path::new(shell).is_file()).unwrap();
    std::env::set_var("HOME", dir.path());
    std::env::set_var("SHELL", shell);
    std::env::remove_var("ZDOTDIR"); // zsh would look there and not in the home
    EmptyHome { _dir: dir, _alone: alone }
}

/// The usual account of a tool.
pub fn usual(tool: &'static str) -> crate::accounts::Account {
    crate::accounts::Account { tool, name: String::new(), folder: PathBuf::new(), told: false, guest: false }
}

/// An agent with nothing special about it, in no folder.
pub fn process(tool: &'static crate::tools::Tool, pid: u32, started_at: i64) -> crate::procs::AgentProcess {
    crate::procs::AgentProcess { tool, pid, cwd: String::new(), started_at, pids: vec![pid], resumed: false, serves: false }
}

/// A Claude Code session on the board, with nothing known about it.
pub fn session(id: &str) -> crate::types::Session {
    crate::sessions::session_from(&json!({ "sessionId": id, "cwd": "/a" }), "idle", crate::types::Source::Files)
}
