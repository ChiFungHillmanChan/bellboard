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
    read_turns(tool, path, false)
}

/// The same for the own file of a subagent.
pub fn read_sub_talk(tool: &str, path: &Path) -> Vec<Turn> {
    read_turns(tool, path, true)
}

fn read_turns(tool: &str, path: &Path, of_sub: bool) -> Vec<Turn> {
    let read: fn(&Value) -> Vec<(Who, String)> = match tool {
        // Every line in the file of a subagent has this mark. In that of a session somebody else said it.
        CLAUDE if of_sub => |entry| claude(entry, told),
        CLAUDE => |entry| if entry["isSidechain"] == true { vec![] } else { claude(entry, typed) },
        CODEX => codex,
        ANTIGRAVITY => antigravity,
        _ => return vec![],
    };
    let mut turns: Vec<Turn> = vec![];
    for entry in last_entries(path, SPAN) {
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

/// Text in angle brackets was put there by Claude Code, not typed.
fn typed(text: &str) -> Vec<&str> {
    if text.trim_start().starts_with('<') { vec![] } else { vec![text] }
}

/// What a subagent was told. A message to one that has a name stands in a wrapper, and several can stand in one
/// text. What is inside was written for the agent, whatever it begins with. The wrapper says who sent it; that
/// is not part of what was said.
fn told(text: &str) -> Vec<&str> {
    let (mut said, mut rest) = (vec![], text);
    while let Some((before, inside, after)) = unwrapped(rest) {
        said.extend(typed(before));
        said.push(inside);
        rest = after;
    }
    said.extend(typed(rest));
    said
}

/// The first wrapper in a text: what stands before it, inside, and after it.
fn unwrapped(text: &str) -> Option<(&str, &str, &str)> {
    let (before, rest) = text.split_once("<teammate-message teammate_id=")?;
    let (whole, after) = rest.split_once("</teammate-message>")?;
    // The tag has a line of its own, and its attributes can hold ">" and quotes.
    let line = whole.lines().next()?;
    let end = if line.ends_with("\">") { line.len() } else { line.find("\">")? + 2 };
    Some((before, &whole[end..], after))
}

/// `said`: what of a text to the agent belongs to the conversation.
fn claude(entry: &Value, said: fn(&str) -> Vec<&str>) -> Vec<(Who, String)> {
    let content = &entry["message"]["content"];
    if entry["isMeta"] == true || entry["isCompactSummary"] == true {
        return vec![];
    }
    let blocks = content.as_array().into_iter().flatten();
    match entry["type"].as_str() {
        Some("user") => content.as_str().into_iter().chain(blocks.filter_map(|b| b["text"].as_str())).flat_map(said).map(|t| (Who::You, t.to_string())).collect(),
        Some("assistant") => blocks
            .filter_map(|b| match b["type"].as_str()? {
                "text" => Some((Who::Agent, b["text"].as_str().unwrap_or("").to_string())),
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
    fn what_an_agent_with_a_name_was_asked_is_shown_without_its_wrapper() {
        let home = FakeHome::new();
        let t = home.transcript("/w", "s", &[]);
        let said = |text: &str| {
            let turns = read_sub_talk(CLAUDE, &home.subagent(&t, "abc", None, &[user_text(text)]));
            assert!(turns.iter().all(|t| t.who == Who::You), "nobody else has said it: {turns:?}");
            turns.into_iter().map(|t| t.text).collect::<Vec<_>>()
        };
        let wrapped = |more: &str, text: &str| format!("<teammate-message teammate_id=\"boss\"{more}>\n{text}\n</teammate-message>");
        assert_eq!(said(&wrapped("", "look for it\n\nin a.ts")), ["look for it\n\nin a.ts"]);
        assert_eq!(said(&wrapped(" color=\"blue\" summary=\"from a -> b\"", "go")), ["go"]);
        assert_eq!(said(&wrapped(" summary=\"a 5\" > 3\" screen\"", "go")), ["go"], "an odd number of quotes");
        assert_eq!(said("<teammate-message teammate_id=\"boss\">go</teammate-message>"), ["go"], "on one line");
        // Several in one text, with words and a reminder around them. What is inside was written for the agent,
        // whatever it begins with.
        let many = ["Two of them:", &wrapped("", "one"), "<system-reminder>\nnot this\n</system-reminder>", &wrapped("", "<b>two</b> & more"), &wrapped("", "three"), "That is all."].join("\n");
        assert_eq!(said(&many), ["Two of them:", "one", "<b>two</b> & more", "three", "That is all."]);
        assert_eq!(said(&format!("{} {}", wrapped("", "one"), wrapped("", "two"))), ["one", "two"]);
        // What only looks like it.
        assert_eq!(said("Take the text out of <teammate-message …> and </teammate-message>."), ["Take the text out of <teammate-message …> and </teammate-message>."]);
        for other in ["<system-reminder>\nnot this\n</system-reminder>", "<teammate-messages>x</teammate-messages>", "<teammate-message teammate_id=\"boss", "<teammate-message teammate_id=\"boss\">\n\n</teammate-message>"] {
            assert_eq!(said(other), [""; 0], "{other}");
        }
        assert_eq!(seen(CLAUDE, &[user_text(&wrapped("", "go"))]), [], "a session is read as before");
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
