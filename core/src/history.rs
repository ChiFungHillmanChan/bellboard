//! Conversations from before, to find one again and go on with it. Only their files are read:
//! the end of each for its name, never the whole of it.

use crate::accounts::{real, Account};
use crate::antigravity;
use crate::codex;
use crate::others::{stamp, Stamp};
use crate::sessions::session_from;
use crate::tools::{ANTIGRAVITY, CLAUDE, CODEX};
use crate::types::{Session, Source};
use crate::transcript::{first_entries, last_entries, one_line, typed};
use serde::Serialize;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};

/// The newest ones. Whoever looks for an older one has a search in the tool itself.
pub const MOST: usize = 300;
const TITLE: usize = 120;

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Past {
    /// "past:", the account and the id.
    pub key: String,
    pub tool: &'static str,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub account: String,
    pub session_id: String,
    pub name: String,
    pub cwd: String,
    /// When something was last written in it.
    pub at: i64,
    #[serde(skip)]
    pub record: PathBuf,
}

impl Past {
    /// The same conversation as a row that is not running.
    pub fn session(&self) -> Session {
        let known = serde_json::json!({ "sessionId": self.session_id, "cwd": self.cwd, "name": self.name });
        Session { tool: self.tool, account: self.account.clone(), key: self.key.clone(), record: Some(self.record.clone()), ..session_from(&known, "", Source::Files) }
    }
}

/// Remembers what it has read for as long as the file stays the same.
#[derive(Default)]
pub struct History {
    known: HashMap<PathBuf, (Stamp, Option<Past>)>,
}

impl History {
    /// Newest first.
    pub fn list(&mut self, accounts: &[Account], antigravity_dir: &Path) -> Vec<Past> {
        let inside = |dirs: Vec<PathBuf>| -> Vec<PathBuf> { dirs.iter().flat_map(|d| fs::read_dir(d).into_iter().flatten().flatten()).map(|e| e.path()).collect() };
        let mut names = HashMap::new();
        let mut files: Vec<(&Account, PathBuf, Stamp)> = vec![];
        // Accounts can share their conversations through a link. Those are listed once.
        let mut roots = HashSet::new();
        // claude-swap gives its accounts the conversations of the usual one. Where it does not, nobody could go on with them
        // here: see `Account::guest`.
        for account in accounts.iter().filter(|a| !a.guest) {
            let root = account.folder.join(if account.tool == CLAUDE { "projects" } else { "sessions" });
            let first = roots.insert(real(&root));
            let paths = match account.tool {
                CLAUDE if first => inside(inside(vec![root])),
                CODEX => {
                    names.extend(codex_names(&account.folder.join("session_index.jsonl")));
                    if first { inside(inside(inside(inside(vec![root])))) } else { continue }
                }
                _ => continue,
            };
            files.extend(paths.into_iter().filter(|path| path.extension().is_some_and(|e| e == "jsonl")).filter_map(|path| stamp(&path).map(|at| (account, path, at))));
        }
        files.sort_by(|a, b| (b.2 .1, &b.1).cmp(&(a.2 .1, &a.1)));

        let mut list = antigravity_past(antigravity_dir);
        let mut looked: HashSet<PathBuf> = HashSet::new();
        for (account, path, at) in files {
            let tool = account.tool;
            if looked.len() >= 4 * MOST || list.len() >= 2 * MOST {
                break;
            }
            let found = match self.known.get(&path).filter(|(before, _)| *before == at) {
                Some((_, past)) => past.clone(),
                None => {
                    let past = if tool == CLAUDE { claude_past(&path, at.1) } else { codex_past(&path, at.1) };
                    self.known.insert(path.clone(), (at, past.clone()));
                    past
                }
            };
            looked.insert(path);
            list.extend(found.map(|mut past| {
                if let Some(name) = names.get(&past.session_id).filter(|_| tool == CODEX) {
                    past.name.clone_from(name);
                }
                if !account.name.is_empty() {
                    past.key = format!("past:{}:{}", account.id(), past.session_id);
                    past.account.clone_from(&account.name);
                }
                past
            }));
        }
        self.known.retain(|path, _| looked.contains(path));
        list.sort_by(|a, b| (b.at, &b.key).cmp(&(a.at, &a.key)));
        list.truncate(MOST);
        list
    }
}

