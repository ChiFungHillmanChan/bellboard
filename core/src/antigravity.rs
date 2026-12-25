//! Antigravity's CLI (`agy`): `history.jsonl` says which conversation belongs to which folder,
//! and each conversation has a transcript under `brain/<id>/.system_generated/logs/`.

use crate::others::{link, stamp, status_of, Record, Stamp, START_SLACK_MS};
use crate::procs::AgentProcess;
use crate::subagents::to_ms;
use crate::transcript::{one_line, scan_tail, time_ms, Tail};
use crate::types::{Doing, Session};
use serde_json::Value;
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

pub struct AntigravityReader {
    dir: PathBuf,
    history: Option<(Stamp, Vec<Prompt>)>,
    linked: HashMap<u32, String>,
    tails: HashMap<String, (Stamp, Tail)>,
}

/// One line of the history: something typed in a folder.
#[derive(Clone, Debug)]
struct Prompt {
    at: i64,
    folder: String,
    /// Missing from the prompt that starts a conversation.
    conversation: Option<String>,
}

impl AntigravityReader {
    pub fn new(dir: PathBuf) -> Self {
        AntigravityReader { dir, history: None, linked: HashMap::new(), tails: HashMap::new() }
    }

    pub fn describe(&mut self, agents: &mut [(&AgentProcess, &mut Session)]) {
        if agents.is_empty() {
            self.tails.clear();
            return;
        }
        self.read_history();
        let processes: Vec<&AgentProcess> = agents.iter().map(|(p, _)| *p).collect();
        let oldest = processes.iter().map(|p| p.started_at).min().unwrap_or(0) - START_SLACK_MS;
        let mut records = self.records(oldest);
        // `agy -p` writes no history. With a single process there is no doubt whose it is.
        if let ([only], true) = (&processes[..], records.is_empty()) {
            records.extend(self.made_since(oldest).pop().map(|(at, id)| Record { id, folder: only.cwd.clone(), created: at, written: at, place: 0 }));
        }
        link(&mut self.linked, &processes, &records, |_, _| true);
        for (process, session) in agents.iter_mut() {
            let Some(id) = self.linked.get(&process.pid).cloned() else { continue };
            let tail = self.tail(&id);
            session.status = status_of(&tail);
            session.doing = tail.doing;
            session.record = Some(transcript(&self.dir, &id));
            session.session_id = Some(id);
        }
        let linked = &self.linked;
        self.tails.retain(|id, _| linked.values().any(|l| l == id));
    }

    /// The conversations that were typed in since `oldest`.
    fn records(&self, oldest: i64) -> Vec<Record> {
        let mut records: Vec<Record> = vec![];
        let made = self.made_since(oldest);
        let prompts = self.history.iter().flat_map(|(_, prompts)| prompts).filter(|p| p.at >= oldest);
        for prompt in prompts {
            // The first prompt comes without an id, and its conversation's folder appears just after.
            let id = prompt.conversation.clone().or_else(|| {
                let unnamed = |id: &String| !self.history.iter().flat_map(|(_, all)| all).any(|p| p.at < prompt.at && p.conversation.as_ref() == Some(id));
                let made = made.iter().find(|(at, id)| *at >= prompt.at - START_SLACK_MS && *at <= prompt.at + 60_000 && unnamed(id));
                made.map(|(_, id)| id.clone())
            });
            let Some(id) = id else { continue };
            match records.iter_mut().find(|r| r.id == id) {
                Some(record) => record.written = prompt.at,
                None => records.push(Record { id, folder: prompt.folder.clone(), created: prompt.at, written: prompt.at, place: 0 }),
            }
        }
        records
    }

    fn read_history(&mut self) {
        let path = self.dir.join("history.jsonl");
        let now = stamp(&path);
        if now == self.history.as_ref().map(|(at, _)| *at) {
            return;
        }
        self.history = now.and_then(|now| {
            let mut file = File::open(&path).ok()?;
            file.seek(SeekFrom::Start(now.0.saturating_sub(500_000))).ok()?;
            let mut bytes = vec![];
            file.take(500_000).read_to_end(&mut bytes).ok()?;
            let prompts = bytes.split(|b| *b == b'\n').filter_map(|line| {
                let v: Value = serde_json::from_slice(line).ok()?;
                if v["display"].as_str().is_some_and(|d| d.starts_with('/')) {
                    return None; // a command for the program, such as /model
                }
                Some(Prompt { at: v["timestamp"].as_i64()?, folder: v["workspace"].as_str()?.into(), conversation: v["conversationId"].as_str().map(str::to_string) })
            });
            Some((now, prompts.collect()))
        });
    }


