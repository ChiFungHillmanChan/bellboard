//! The agents that the user has added: a name and the command that they type for it. That is enough for this app to find,
//! open and end one, as with every tool that it knows but does not read. What such an agent does is known only when it
//! says so itself in a terminal of this app (see `signals`).

use crate::file;
use crate::procs::is_shell_name;
use crate::tools::{self, is_runtime, stem, Programs, Tool, SHELL, TOOLS};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::PathBuf;

/// So many can be added. Nobody has more, and each is looked for in every process.
const MOST: usize = 24;
const LONGEST_NAME: usize = 40;
const LONGEST_WORD: usize = 40;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Own {
    pub name: String,
    /// The command alone, without a folder and without anything after it. It is also what this app calls the tool.
    pub program: String,
    /// What follows it to sign in, such as `login`. Empty: the program asks by itself.
    #[serde(default)]
    pub login: String,
}

impl Own {
    fn tidy(&self) -> Own {
        let words: Vec<&str> = self.login.split_whitespace().collect();
        Own { name: self.name.trim().into(), program: stem(self.program.trim()).into(), login: words.join(" ") }
    }

    /// Why it cannot be added like this, for the page to say beside the field.
    fn check(&self) -> Result<(), &'static str> {
        // Only what no shell and no `cmd.exe` could take for something else.
        let word = |text: &str| (1..=LONGEST_WORD).contains(&text.len()) && text.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
        let program = self.program.len() <= LONGEST_WORD && self.program.split('.').all(word) && !self.program.starts_with('-');
        // Every program that is started with one of these would be an agent then, and none of them is.
        let runs_others = is_runtime(&self.program) || is_shell_name(&self.program);
        [
            (!(1..=LONGEST_NAME).contains(&self.name.chars().count()) || self.name.chars().any(char::is_control), "badName"),
            (!program, "badCommand"),
            (runs_others, "runsOthers"),
            (self.program == SHELL || TOOLS.iter().any(|t| t.id == self.program || t.program == self.program), "isKnown"),
            (!self.login.split_whitespace().all(word), "badLogin"),
        ]
        .into_iter()
        .find_map(|(bad, code)| bad.then_some(code))
        .map_or(Ok(()), Err)
    }

    /// See `tools::OWN` for why it is never given back.
    fn tool(&self) -> &'static Tool {
        let keep = |text: &str| -> &'static str { Box::leak(text.to_string().into_boxed_str()) };
        let program = keep(&self.program);
        let login: Vec<&'static str> = self.login.split_whitespace().map(keep).collect();
        Box::leak(Box::new(Tool { id: program, name: keep(&self.name), program, own: Some(Vec::leak(login)) }))
    }
}

/// The list, in one small JSON file. Whoever has it is the only one that changes what `tools::all` says.
pub struct Owns {
    file: PathBuf,
    list: Vec<(Own, &'static Tool)>,
    /// What the file has is in `list`. Until then it is not written, as that would take away what is in it.
    known: bool,
}

impl Owns {
    /// A missing or damaged file is an empty list. One that this version cannot take is left out by itself: this app may
    /// know that tool by now.
    pub fn open(file: PathBuf) -> Self {
        let mut all = Owns { file, list: vec![], known: false };
        all.look_again();
        all
    }

    /// Reads the file when it could not be read before. Does nothing when what is in it is known.
    pub fn look_again(&mut self) {
        if self.known {
            return;
        }
        let Ok(bytes) = file::read(&self.file) else { return };
        let saved: Vec<Value> = serde_json::from_slice(&bytes).unwrap_or_default();
        for own in saved.into_iter().filter_map(|one| serde_json::from_value::<Own>(one).ok()).map(|own| own.tidy()) {
            if own.check().is_ok() && self.at(&own.program).is_none() && self.list.len() < MOST {
                let tool = own.tool();
                self.list.push((own, tool));
            }
        }
        self.known = true;
        self.tell();
    }

    fn at(&self, program: &str) -> Option<usize> {
        self.list.iter().position(|(own, _)| own.program == program)
    }

    fn tell(&self) {
        tools::set_own(self.list.iter().map(|(_, tool)| *tool).collect());
    }

