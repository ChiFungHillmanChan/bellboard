//! What a Claude Code session is waiting for, and how full its context is, read from the end
//! of its transcript. A question is written there before it is answered.

use crate::transcript::last_entries;
use crate::types::{Ask, AskKind, Choice, Meter, Question};
use serde_json::Value;
use std::collections::HashSet;
use std::path::Path;

/// Longer than this and it has to be read, and answered, in the terminal.
const MAX_TEXT: usize = 6_000;
/// Their menus differ, or the real request is made by a subagent and is not in this file.
const NOT_HERE: &[&str] = &["Agent", "Task", "Workflow", "ExitPlanMode", "EnterPlanMode"];

#[derive(Clone, Debug, PartialEq)]
pub struct Pending {
    id: String,
    name: String,
    input: Value,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Extras {
    /// Tools that were asked for and have not answered yet, oldest first.
    pub pending: Vec<Pending>,
    pub meter: Option<Meter>,
}

/// The size of the context, for the models whose size is published. `None` shows no percentage.
fn window(model: &str) -> Option<u64> {
    let million = ["claude-fable-5-2", "claude-opus-5-6", "claude-haiku-5-5"];
    million.iter().any(|m| model.starts_with(m)).then_some(1_000_000)
}

pub fn read_extras(path: &Path) -> Extras {
    let mut extras = Extras::default();
    let mut answered: HashSet<String> = HashSet::new();
    let mut in_turn = true;
    for entry in last_entries(path, 600_000).iter().rev().filter(|e| e["isSidechain"] != true) {
        let message = &entry["message"];
        let blocks = || message["content"].as_array().into_iter().flatten();
        match entry["type"].as_str() {
            Some("user") => {
                let results: Vec<String> = blocks().filter_map(|b| b["tool_use_id"].as_str().map(str::to_string)).collect();
                in_turn &= !results.is_empty() || entry["isMeta"] == true;
                answered.extend(results);
            }
            Some("assistant") => {
                for block in blocks().filter(|b| in_turn && b["type"] == "tool_use") {
                    let id = block["id"].as_str().unwrap_or("").to_string();
                    if !answered.contains(&id) {
                        extras.pending.insert(0, Pending { id, name: block["name"].as_str().unwrap_or("").into(), input: block["input"].clone() });
                    }
                }
                let (usage, model) = (&message["usage"], message["model"].as_str().unwrap_or(""));
                if extras.meter.is_none() && usage.is_object() && model != "<synthetic>" {
                    let parts = ["input_tokens", "cache_read_input_tokens", "cache_creation_input_tokens", "output_tokens"];
                    let used = parts.iter().filter_map(|k| usage[*k].as_u64()).sum();
                    extras.meter = Some(Meter { used, window: window(model).filter(|w| *w >= used) });
                }
            }
            _ => {}
        }
        if !in_turn && extras.meter.is_some() {
            break;
        }
    }
    extras
}

/// `waiting_for` is what the status file says. `None` when it is not certain what is asked:
/// then only the terminal can show it.
pub fn ask_from(waiting_for: &str, pending: &[Pending], subagents_running: usize) -> Option<Ask> {
    if waiting_for.starts_with("permission") {
        let ([one], 0) = (pending, subagents_running) else { return None };
        let text = request(&one.name, &one.input);
        if NOT_HERE.contains(&one.name.as_str()) || text.chars().count() > MAX_TEXT {
            return None;
        }
        let shown = shown(&one.name, &one.input).unwrap_or_default();
        let simple = !shown.is_empty();
        return Some(Ask { id: one.id.clone(), kind: AskKind::Permission, tool: one.name.clone(), text, questions: vec![], shown, simple });
    }
    let one = pending.iter().rev().find(|p| p.name == "AskUserQuestion")?;
    let text = |v: &Value, key: &str| v[key].as_str().unwrap_or("").to_string();
    let questions: Vec<Question> = one.input["questions"]
        .as_array()?
        .iter()
        .map(|q| Question {
            text: text(q, "question"),
            multi: q["multiSelect"] == true,
            choices: q["options"].as_array().into_iter().flatten().map(|o| Choice { label: text(o, "label"), description: text(o, "description") }).collect(),
        })
        .collect();
    // One key picks one answer. Several questions, or several answers, need the real menu.
    let simple = matches!(&questions[..], [q] if !q.multi && (1..=9).contains(&q.choices.len()));
    Some(Ask { id: one.id.clone(), kind: AskKind::Question, tool: one.name.clone(), text: String::new(), shown: questions.first()?.text.clone(), questions, simple })
}

fn command<'a>(name: &str, input: &'a Value) -> Option<&'a str> {
    input["command"].as_str().filter(|_| matches!(name, "Bash" | "PowerShell"))
}

/// The whole request. Nobody should have to allow something that was cut short.
fn request(name: &str, input: &Value) -> String {
    let show = |v: &Value| v.as_str().map_or_else(|| v.to_string(), str::to_string);
    let command = command(name, input);
    let fields = input.as_object().into_iter().flatten().filter(|(k, _)| command.is_none() || !matches!(k.as_str(), "command" | "description"));
    let fields = fields.map(|(k, v)| format!("{k}: {}", show(v))).collect::<Vec<_>>().join("\n");
    match command {
        // "Outside the sandbox" and the like change what is being allowed.
        Some(command) if !fields.is_empty() => format!("{command}\n\n{fields}"),
        Some(command) => command.to_string(),
        None => fields,
    }
}