/// The id is given to the tool as a word of its command, and can be a part of a path.
fn past(tool: &'static str, id: &str, name: &str, cwd: &str, at: i64, record: &Path) -> Option<Past> {
    let plain = !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    let name = one_line(name, TITLE);
    (plain && !name.is_empty() && !cwd.is_empty()).then(|| Past { key: format!("past:{tool}:{id}"), tool, account: String::new(), session_id: id.into(), name, cwd: cwd.into(), at, record: record.into() })
}

fn claude_past(path: &Path, at: i64) -> Option<Past> {
    // One pasted picture can fill the end of the file.
    let last = [200_000, 2_000_000].into_iter().map(|span| last_entries(path, span)).find(|list| list.iter().any(is_said))?;
    let said = || last.iter().rev().filter(|e| is_said(e));
    if said().any(|e| e["entrypoint"].as_str().is_some_and(|by| by.starts_with("sdk"))) {
        return None;
    }
    let field = |key: &str| last.iter().rev().find_map(|e| e[key].as_str()).map(str::to_string);
    let first_words = || first_entries(path, 200_000).iter().filter(|e| e["type"] == "user" && e["isMeta"] != true).find_map(|e| typed(&e["message"]["content"]));
    let name = field("customTitle").or_else(|| field("aiTitle")).or_else(first_words)?;
    let cwd = said().find_map(|e| e["cwd"].as_str())?;
    past(CLAUDE, path.file_stem()?.to_str()?, name.trim_start_matches("› "), cwd, at, path)
}

fn is_said(entry: &Value) -> bool {
    matches!(entry["type"].as_str(), Some("user" | "assistant")) && entry["isSidechain"] != true
}

fn codex_past(path: &Path, at: i64) -> Option<Past> {
    let first = first_entries(path, 600_000);
    let meta = first.first().filter(|e| e["type"] == "session_meta").map(|e| &e["payload"])?;
    // Only what a person did in a terminal: not scripts, editors, or parts of another one.
    if meta["source"] != "cli" {
        return None;
    }
    let words = first.iter().flat_map(codex::said_by_user).find(|t| !t.trim().is_empty())?;
    past(CODEX, meta["id"].as_str()?, &words, meta["cwd"].as_str()?, at, path)
}

/// Codex keeps the names it has made in a list. The last one counts.
fn codex_names(index: &Path) -> HashMap<String, String> {
    let lines = fs::File::open(index).map(BufReader::new).into_iter().flat_map(|file| file.lines().map_while(Result::ok));
    let pair = |line: String| {
        let entry: Value = serde_json::from_str(&line).ok()?;
        let name = one_line(entry["thread_name"].as_str()?, TITLE);
        (!name.is_empty()).then(|| Some((entry["id"].as_str()?.to_string(), name)))?
    };
    lines.filter_map(pair).collect()
}