    /// The new list, or the old one when it cannot be written: what comes back with the next start of the app must not
    /// be something else than the user has seen.
    fn keep(&mut self, list: Vec<(Own, &'static Tool)>) -> Result<(), &'static str> {
        let saved: Vec<&Own> = list.iter().map(|(own, _)| own).collect();
        let bytes = serde_json::to_vec(&saved).map_err(|_| "failed")?;
        file::write(&self.file, &bytes).map_err(|_| "failed")?;
        self.list = list;
        self.tell();
        Ok(())
    }

    /// Adds one whose program is on this computer: a command that is not there is most likely a slip.
    pub fn add(&mut self, own: &Own, programs: &Programs) -> Result<(), &'static str> {
        let own = own.tidy();
        own.check()?;
        self.look_again();
        if !self.known {
            return Err("failed");
        }
        if self.at(&own.program).is_some() {
            return Err("isKnown");
        }
        if self.list.len() >= MOST {
            return Err("tooMany");
        }
        programs.find(&own.program).ok_or("notInstalled")?;
        let mut list = self.list.clone();
        let tool = own.tool();
        list.push((own, tool));
        self.keep(list)
    }

    /// Takes it off the list. The program itself, and what it has on the computer, stay as they are.
    pub fn remove(&mut self, program: &str) -> Result<(), &'static str> {
        self.look_again();
        let Some(at) = self.at(program) else { return if self.known { Ok(()) } else { Err("failed") } };
        let mut list = self.list.clone();
        list.remove(at);
        self.keep(list)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::{all, by_id, which_tool};
    use std::fs;

    fn own(name: &str, program: &str, login: &str) -> Own {
        Own { name: name.into(), program: program.into(), login: login.into() }
    }

    #[test]
    fn what_can_be_added() {
        let check = |name: &str, program: &str, login: &str| own(name, program, login).tidy().check();
        for (name, program, login) in [("My Agent", "my-agent", ""), ("  寫作 ", " writer_2.1 ", "auth  login"), ("Windows", "writer.exe", "login")] {
            assert_eq!(check(name, program, login), Ok(()), "{program}");
        }
        assert_eq!(own(" a ", "b.exe", " auth  login ").tidy(), own("a", "b", "auth login"));
        for name in ["", "  ", "a\nb", &"n".repeat(41)] {
            assert_eq!(check(name, "my-agent", ""), Err("badName"), "{name:?}");
        }
        for program in ["", "my agent", "my-agent --yes", "a;b", "$HOME", "a&b", "-a", "..", "a..b", ".a", "é", &"p".repeat(41)] {
            assert_eq!(check("A", program, ""), Err("badCommand"), "{program:?}");
        }
        for program in ["node", "python3", "python3.13", "zsh", "pwsh", "cmd.exe"] {
            assert_eq!(check("A", program, ""), Err("runsOthers"), "{program:?}");
        }
        for program in ["claude", "agy", "antigravity", "muse", "shell"] {
            assert_eq!(check("A", program, ""), Err("isKnown"), "{program:?}");
        }
        for login in ["login; rm", "--key=abc", "a/b", "\"login\""] {
            assert_eq!(check("A", "my-agent", login), Err("badLogin"), "{login:?}");
        }
    }

    /// One test, as the list of the tools is one for the whole program.
    #[test]
    fn one_that_was_added_is_a_tool_until_it_is_removed() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("agents.json");
        for name in ["bb-writer", "bb-reader"] {
            fs::write(dir.path().join(if cfg!(windows) { format!("{name}.cmd") } else { name.into() }), "").unwrap();
        }
        let programs = Programs::from_dirs(vec![dir.path().into()]);
        let mut owns = Owns::open(file.clone());
        assert_eq!(owns.add(&own("Gone", "bb-gone", ""), &programs), Err("notInstalled"));
        assert_eq!(by_id("bb-writer"), None);

        owns.add(&own("Writer", "bb-writer", "auth sign-in"), &programs).unwrap();
        assert_eq!(owns.add(&own("Again", "bb-writer", ""), &programs), Err("isKnown"));
        let tool = by_id("bb-writer").unwrap();
        assert_eq!((tool.name, tool.program, tool.own), ("Writer", "bb-writer", Some(&["auth", "sign-in"][..])));
        let info = tool.info(None);
        assert_eq!((info.login.as_deref(), info.own, info.full, info.phone, info.accounts), (Some("bb-writer auth sign-in"), true, false, false, false));
        assert_eq!(all().last().map(|t| t.id), Some("bb-writer"), "after those that this app knows");

        let which = |line: &str| which_tool("bb-writer", &line.split(' ').map(String::from).collect::<Vec<_>>()).map(|t| t.id);
        assert_eq!(which("bb-writer go on"), Some("bb-writer"));
        assert_eq!(which("bb-writer auth sign-in"), None, "it signs in, and is no agent at work");
        assert_eq!(which_tool("node", &["node".into(), "/x/bin/bb-writer".into()]).map(|t| t.id), Some("bb-writer"));

        // The next start of the app, with one more that no version can take and one that is not on the computer now.
        owns.add(&own("Reader", "bb-reader", ""), &programs).unwrap();
        assert_eq!(by_id("bb-reader").unwrap().info(None).login.as_deref(), Some("bb-reader"), "it asks by itself");
        let mut saved: Vec<Value> = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
        saved.extend([serde_json::json!({ "name": "Bad", "program": "a b" }), serde_json::json!({ "name": "Away", "program": "bb-away" })]);
        fs::write(&file, serde_json::to_vec(&saved).unwrap()).unwrap();
        let mut owns = Owns::open(file.clone());
        let programs_now = || all().into_iter().filter(|t| t.own.is_some()).map(|t| t.program).collect::<Vec<_>>();
        assert_eq!(programs_now(), ["bb-writer", "bb-reader", "bb-away"]);

        owns.remove("bb-writer").unwrap();
        owns.remove("bb-writer").unwrap();
        assert_eq!((by_id("bb-writer"), programs_now()), (None, vec!["bb-reader", "bb-away"]));

        // Another program holds the file: nobody knows what is in it, and nothing is written over it.
        let again = file::held(&file);
        let mut owns = Owns::open(file.clone());
        assert_eq!((owns.add(&own("Writer", "bb-writer", ""), &programs), owns.remove("bb-reader")), (Err("failed"), Err("failed")));
        again();
        owns.add(&own("Writer", "bb-writer", ""), &programs).unwrap();
        assert_eq!(programs_now(), ["bb-reader", "bb-away", "bb-writer"], "and what was in it is still there");
        for program in programs_now() {
            owns.remove(program).unwrap();
        }
        assert_eq!(programs_now(), [""; 0]);
    }
}