/// What the menu of this tool is known to show. Other tools are answered in the terminal.
fn shown(name: &str, input: &Value) -> Option<String> {
    if let Some(command) = command(name, input) {
        return command.lines().map(str::trim).find(|l| !l.is_empty()).map(str::to_string);
    }
    let path = input["file_path"].as_str().filter(|_| matches!(name, "Edit" | "Write"))?;
    path.rsplit(['/', '\\']).next().map(str::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::{assistant_text, user_text, FakeHome};
    use serde_json::json;

    fn uses(id: &str, name: &str, input: Value) -> Value {
        json!({ "type": "assistant", "message": { "model": "claude-opus-5-6", "content": [{ "type": "tool_use", "id": id, "name": name, "input": input }],
            "usage": { "input_tokens": 10, "cache_read_input_tokens": 200_000, "cache_creation_input_tokens": 990, "output_tokens": 0 } } })
    }
    fn result(id: &str) -> Value {
        json!({ "type": "user", "message": { "content": [{ "type": "tool_result", "tool_use_id": id, "content": "ok" }] } })
    }
    fn extras(lines: &[Value]) -> Extras {
        let home = FakeHome::new();
        read_extras(&home.transcript("/w/shop", "s-1", lines))
    }
    fn colours(multi: bool) -> Value {
        json!({ "question": "Which colour?", "multiSelect": multi, "options": [{ "label": "Red", "description": "warm" }, { "label": "Blue", "description": "cold" }] })
    }

    #[test]
    fn a_question_with_its_choices() {
        let seen = extras(&[user_text("go"), uses("t1", "Bash", json!({ "command": "ls" })), result("t1"), uses("t2", "AskUserQuestion", json!({ "questions": [colours(false)] }))]);
        assert_eq!(seen.meter, Some(Meter { used: 201_000, window: Some(1_000_000) }));
        let ask = ask_from("input needed", &seen.pending, 0).unwrap();
        assert_eq!((ask.id.as_str(), ask.kind, ask.simple), ("t2", AskKind::Question, true));
        assert_eq!((ask.questions[0].text.as_str(), ask.questions[0].choices[1].label.as_str()), ("Which colour?", "Blue"));

        for hard in [json!([colours(true)]), json!([colours(false), colours(false)])] {
            let seen = extras(&[uses("t2", "AskUserQuestion", json!({ "questions": hard }))]);
            assert!(!ask_from("input needed", &seen.pending, 0).unwrap().simple);
        }
    }

    #[test]
    fn a_permission_only_when_it_is_certain_which() {
        let rm = json!({ "command": "rm -rf dist\n# and a second line", "description": "Clean" });
        let one = extras(&[user_text("go"), uses("t1", "Bash", rm.clone())]).pending;
        let ask = ask_from("permission prompt", &one, 0).unwrap();
        assert_eq!((ask.kind, ask.text.as_str()), (AskKind::Permission, "rm -rf dist\n# and a second line"));
        assert_eq!(ask_from("permission prompt", &one, 1), None, "it can be a subagent that asks");
        let two = extras(&[uses("t1", "Bash", rm.clone()), uses("t2", "Bash", rm)]).pending;
        assert_eq!((two.len(), ask_from("permission prompt", &two, 0)), (2, None));
        for (name, input) in [("ExitPlanMode", json!({ "plan": "x" })), ("Agent", json!({})), ("Bash", json!({ "command": "x".repeat(7_000) }))] {
            assert_eq!(ask_from("permission prompt", &extras(&[uses("t1", name, input)]).pending, 0), None, "{name}");
        }
        let edit = extras(&[uses("t1", "Edit", json!({ "file_path": "/w/a.ts", "new_string": "b" }))]).pending;
        let ask = ask_from("permission prompt", &edit, 0).unwrap();
        assert_eq!((ask.text.as_str(), ask.shown.as_str(), ask.simple), ("file_path: /w/a.ts\nnew_string: b", "a.ts", true));
        let open = json!({ "command": "\n npm test", "description": "Test", "dangerouslyDisableSandbox": true });
        let ask = ask_from("permission prompt", &extras(&[uses("t1", "Bash", open)]).pending, 0).unwrap();
        assert_eq!((ask.text.as_str(), ask.shown.as_str()), ("\n npm test\n\ndangerouslyDisableSandbox: true", "npm test"));
        let ask = ask_from("permission prompt", &extras(&[uses("t1", "mcp__mail__send", json!({ "to": "me" }))]).pending, 0).unwrap();
        assert_eq!((ask.text.as_str(), ask.simple), ("to: me", false), "it is shown, but its menu is not known");
    }

    #[test]
    fn nothing_pending_after_an_answer_or_in_an_earlier_turn() {
        let ask = uses("t1", "AskUserQuestion", json!({ "questions": [colours(false)] }));
        assert_eq!(extras(&[ask.clone(), result("t1")]).pending, []);
        assert_eq!(extras(&[ask, user_text("never mind"), assistant_text("ok")]).pending, []);
        assert_eq!(read_extras(Path::new("/nope")), Extras::default());
    }
}
