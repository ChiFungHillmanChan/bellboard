//! What the app did by itself, for the user to read later: one short entry for each time, in one small JSON file.

use crate::file;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::io;
use std::path::PathBuf;

/// How many are kept.
pub const MOST: usize = 200;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// An agent was started.
    Started,
    /// It waits in line to be started.
    Queued,
    /// It should have been started, and the computer was asleep, or what it needs did not answer in time.
    Missed,
    /// It should have been started, and was not.
    Skipped,
    /// The first message of a new agent could not be sent.
    Unsent,
    /// An agent that the app had started has ended before anybody looked at it.
    Ended,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Activity {
    /// Milliseconds since 1970.
    pub at: i64,
    pub kind: Kind,
    /// What the board calls the agent. Empty when it has no name yet.
    pub name: String,
    /// The id of its tool.
    pub tool: String,
    pub folder: String,
    /// The name of the account that it was started with, or was to start with: empty for the usual one. Nothing when the
    /// entry does not know that, as one of an older version. Which one its folder has now says nothing about it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<String>,
    /// A code. The page has the sentence for it, in the user's language.
    pub why: String,
}

pub struct Activities {
    file: PathBuf,
    /// The newest first, also in the file.
    list: Vec<Activity>,
    /// What the file has is in `list`. Until then it is not written, as that would take away what is in it.
    known: bool,
}

impl Activities {
    /// A missing or damaged file is an empty list, and stays as it is until something is added. An entry that this
    /// version cannot read is left out by itself.
    pub fn open(file: PathBuf) -> Self {
        let mut all = Activities { file, list: vec![], known: false };
        all.read();
        all
    }

    /// Puts what is in the file behind what is known already. A file that is there and cannot be read now is tried
    /// again when something is added.
    fn read(&mut self) {
        let Ok(bytes) = file::read(&self.file) else { return };
        let saved: Vec<Value> = serde_json::from_slice(&bytes).unwrap_or_default();
        self.list.extend(saved.into_iter().filter_map(|entry| serde_json::from_value(entry).ok()));
        self.list.truncate(MOST);
        self.known = true;
    }

    /// Goes on without the file when that cannot be read or written: the user still sees the entry until the app ends.
    pub fn add(&mut self, a: Activity) {
        if !self.known {
            self.read();
        }
        self.list.insert(0, a);
        self.list.truncate(MOST);
        if self.known {
            let _ = self.save();
        }
    }

    pub fn list(&self) -> Vec<Activity> {
        self.list.clone()
    }

    fn save(&self) -> io::Result<()> {
        file::write(&self.file, &serde_json::to_vec(&self.list)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::fs;

    fn entry(at: i64) -> Activity {
        Activity { at, kind: Kind::Unsent, name: format!("stand-in {at}"), tool: "codex".into(), folder: "/w/shop".into(), account: None, why: "notIdle".into() }
    }

    fn times(kept: &Activities) -> Vec<i64> {
        kept.list().iter().map(|a| a.at).collect()
    }

    #[test]
    fn the_newest_is_first_and_the_oldest_makes_room() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("activity.json");
        let mut kept = Activities::open(path.clone());
        assert_eq!(kept.list(), []);
        for at in 1..=MOST as i64 {
            kept.add(entry(at));
        }
        assert_eq!(times(&kept), (1..=200).rev().collect::<Vec<_>>());
        kept.add(entry(201));
        assert_eq!(times(&kept), (2..=201).rev().collect::<Vec<_>>());
        assert_eq!(times(&Activities::open(path)), times(&kept), "in the file too");
    }

    #[test]
    fn it_is_there_again_after_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("deep/er/activity.json");
        let first = Activity { name: "修好 <b>登入</b> \"頁\"".into(), folder: "C:\\w\\shop".into(), ..entry(5) };
        let last = Activity { kind: Kind::Ended, why: "not signed in\n\ttry again".into(), ..entry(7) };
        let mut kept = Activities::open(path.clone());
        kept.add(first.clone());
        kept.add(last.clone());
        assert_eq!(Activities::open(path.clone()).list(), [last, first]);
        let written: Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
        assert_eq!(written[1], json!({ "at": 5, "kind": "unsent", "name": "修好 <b>登入</b> \"頁\"", "tool": "codex", "folder": "C:\\w\\shop", "why": "notIdle" }));
    }

    #[test]
    fn a_damaged_file_stays_as_it_is_until_there_is_something_to_write() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("activity.json");
        for damaged in ["{half", "", "{\"at\":1}", "null"] {
            fs::write(&path, damaged).unwrap();
            let mut kept = Activities::open(path.clone());
            assert_eq!(kept.list(), [], "{damaged:?}");
            assert_eq!(fs::read_to_string(&path).unwrap(), damaged, "looking changes nothing");
            kept.add(entry(1));
            assert_eq!(Activities::open(path.clone()).list(), [entry(1)], "{damaged:?}");
        }
    }

    /// As a newer version writes it, or one entry that is damaged by itself.
    #[test]
    fn an_entry_that_nobody_can_read_does_not_take_the_others_with_it() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("activity.json");
        let (mut later, mut more) = (json!(entry(3)), json!(entry(2)));
        later["kind"] = json!("later");
        more["more"] = json!(true);
        fs::write(&path, json!([later, more, 7, entry(1)]).to_string()).unwrap();
        assert_eq!(Activities::open(path).list(), [entry(2), entry(1)]);
    }

    /// Which account an agent had cannot be said later: the rules and the choice can be others by then.
    #[test]
    fn an_entry_says_its_account_only_when_it_knows_it() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("activity.json");
        let old = json!({ "at": 1, "kind": "started", "name": "", "tool": "claude", "folder": "/w", "why": "queue" });
        let with = |account: Value| {
            let mut entry = old.clone();
            entry["account"] = account;
            entry
        };
        let said = [with(json!("work")), with(json!("")), old.clone()];
        fs::write(&path, json!(said).to_string()).unwrap();
        let mut kept = Activities::open(path.clone());
        assert_eq!(json!(kept.list()), json!(said), "the usual one has no name, and 0.3 has written none at all");
        kept.add(entry(9));
        let written: Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
        assert_eq!(written.as_array().unwrap()[1..], said);
    }

    /// Another program can hold it for a moment, and what is in it must not be lost for that.
    #[cfg(unix)]
    #[test]
    fn a_file_that_cannot_be_read_now_is_not_an_empty_one() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("activity.json");
        let mut before = Activities::open(path.clone());
        (1..=3).for_each(|at| before.add(entry(at)));
        let written = fs::read_to_string(&path).unwrap();
        let readable = |yes: bool| fs::set_permissions(&path, fs::Permissions::from_mode(if yes { 0o600 } else { 0 })).unwrap();

        readable(false);
        let mut kept = Activities::open(path.clone());
        kept.add(entry(4));
        assert_eq!(times(&kept), [4], "the user sees what is known");
        readable(true);
        assert_eq!(fs::read_to_string(&path).unwrap(), written, "nothing is written over what nobody could read");
        kept.add(entry(5));
        assert_eq!(times(&kept), [5, 4, 3, 2, 1]);
        assert_eq!(times(&Activities::open(path)), [5, 4, 3, 2, 1], "in the file too");
    }

    #[test]
    fn it_goes_on_when_the_file_cannot_be_written() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("in the way"), "").unwrap();
        let mut kept = Activities::open(dir.path().join("in the way/activity.json"));
        kept.add(entry(1));
        assert_eq!(kept.list(), [entry(1)]);
    }
}
