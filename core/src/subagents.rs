//! The subagents of one session: `<transcript without .jsonl>/subagents/agent-<id>.jsonl` with
//! an `agent-<id>.meta.json` beside each, and the same again in `subagents/workflows/<run>/`.
//! A session can have hundreds, so the ones that are over are only looked at now and then.

use crate::others::{stamp, Stamp};
use crate::sessions::text;
use crate::transcript::read_tail;
use crate::types::{Doing, Subagent, SubagentState};
use serde_json::Value;
use std::cmp::Reverse;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// Not marked finished, but nothing written for this long: "quiet".
pub const QUIET_MS: i64 = 600_000;
/// A quiet one is left alone once its last write is this old.
const SETTLED_MS: i64 = 60_000;
pub const SHOW_MAX: usize = 20;
/// How often the ones that are over are checked for having been given more work.
const SLOW_CHECK_MS: i64 = 10_000;

#[derive(Debug, Default, PartialEq)]
pub struct SubagentList {
    pub items: Vec<Subagent>,
    pub total: usize,
    pub running: usize,
}

pub(crate) fn to_ms(t: SystemTime) -> i64 {
    t.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

fn modified(path: &Path) -> Option<SystemTime> {
    fs::metadata(path).ok()?.modified().ok()
}

fn folder_of(transcript: &Path) -> PathBuf {
    transcript.with_extension("").join("subagents")
}

/// The conversation of one subagent, where `list` found it. `id`: as `list` gives it, so that of a workflow has
/// its run and a slash before it. It comes from the page and becomes part of a path, so each must be a plain name.
pub fn record_of(transcript: &Path, id: &str) -> Option<PathBuf> {
    let plain = |name: &str| (1..=128).contains(&name.len()) && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    let root = folder_of(transcript);
    let (dir, id) = match id.split_once('/') {
        Some((run, id)) if plain(run) => (root.join("workflows").join(run), id),
        Some(_) => return None,
        None => (root, id),
    };
    plain(id).then(|| dir.join(format!("agent-{id}.jsonl"))).filter(|path| path.is_file())
}

struct Entry {
    log: PathBuf,
    log_stamp: Option<Stamp>,
    meta_stamp: Option<Stamp>,
    finished: bool,
    ended: bool,
    kind: String,
    description: String,
    model: String,
    doing: Option<Doing>,
}

#[derive(Default)]
pub struct SubagentFolder {
    /// Every folder that can hold subagents, with its modified time when it was last listed.
    folders: Vec<(PathBuf, Option<SystemTime>)>,
    slow_checked: i64,
    entries: HashMap<String, Entry>,
    /// Files opened so far, for the tests that guard the once-a-second cost.
    pub reads: usize,
}

impl SubagentFolder {
    pub fn list(&mut self, transcript: &Path, now: i64) -> SubagentList {
        let root = folder_of(transcript);
        if !root.is_dir() {
            self.folders.clear();
            self.entries.clear();
            return SubagentList::default();
        }
        let slow_check = (now - self.slow_checked).abs() >= SLOW_CHECK_MS;
        if slow_check {
            self.slow_checked = now;
        }
        if slow_check || self.folders.iter().any(|(dir, at)| modified(dir) != *at) {
            self.find_all(&root);
        }

        let mut all: Vec<Subagent> = vec![];
        for (id, entry) in &mut self.entries {
            if slow_check || !entry.is_over(now) {
                self.reads += entry.update();
            }
            let state = entry.state(now);
            all.push(Subagent {
                id: id.clone(),
                kind: entry.kind.clone(),
                description: entry.description.clone(),
                model: entry.model.clone(),
                state,
                last_at: entry.last_at(),
                doing: entry.doing.clone().filter(|_| state == SubagentState::Running),
                record: None,
            });
        }
        // Running ones keep a fixed order, or they would swap places as they take turns to write.
        all.sort_by_cached_key(|s| {
            let newest = (s.state != SubagentState::Running).then_some(Reverse(s.last_at));
            (s.state, newest, s.id.clone())
        });
        let running = all.iter().filter(|s| s.state == SubagentState::Running).count();
        let total = all.len();
        all.truncate(SHOW_MAX);
        SubagentList { items: all, total, running }
    }

    fn find_all(&mut self, root: &Path) {
        let mut found: HashMap<String, PathBuf> = HashMap::new();
        self.folders.clear();
        self.find_in(root, "", &mut found);
        let workflows = root.join("workflows");
        self.folders.push((workflows.clone(), modified(&workflows)));
        for run in fs::read_dir(&workflows).into_iter().flatten().flatten() {
            if let (Some(name), true) = (run.file_name().to_str(), run.path().is_dir()) {
                self.find_in(&run.path(), &format!("{name}/"), &mut found);
            }
        }
        self.entries.retain(|id, entry| found.get(id) == Some(&entry.log));
        for (id, log) in found {
            self.entries.entry(id).or_insert_with(|| Entry::new(log));
        }
    }

    fn find_in(&mut self, dir: &Path, prefix: &str, found: &mut HashMap<String, PathBuf>) {
        // The time is taken first, so a file added while listing is caught on the next refresh.
        self.folders.push((dir.to_path_buf(), modified(dir)));
        for file in fs::read_dir(dir).into_iter().flatten().flatten() {
            let name = file.file_name();
            if let Some(id) = name.to_str().and_then(|n| n.strip_prefix("agent-")?.strip_suffix(".jsonl")) {
                found.insert(format!("{prefix}{id}"), file.path());
            }
        }
    }
}

impl Entry {
    fn new(log: PathBuf) -> Self {
        let none = String::new;
        Entry { log, log_stamp: None, meta_stamp: None, finished: false, ended: false, kind: none(), description: none(), model: none(), doing: None }
    }

    fn last_at(&self) -> Option<i64> {
        self.log_stamp.map(|(_, at)| at)
    }

    fn state(&self, now: i64) -> SubagentState {
        match self.last_at() {
            _ if self.finished => SubagentState::Finished,
            // Agent teams and workflow agents are never marked finished; their last word tells.
            Some(at) if !self.ended && now - at <= QUIET_MS => SubagentState::Running,
            _ => SubagentState::Quiet,
        }
    }

    fn is_over(&self, now: i64) -> bool {
        let settled = self.last_at().is_some_and(|at| now - at > SETTLED_MS);
        self.finished || (settled && self.state(now) == SubagentState::Quiet)
    }

    /// Re-reads whichever of the two files changed. Returns how many it opened.
    fn update(&mut self) -> usize {
        let mut reads = 0;
        let meta_path = self.log.with_extension("meta.json");
        let meta_stamp = stamp(&meta_path);
        if meta_stamp.is_some() && meta_stamp != self.meta_stamp {
            reads += 1;
            // A file caught half-written keeps the old stamp, so it is read again next time.
            if let Some(meta) = fs::read(&meta_path).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()) {
                self.meta_stamp = meta_stamp;
                self.finished = meta["finished"] == true;
                self.kind = text(&meta, "agentType");
                self.description = text(&meta, "description");
                self.model = text(&meta, "model");
            }
        }
        let log_stamp = stamp(&self.log);
        if log_stamp != self.log_stamp {
            self.log_stamp = log_stamp;
            if let (false, Some((size, _))) = (self.finished, log_stamp) {
                reads += 1;
                if let Some(tail) = read_tail(&self.log, size) {
                    self.ended = tail.ended;
                    self.doing = tail.doing.or(self.doing.take());
                }
            }
        }
        reads
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::{assistant_text, assistant_tool, FakeHome};
    use serde_json::json;

    fn now() -> i64 {
        to_ms(SystemTime::now())
    }
    fn setup() -> (FakeHome, PathBuf, SubagentFolder) {
        let home = FakeHome::new();
        let transcript = home.transcript("/Users/me/shop", "s-1", &[assistant_text("hi")]);
        (home, transcript, SubagentFolder::default())
    }
    fn x() -> [Value; 1] {
        [assistant_text("x")]
    }

    #[test]
    fn no_folder_is_empty() {
        let (_home, t, mut folder) = setup();
        assert_eq!(folder.list(&t, now()), SubagentList::default());
    }

    #[test]
    fn a_finished_subagent() {
        let (home, t, mut folder) = setup();
        let meta = json!({ "agentType": "general-purpose", "description": "Builder check", "model": "sonnet", "finished": true });
        home.subagent(&t, "a1", Some(meta), &x());
        let s = &folder.list(&t, now()).items[0];
        assert_eq!((s.id.as_str(), s.kind.as_str(), s.description.as_str(), s.model.as_str()), ("a1", "general-purpose", "Builder check", "sonnet"));
        assert_eq!((s.state, &s.doing), (SubagentState::Finished, &None));
    }

    #[test]
    fn unfinished_and_recent_is_running_with_what_it_is_doing() {
        let (home, t, mut folder) = setup();
        home.subagent(&t, "a2", Some(json!({ "finished": false })), &[assistant_tool("Read", json!({ "file_path": "/a.ts" }))]);
        let list = folder.list(&t, now());
        assert_eq!((list.items[0].state, list.running), (SubagentState::Running, 1));
        assert_eq!(list.items[0].doing.as_ref().unwrap().text, "Read  /a.ts");
    }

    #[test]
    fn unfinished_and_silent_is_quiet() {
        let (home, t, mut folder) = setup();
        home.subagent(&t, "a3", Some(json!({})), &x());
        assert_eq!(folder.list(&t, now() + QUIET_MS + 5_000).items[0].state, SubagentState::Quiet);
    }

    #[test]
    fn a_missing_meta_file_is_still_listed() {
        let (home, t, mut folder) = setup();
        home.subagent(&t, "a4", None, &x());
        let s = &folder.list(&t, now()).items[0];
        assert_eq!((s.id.as_str(), s.kind.as_str(), s.description.as_str()), ("a4", "", ""));
    }

    #[test]
    fn running_first_capped_with_the_real_totals() {
        let (home, t, mut folder) = setup();
        for i in 0..25 {
            home.subagent(&t, &format!("f{i}"), Some(json!({ "finished": true })), &x());
        }
        home.subagent(&t, "r1", Some(json!({})), &x());
        home.subagent(&t, "r2", Some(json!({})), &x());
        let list = folder.list(&t, now());
        assert_eq!((list.items.len(), list.total, list.running), (SHOW_MAX, 27, 2));
        assert!(list.items[..2].iter().all(|s| s.state == SubagentState::Running));
    }

    #[test]
    fn finished_subagents_are_not_read_again() {
        let (home, t, mut folder) = setup();
        for i in 0..50 {
            home.subagent(&t, &format!("f{i}"), Some(json!({ "finished": true })), &x());
        }
        let now = now();
        folder.list(&t, now);
        let before = folder.reads;
        folder.list(&t, now + 1_000);
        folder.list(&t, now + 60_000);
        assert_eq!((before, folder.reads), (50, 50));
    }

    #[test]
    fn finishing_resuming_and_new_subagents_are_picked_up() {
        let (home, t, mut folder) = setup();
        let now = now();
        let write = |finished: bool| home.subagent(&t, "a5", Some(json!({ "finished": finished })), &x());
        write(false);
        assert_eq!(folder.list(&t, now).items[0].state, SubagentState::Running);
        write(true);
        assert_eq!(folder.list(&t, now + 1_000).items[0].state, SubagentState::Finished);
        write(false);
        assert_eq!(folder.list(&t, now + 12_000).items[0].state, SubagentState::Running);
        home.subagent(&t, "a6", Some(json!({})), &x());
        assert_eq!(folder.list(&t, now + 13_000).total, 2);
    }

    #[test]
    fn one_that_said_its_last_word_is_not_running() {
        // Agent teams and workflow agents never get a "finished" mark.
        let (home, t, mut folder) = setup();
        let now = now();
        let mut last = assistant_text("All done.");
        last["message"]["stop_reason"] = json!("end_turn");
        let path = home.subagent(&t, "team", Some(json!({})), &[last]);
        assert_eq!(folder.list(&t, now).items[0].state, SubagentState::Quiet);
        crate::testkit::append(&path, &format!("{}\n", crate::testkit::user_text("<teammate-message>one more thing</teammate-message>")));
        assert_eq!(folder.list(&t, now + 1_000).items[0].state, SubagentState::Running, "it was given more work");
    }

    #[test]
    fn workflow_agents_are_listed_too() {
        let (home, t, mut folder) = setup();
        let now = now();
        home.subagent(&t, "a1", Some(json!({})), &x());
        folder.list(&t, now);
        let made = home.subagent(&t, "w1", Some(json!({ "description": "Verify" })), &x());
        let run = made.parent().unwrap().join("workflows/wf_1");
        fs::create_dir_all(&run).unwrap();
        for file in ["agent-w1.jsonl", "agent-w1.meta.json"] {
            fs::rename(made.with_file_name(file), run.join(file)).unwrap();
        }
        fs::write(run.join("journal.jsonl"), "{}").unwrap();
        let list = folder.list(&t, now + 1_000);
        assert_eq!(list.items.iter().map(|s| (s.id.as_str(), s.description.as_str())).collect::<Vec<_>>(), [("a1", ""), ("wf_1/w1", "Verify")]);
    }

    #[test]
    fn the_record_of_a_subagent_is_found_where_the_list_looks() {
        let (home, t, mut folder) = setup();
        let named = format!("a{}-0123456789abcdef", "n".repeat(64));
        let longest = "x".repeat(128);
        for id in ["abc", &named, &longest] {
            let made = home.subagent(&t, id, None, &x());
            assert_eq!(record_of(&t, id), Some(made), "{} characters", id.len());
        }
        // The same id in two runs, and beside them.
        let root = t.with_extension("").join("subagents");
        let mut same = vec![("w1".to_string(), home.subagent(&t, "w1", None, &x()))];
        for run in ["run1", "wf_2-b"] {
            let dir = root.join("workflows").join(run);
            fs::create_dir_all(&dir).unwrap();
            fs::write(dir.join("agent-w1.jsonl"), "{}\n").unwrap();
            same.push((format!("{run}/w1"), dir.join("agent-w1.jsonl")));
        }
        for (id, path) in same {
            assert_eq!(record_of(&t, &id), Some(path), "{id}");
        }

        let listed = folder.list(&t, now()).items;
        assert_eq!(listed.len(), 6);
        assert!(listed.iter().all(|s| record_of(&t, &s.id).is_some()), "each one that is on the list");
    }

    #[test]
    fn no_other_file_is_the_record_of_a_subagent() {
        let (home, t, _) = setup();
        let made = home.subagent(&t, "abc", Some(json!({})), &x());
        let root = made.parent().unwrap();
        // Each of these is there, so only the look at the id keeps it from being read.
        for file in ["agent-/x.jsonl", "agent-a/b.jsonl", "agent-a b.jsonl", "agent-é.jsonl", "agent-.jsonl", &format!("agent-{}.jsonl", "x".repeat(129))] {
            fs::create_dir_all(root.join(file).parent().unwrap()).unwrap();
            fs::write(root.join(file), "{}\n").unwrap();
        }
        for id in ["", "/x", "a/b", "a b", "é", &"x".repeat(129), "../x", "a/../agent-abc", "..\\x", "abc.jsonl", "abc\0"] {
            assert_eq!(record_of(&t, id), None, "{id:?}");
        }
        // And these are where the list does not look, or in another run than the one that was asked for.
        let long = "r".repeat(129);
        for file in ["workflows/agent-q.jsonl", "workflows/run1/agent-q.jsonl", "workflows/run1/more/agent-q.jsonl", "workflows/run 1/agent-q.jsonl", &format!("workflows/{long}/agent-q.jsonl"), "more/agent-q.jsonl", "../agent-q.jsonl", "agent-run1/q.jsonl"] {
            fs::create_dir_all(root.join(file).parent().unwrap()).unwrap();
            fs::write(root.join(file), "{}\n").unwrap();
        }
        let other = home.transcript("/Users/me/shop", "s-2", &x());
        home.subagent(&other, "q", None, &x());
        for id in ["q", "none", "/q", "./q", "../q", "../more/q", "../../q", "run2/q", "run1/more/q", "run1//q", "run1/./q", "run1/", "run1/../run1/q", "run 1/q", &format!("{long}/q"), "run1\\q", "run1/q.jsonl"] {
            assert_eq!(record_of(&t, id), None, "{id:?}");
        }
        assert!(record_of(&t, "run1/q").is_some() && record_of(&other, "q").is_some());
    }

    #[test]
    fn running_ones_do_not_swap_places_as_they_take_turns() {
        let (home, t, mut folder) = setup();
        let now = now();
        for (id, ago) in [("a", 9), ("b", 1), ("c", 5)] {
            let path = home.subagent(&t, id, Some(json!({})), &x());
            let at = SystemTime::now() - std::time::Duration::from_secs(ago);
            fs::File::options().append(true).open(path).unwrap().set_modified(at).unwrap();
        }
        assert_eq!(folder.list(&t, now).items.iter().map(|s| s.id.as_str()).collect::<String>(), "abc");
    }
}