    /// Conversations whose folder was made since then, oldest first.
    fn made_since(&self, oldest: i64) -> Vec<(i64, String)> {
        let dirs = fs::read_dir(self.dir.join("brain")).into_iter().flatten().flatten();
        let mut made: Vec<(i64, String)> = dirs
            .filter_map(|d| {
                let meta = d.metadata().ok()?;
                Some((to_ms(meta.created().or(meta.modified()).ok()?), d.file_name().into_string().ok()?))
            })
            .filter(|(at, _)| *at >= oldest)
            .collect();
        made.sort();
        made
    }

    fn tail(&mut self, id: &str) -> Tail {
        let path: &Path = &transcript(&self.dir, id);
        let Some(now) = stamp(path) else { return Tail::default() };
        if let Some((at, tail)) = self.tails.get(id) {
            if *at == now {
                return tail.clone();
            }
        }
        let tail = scan_tail(path, now.0, read_line).unwrap_or_default();
        self.tails.insert(id.to_string(), (now, tail.clone()));
        tail
    }
}

pub(crate) fn transcript(dir: &Path, id: &str) -> PathBuf {
    dir.join("brain").join(id).join(".system_generated").join("logs").join("transcript.jsonl")
}

/// Everything typed in a conversation that has an id: the id, the folder, the words, the time.
pub(crate) fn prompts(dir: &Path) -> Vec<(String, String, String, i64)> {
    let bytes = fs::read(dir.join("history.jsonl")).unwrap_or_default();
    let prompt = |line: &[u8]| {
        let v: Value = serde_json::from_slice(line).ok()?;
        let words = v["display"].as_str().filter(|d| !d.starts_with('/'))?;
        Some((v["conversationId"].as_str()?.into(), v["workspace"].as_str()?.into(), words.into(), v["timestamp"].as_i64()?))
    };
    bytes.split(|b| *b == b'\n').filter_map(prompt).collect()
}

fn read_line(entry: &Value) -> Option<Tail> {
    let at = time_ms(&entry["created_at"]);
    let content = entry["content"].as_str().unwrap_or("");
    let (text, ended) = match entry["type"].as_str()? {
        "PLANNER_RESPONSE" => match entry["tool_calls"].as_array().and_then(|calls| calls.last()) {
            Some(call) => (tool_call(call), false),
            None => (one_line(content, 160), entry["status"] == "DONE"),
        },
        "USER_INPUT" => {
            let typed = one_line(typed(content), 160);
            (if typed.is_empty() { typed } else { format!("› {typed}") }, false)
        }
        _ => (String::new(), false),
    };
    Some(Tail { doing: (!text.is_empty()).then_some(Doing { text, at }), ended })
}

/// What was typed is wrapped, and followed by notes from the program.
pub(crate) fn typed(content: &str) -> &str {
    let typed = content.split_once("<USER_REQUEST>").map_or(content, |(_, rest)| rest);
    typed.split("</USER_REQUEST>").next().unwrap_or("").trim()
}

