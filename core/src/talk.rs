//! A session as a conversation, for reading: what was asked, what was said, which tools ran.

use crate::tools::{ANTIGRAVITY, CLAUDE, CODEX};
use crate::transcript::{last_entries, time_ms, tool_summary};
use serde::Serialize;
use serde_json::Value;
use std::path::Path;

/// The end of a long session is what matters; the whole of it can be hundreds of megabytes.
const SPAN: u64 = 3_000_000;
const MAX_TURNS: usize = 400;
const MAX_TEXT: usize = 20_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Who {
    You,
    Agent,
    Tool,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Turn {
    pub who: Who,
    pub text: String,
    pub at: Option<i64>,
}

pub fn read_talk(tool: &str, path: &Path) -> Vec<Turn> {
    read_turns(tool, path, |entry| entry["isSidechain"] != true)
}

/// The same for the own file of a subagent. Claude Code marks every line in it as beside the session, which
/// in the file of a session means that somebody else said it.
pub fn read_sub_talk(tool: &str, path: &Path) -> Vec<Turn> {
    read_turns(tool, path, |_| true)
}

fn read_turns(tool: &str, path: &Path, belongs: fn(&Value) -> bool) -> Vec<Turn> {
    let read = match tool {
        CLAUDE => claude,
        CODEX => codex,
        ANTIGRAVITY => antigravity,
        _ => return vec![],
    };
    let mut turns: Vec<Turn> = vec![];
    for entry in last_entries(path, SPAN).into_iter().filter(belongs) {
        let at = time_ms(&entry["timestamp"]).or(time_ms(&entry["created_at"]));
        for (who, text) in read(&entry) {
            let text: String = text.trim().chars().take(MAX_TEXT).collect();
            let turn = Turn { who, text, at };
            if !turn.text.is_empty() && turns.last().is_none_or(|last| (last.who, &last.text) != (turn.who, &turn.text)) {
                turns.push(turn);
            }
        }
    }
    turns.split_off(turns.len().saturating_sub(MAX_TURNS))
}

fn claude(entry: &Value) -> Vec<(Who, String)> {
    let content = &entry["message"]["content"];
    if entry["isMeta"] == true || entry["isCompactSummary"] == true {
        return vec![];
    }
    let blocks = content.as_array().into_iter().flatten();
    let text = |b: &Value| b["text"].as_str().unwrap_or("").to_string();
    match entry["type"].as_str() {
        // Text in angle brackets was put there by Claude Code, not typed.
        Some("user") => content.as_str().map(str::to_string).into_iter().chain(blocks.map(text)).filter(|t| !t.trim_start().starts_with('<')).map(|t| (Who::You, t)).collect(),
        Some("assistant") => blocks
            .filter_map(|b| match b["type"].as_str()? {
                "text" => Some((Who::Agent, text(b))),
                "tool_use" => {
                    let name = b["name"].as_str().unwrap_or("");
                    Some((Who::Tool, format!("{name}  {}", tool_summary(name, &b["input"]))))
                }
                _ => None,
            })
            .collect(),
        _ => vec![],
    }
}

fn codex(entry: &Value) -> Vec<(Who, String)> {
    let item = &entry["payload"]["item"];
    let words = || item["content"].as_array().into_iter().flatten().filter_map(|c| c["text"].as_str()).collect::<Vec<_>>().join("\n");
    if entry["payload"]["type"] != "item_completed" {
        return vec![];
    }
    match item["type"].as_str() {
        Some("UserMessage") => vec![(Who::You, words())],
        Some("AgentMessage") => vec![(Who::Agent, words())],
        _ => crate::codex::read_line(entry).and_then(|t| t.doing).map(|d| (Who::Tool, d.text)).into_iter().collect(),
    }
}

fn antigravity(entry: &Value) -> Vec<(Who, String)> {
    let content = entry["content"].as_str().unwrap_or("");
    match entry["type"].as_str() {
        Some("USER_INPUT") => vec![(Who::You, crate::antigravity::typed(content).to_string())],
        Some("PLANNER_RESPONSE") => {
            let calls = entry["tool_calls"].as_array().into_iter().flatten().map(|c| (Who::Tool, crate::antigravity::tool_call(c)));
            std::iter::once((Who::Agent, content.to_string())).chain(calls).collect()
        }
        _ => vec![],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::{assistant_text, assistant_tool, user_text, FakeHome};
    use serde_json::json;

    fn seen(tool: &str, lines: &[Value]) -> Vec<(Who, String)> {
        let home = FakeHome::new();
        read_talk(tool, &home.transcript("/w", "s", lines)).into_iter().map(|t| (t.who, t.text)).collect()
    }

    #[test]
    fn claude_keeps_line_breaks_and_leaves_out_what_nobody_said() {
        let mut meta = user_text("a reminder");
        meta["isMeta"] = json!(true);
        let mut side = assistant_text("a subagent");
        side["isSidechain"] = json!(true);
        let lines = [user_text("fix\nit"), meta, side, user_text("<command-name>/x</command-name>"), assistant_text("On it.\n\n- one"), assistant_tool("Bash", json!({ "command": "bun test" }))];
        assert_eq!(seen(CLAUDE, &lines), [(Who::You, "fix\nit".into()), (Who::Agent, "On it.\n\n- one".into()), (Who::Tool, "Bash  bun test".into())]);
    }

    #[test]
    fn a_subagents_own_file_is_marked_as_beside_the_session_on_every_line() {
        let home = FakeHome::new();
        let beside = |mut line: Value| {
            line["isSidechain"] = json!(true);
            line
        };
        let mut meta = user_text("a reminder");
        meta["isMeta"] = json!(true);
        let lines = [user_text("look for it"), meta, assistant_tool("Read", json!({ "file_path": "/a.ts" })), assistant_text("Found it.")].map(beside);
        let path = home.subagent(&home.transcript("/w", "s", &[]), "abc", None, &lines);
        let turns: Vec<_> = read_sub_talk(CLAUDE, &path).into_iter().map(|t| (t.who, t.text)).collect();
        assert_eq!(turns, [(Who::You, "look for it".into()), (Who::Tool, "Read  /a.ts".into()), (Who::Agent, "Found it.".into())]);
        assert_eq!(read_talk(CLAUDE, &path), [], "in a session's file such a line is a subagent's");
    }

    #[test]
    fn codex_and_antigravity() {
        let item = |item: Value| json!({ "type": "event_msg", "payload": { "type": "item_completed", "item": item } });
        let say = |kind: &str, text: &str| item(json!({ "type": kind, "content": [{ "type": "text", "text": text }] }));
        let lines = [say("UserMessage", "go"), item(json!({ "type": "CommandExecution", "command": "ls" })), say("AgentMessage", "a\nb"), json!({ "type": "event_msg", "payload": { "type": "token_count" } })];
        assert_eq!(seen(CODEX, &lines), [(Who::You, "go".into()), (Who::Tool, "Bash  ls".into()), (Who::Agent, "a\nb".into())]);
        let lines = [
            json!({ "type": "USER_INPUT", "content": "<USER_REQUEST>\ngo\n</USER_REQUEST>\nnotes" }),
            json!({ "type": "PLANNER_RESPONSE", "content": "Looking", "tool_calls": [{ "name": "run_command", "args": { "CommandLine": "ls" } }] }),
        ];
        assert_eq!(seen(ANTIGRAVITY, &lines), [(Who::You, "go".into()), (Who::Agent, "Looking".into()), (Who::Tool, "run_command  ls".into())]);
        assert_eq!(seen("grok", &lines), []);
    }

    #[test]
    fn a_very_long_session_shows_its_end() {
        let lines: Vec<Value> = (0..900).map(|i| assistant_text(&format!("part {i}"))).collect();
        let turns = seen(CLAUDE, &lines);
        assert_eq!((turns.len(), turns.last().unwrap().1.as_str()), (400, "part 899"));
    }
}