fn antigravity_past(dir: &Path) -> Vec<Past> {
    let mut list: Vec<Past> = vec![];
    for (id, folder, text, at) in antigravity::prompts(dir) {
        let key = format!("past:{ANTIGRAVITY}:{id}");
        match list.iter_mut().find(|p| p.key == key) {
            Some(known) => known.at = known.at.max(at),
            None => list.extend(past(ANTIGRAVITY, &id, &text, &folder, at, Path::new(""))),
        }
    }
    // The other tools need their place on the list, and each record is a look at the disk.
    list.sort_by(|a, b| (b.at, &b.key).cmp(&(a.at, &a.key)));
    list.truncate(MOST);
    list.retain_mut(|p| {
        p.record = antigravity::transcript(dir, &p.session_id);
        p.record.is_file()
    });
    list
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::{assistant_text, user_text, usual, FakeHome};
    use serde_json::json;
    use std::time::{Duration, SystemTime};

    struct Home {
        fake: FakeHome,
        rest: tempfile::TempDir,
        history: History,
    }

    impl Home {
        fn new() -> Self {
            Home { fake: FakeHome::new(), rest: tempfile::tempdir().unwrap(), history: History::default() }
        }
        fn list(&mut self) -> Vec<(String, String, String)> {
            let base = self.rest.path();
            let list = self.history.list(&[Account { folder: self.fake.claude_dir.clone(), ..usual(CLAUDE) }, Account { folder: base.join("codex"), ..usual(CODEX) }, Account { name: "work".into(), folder: base.join("work"), ..usual(CLAUDE) }], &base.join("agy"));
            assert!(list.iter().all(|p| p.record.is_file()));
            list.into_iter().map(|p| (p.key, p.name, p.cwd)).collect()
        }
        fn write(&self, file: &str, lines: &[Value]) -> PathBuf {
            let path = self.rest.path().join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, lines.iter().map(|l| format!("{l}\n")).collect::<String>()).unwrap();
            path
        }
    }

    fn at(mut line: Value, cwd: &str) -> Value {
        (line["cwd"], line["entrypoint"]) = (json!(cwd), json!("cli"));
        line
    }

    fn written(path: &Path, minutes_ago: u64) {
        fs::File::options().append(true).open(path).unwrap().set_modified(SystemTime::now() - Duration::from_secs(60 * minutes_ago)).unwrap();
    }

    fn row(key: &str, name: &str, cwd: &str) -> (String, String, String) {
        (key.into(), name.into(), cwd.into())
    }

    #[test]
    fn one_conversation_can_be_in_two_accounts() {
        let mut home = Home::new();
        let usual = home.fake.transcript("/w", "s-1", &[at(user_text("hi"), "/w")]);
        written(&usual, 5);
        home.write("work/projects/-w/s-1.jsonl", &[at(user_text("hi again"), "/w")]);
        assert_eq!(home.list(), [row("past:claude@work:s-1", "hi again", "/w"), row("past:claude:s-1", "hi", "/w")]);
    }

    #[cfg(unix)]
    #[test]
    fn accounts_that_share_their_conversations_through_a_link() {
        let mut home = Home::new();
        home.fake.transcript("/w", "s-1", &[at(user_text("hi"), "/w")]);
        fs::create_dir(home.rest.path().join("work")).unwrap();
        std::os::unix::fs::symlink(home.fake.claude_dir.join("projects"), home.rest.path().join("work/projects")).unwrap();
        assert_eq!(home.list(), [row("past:claude:s-1", "hi", "/w")]);
    }

    #[test]
    fn claude_conversations_by_their_name() {
        let mut home = Home::new();
        let named = home.fake.transcript("/w/shop", "s-1", &[at(user_text("please fix it"), "/w/shop"), json!({ "type": "ai-title", "aiTitle": "Fix the login", "sessionId": "s-1" }), at(assistant_text("Done."), "/w/shop/web")]);
        let renamed = home.fake.transcript("/w/shop", "s-2", &[json!({ "type": "ai-title", "aiTitle": "A" }), json!({ "type": "custom-title", "customTitle": "My name" }), json!({ "type": "ai-title", "aiTitle": "B" }), at(user_text("x"), "/w/shop")]);
        let nameless = home.fake.transcript("/w/shop", "s-3", &[at(user_text("<command-name>/clear</command-name>"), "/w/shop"), at(user_text("what is\nthis?"), "/w/shop"), at(assistant_text("A shop."), "/w/shop")]);
        for (path, minutes) in [(&named, 1), (&renamed, 2), (&nameless, 3)] {
            written(path, minutes);
        }
        let expected = [row("past:claude:s-1", "Fix the login", "/w/shop/web"), row("past:claude:s-2", "My name", "/w/shop"), row("past:claude:s-3", "what is this?", "/w/shop")];
        assert_eq!(home.list(), expected);
        assert_eq!(home.list(), expected, "the second time from memory");
        fs::write(&named, json!({ "type": "custom-title", "customTitle": "Later" }).to_string() + "\n" + &at(user_text("x"), "/w/shop").to_string()).unwrap();
        assert_eq!(home.list()[0].1, "Later");
        fs::remove_file(&named).unwrap();
        assert_eq!(home.list().len(), 2);
    }

    #[test]
    fn programs_that_use_claude_and_empty_ones_are_left_out() {
        let mut home = Home::new();
        home.fake.transcript("/w", "empty", &[json!({ "type": "ai-title", "aiTitle": "Nothing was said" })]);
        let mut sdk = at(user_text("hi"), "/w");
        sdk["entrypoint"] = json!("sdk-cli");
        home.fake.transcript("/w", "sdk", &[sdk]);
        let main = home.fake.transcript("/w", "real", &[at(user_text("hi"), "/w")]);
        home.fake.subagent(&main, "x", None, &[at(user_text("sub"), "/w")]);
        assert_eq!(home.list(), [row("past:claude:real", "hi", "/w")]);
    }

    #[test]
    fn codex_conversations() {
        let mut home = Home::new();
        let meta = |id: &str, source: Value| json!({ "timestamp": "2026-12-25T10:00:00Z", "type": "session_meta", "payload": { "id": id, "session_id": id, "timestamp": "2026-12-25T10:00:00Z", "cwd": "/w/api", "source": source } });
        let says = |text: &str| json!({ "type": "event_msg", "payload": { "type": "item_completed", "item": { "type": "UserMessage", "content": [{ "text": text }] } } });
        let file = |id: &str| format!("codex/sessions/2026/12/25/rollout-{id}.jsonl");
        written(&home.write(&file("a"), &[meta("a", json!("cli")), says("Add a test"), says("and one more")]), 1);
        written(&home.write(&file("b"), &[meta("b", json!("cli")), says("first words")]), 2);
        home.write(&file("c"), &[meta("c", json!("exec")), says("a script did this")]);
        home.write(&file("d"), &[meta("d", json!({ "subagent": {} })), says("a part of a")]);
        home.write(&file("e"), &[meta("e", json!("cli"))]);
        home.write("codex/session_index.jsonl", &[json!({ "id": "b", "thread_name": "Old name" }), json!({ "id": "b", "thread_name": "New name" })]);
        assert_eq!(home.list(), [row("past:codex:a", "Add a test", "/w/api"), row("past:codex:b", "New name", "/w/api")]);
    }

    #[test]
    fn many_of_one_tool_do_not_hide_the_others() {
        let mut home = Home::new();
        let many = 2 * MOST as i64 + 1;
        let line = |n: i64| json!({ "display": "hello", "timestamp": n, "workspace": "/w", "conversationId": format!("c-{n}") });
        home.write("agy/history.jsonl", &(0..many).map(line).collect::<Vec<_>>());
        for n in 0..many {
            home.write(&format!("agy/brain/c-{n}/.system_generated/logs/transcript.jsonl"), &[]);
        }
        home.fake.transcript("/w", "s-1", &[at(user_text("hi"), "/w")]);
        let list = home.list();
        assert_eq!((list.len(), list[0].0.as_str()), (MOST, "past:claude:s-1"));
        assert_eq!(list[1].0, format!("past:antigravity:c-{}", many - 1), "the newest ones");
    }

    #[test]
    fn antigravity_conversations() {
        let mut home = Home::new();
        let line = |id: Value, text: &str, time: i64| json!({ "display": text, "timestamp": time, "workspace": "/w/site", "conversationId": id });
        home.write("agy/history.jsonl", &[line(json!("c-1"), "/model", 1), line(json!("c-1"), "Make it blue", 2), line(json!("c-1"), "darker", 9), line(json!("gone"), "x", 5), line(json!("../../x"), "y", 6), line(json!(null), "z", 7)]);
        home.write("agy/brain/c-1/.system_generated/logs/transcript.jsonl", &[json!({})]);
        assert_eq!(home.list(), [row("past:antigravity:c-1", "Make it blue", "/w/site")]);
    }
}