pub(crate) fn tool_call(call: &Value) -> String {
    let args = &call["args"];
    let detail = ["CommandLine", "Path", "AbsolutePath", "TargetFile", "query", "Query", "Url", "toolSummary"].iter().find_map(|k| args[*k].as_str());
    // Some versions store each value as JSON inside a string: "\"ls\"".
    let detail = one_line(detail.unwrap_or("").trim_matches('"'), 200);
    format!("{}  {detail}", call["name"].as_str().unwrap_or("")).trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::others::row;
    use crate::types::Status;
    use crate::tools::by_id;
    use serde_json::json;

    fn process(pid: u32, started_at: i64, cwd: &str) -> AgentProcess {
        AgentProcess { cwd: cwd.into(), ..crate::testkit::process(by_id("antigravity").unwrap(), pid, started_at) }
    }
    fn see(reader: &mut AntigravityReader, processes: &[AgentProcess]) -> Vec<Session> {
        let mut rows: Vec<Session> = processes.iter().map(row).collect();
        reader.describe(&mut processes.iter().zip(rows.iter_mut()).collect::<Vec<_>>());
        rows
    }
    fn conversation(dir: &Path, id: &str, lines: &[Value]) {
        let logs = dir.join("brain").join(id).join(".system_generated/logs");
        fs::create_dir_all(&logs).unwrap();
        fs::write(logs.join("transcript.jsonl"), lines.iter().map(|l| format!("{l}\n")).collect::<String>()).unwrap();
    }
    fn asked() -> Value {
        json!({ "type": "USER_INPUT", "status": "DONE", "created_at": "2026-12-25T10:00:00Z", "content": "<USER_REQUEST>\nfix it\n</USER_REQUEST>\n<ADDITIONAL_METADATA>x" })
    }
    fn runs(command: &str) -> Value {
        json!({ "type": "PLANNER_RESPONSE", "status": "DONE", "created_at": "2026-12-25T10:00:01Z", "tool_calls": [{ "name": "run_command", "args": { "CommandLine": command } }] })
    }

    #[test]
    fn each_process_gets_the_conversation_typed_in_its_folder() {
        let dir = tempfile::tempdir().unwrap();
        let history = [
            json!({ "display": "old", "timestamp": 1_000, "workspace": "/w/shop", "conversationId": "before" }),
            json!({ "display": "/model", "timestamp": 200_000, "workspace": "/w/shop" }),
            json!({ "display": "fix it", "timestamp": 210_000, "workspace": "/w/shop", "conversationId": "shop" }),
            json!({ "display": "write", "timestamp": 220_000, "workspace": "/w/notes", "conversationId": "notes" }),
        ];
        fs::write(dir.path().join("history.jsonl"), history.map(|l| format!("{l}\n")).concat() + "{half").unwrap();
        conversation(dir.path(), "shop", &[asked(), runs("npm test"), json!({ "type": "GENERIC", "content": "output" })]);
        conversation(dir.path(), "notes", &[asked(), json!({ "type": "PLANNER_RESPONSE", "status": "DONE", "content": "All\ndone." })]);
        let rows = see(&mut AntigravityReader::new(dir.path().into()), &[process(1, 100_000, "/w/shop"), process(2, 100_000, "/w/notes"), process(3, 100_000, "/w/empty")]);
        let seen: Vec<_> = rows.iter().map(|s| (s.status, s.doing.as_ref().map(|d| d.text.as_str()))).collect();
        assert_eq!(seen, [(Status::Busy, Some("run_command  npm test")), (Status::Idle, Some("All done.")), (Status::Open, None)]);
    }

    #[test]
    fn a_single_process_without_history_uses_the_newest_conversation() {
        let dir = tempfile::tempdir().unwrap();
        conversation(dir.path(), "print", &[asked()]);
        let rows = see(&mut AntigravityReader::new(dir.path().into()), &[process(1, 100_000, "/w/shop")]);
        assert_eq!((rows[0].status, rows[0].doing.as_ref().unwrap().text.as_str()), (Status::Busy, "› fix it"));
        let later = crate::subagents::to_ms(std::time::SystemTime::now()) + 60_000;
        assert_eq!(see(&mut AntigravityReader::new(dir.path().into()), &[process(1, later, "/w/shop")])[0].status, Status::Open);
    }

    #[test]
    fn the_first_prompt_has_no_id_and_typing_does_not_swap_rows() {
        let dir = tempfile::tempdir().unwrap();
        let now = to_ms(std::time::SystemTime::now());
        let line = |at: i64, id: Option<&str>| {
            let mut line = json!({ "display": "fix it", "timestamp": at, "workspace": "/w/shop" });
            if let Some(id) = id {
                line["conversationId"] = json!(id);
            }
            format!("{line}\n")
        };
        let history = dir.path().join("history.jsonl");
        fs::write(&history, line(now, None)).unwrap();
        conversation(dir.path(), "one", &[asked(), runs("npm test")]);
        let mut reader = AntigravityReader::new(dir.path().into());
        let agents = [process(1, now - 60_000, "/w/shop"), process(2, now + 30_000, "/w/shop")];
        let ids = |rows: Vec<Session>| rows.into_iter().map(|s| s.session_id.unwrap_or_default()).collect::<Vec<_>>();
        let rows = see(&mut reader, &agents);
        assert_eq!((rows[0].status, rows[1].status), (Status::Busy, Status::Open));
        assert_eq!(ids(rows), ["one", ""]);
        conversation(dir.path(), "two", &[asked()]);
        fs::write(&history, line(now, None) + &line(now + 40_000, Some("two")) + &line(now + 50_000, Some("one"))).unwrap();
        assert_eq!(ids(see(&mut reader, &agents)), ["one", "two"], "the last one typed in is still the first agent's");
    }
}
