//! Several accounts of one person with the same tool, through the tool's own setting for it: each
//! account has a folder of its own, and the tool signs in to it by itself, on its own screen.
//! This app only knows which folder is which. It never reads, copies or moves a sign-in, and it
//! never changes to another account by itself.

use crate::tools::{CLAUDE, CODEX};
use crate::types::AccountInfo;
use crate::usage::Usage;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};

/// The accounts that there are now, for everything that looks at their folders.
pub type Shared = Arc<Mutex<Vec<Account>>>;

const LONGEST_NAME: usize = 24;
/// As many as the list of past conversations can show.
const MOST_MOVED: usize = crate::history::MOST;

struct Way {
    tool: &'static str,
    /// The variable that tells the tool which folder to use.
    variable: &'static str,
    /// The usual folder; another account has "-" and its name behind it.
    folder: &'static str,
    /// What the tool itself puts there. Other programs have folders with such names too.
    signs: &'static [&'static str],
}

const WAYS: &[Way] = &[
    Way { tool: CLAUDE, variable: "CLAUDE_CONFIG_DIR", folder: ".claude", signs: &[".claude.json"] },
    Way { tool: CODEX, variable: "CODEX_HOME", folder: ".codex", signs: &["auth.json", "sessions"] },
];

fn way(tool: &str) -> Option<&'static Way> {
    WAYS.iter().find(|w| w.tool == tool)
}

/// Whether this tool can have more than one account.
pub fn can_have_several(tool: &str) -> bool {
    way(tool).is_some()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Account {
    pub tool: &'static str,
    /// Empty for the usual one.
    pub name: String,
    pub folder: PathBuf,
    /// The user's own settings name this folder for the tool.
    pub told: bool,
}

impl Account {
    /// "claude", or "claude@work".
    pub fn id(&self) -> String {
        id(self.tool, &self.name)
    }

    /// The variable of this tool and what it has to be; without a folder it must not be there at
    /// all. Claude Code on a Mac looks for its sign-in somewhere else as soon as it is there, also
    /// when it names the usual folder.
    pub fn variable(&self) -> Option<(&'static str, Option<&Path>)> {
        way(self.tool).map(|w| (w.variable, (self.told || !self.name.is_empty()).then_some(self.folder.as_path())))
    }

    /// The same for a program that is started without a shell in between.
    pub fn tell(&self, command: &mut Command) {
        match self.variable() {
            Some((name, Some(folder))) => command.env(name, folder),
            Some((name, None)) => command.env_remove(name),
            None => command,
        };
    }
}

pub fn id(tool: &str, name: &str) -> String {
    if name.is_empty() { tool.into() } else { format!("{tool}@{name}") }
}

/// The folder itself, when this is a link to it.
pub(crate) fn real(folder: &Path) -> PathBuf {
    fs::canonicalize(folder).unwrap_or_else(|_| folder.into())
}

fn good(name: &str) -> bool {
    !name.is_empty() && name.len() <= LONGEST_NAME && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') && !name.starts_with('-')
}

#[derive(Default, Deserialize, Serialize)]
#[serde(default)]
struct Saved {
    /// Accounts that were added here. The tool may not have written anything in their folder yet.
    added: Vec<String>,
    /// The account that new agents of a tool use.
    chosen: BTreeMap<String, String>,
    /// Conversations that the user has moved to another account than the one whose folder they
    /// are in, by their id. The newest last.
    moved: Vec<(String, String)>,
}

/// Which accounts there are, and which one a new agent gets.
pub struct Accounts {
    file: PathBuf,
    home: PathBuf,
    /// What the user's own settings say about the folder of each tool.
    told: HashMap<&'static str, Told>,
    saved: Saved,
}

enum Told {
    /// The usual account is in this folder.
    Folder(PathBuf),
    /// It is the folder of one of the other accounts, so that is the one the user works with.
    Account(String),
}

impl Accounts {
    pub fn open(file: PathBuf, home: &Path) -> Self {
        let saved = fs::read(&file).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        Accounts { file, home: home.into(), told: HashMap::new(), saved }
    }

    /// The folder that the user's own settings name for a tool. What this app itself was started
    /// with counts first, and then what their shell says: an app from the Dock is told nothing.
    pub fn told(&mut self, tool: &str, folder: Option<PathBuf>) {
        let (Some(way), Some(folder)) = (way(tool), folder.filter(|f| f.is_absolute())) else { return };
        let name = folder.file_name().and_then(|n| n.to_str()).and_then(|n| n.strip_prefix(way.folder)?.strip_prefix('-'));
        let told = match name.filter(|n| good(n) && folder.parent() == Some(&self.home)) {
            Some(name) => Told::Account(name.into()),
            None => Told::Folder(folder),
        };
        self.told.entry(way.tool).or_insert(told);
    }

    /// The usual account of each tool first, then the others by name.
    pub fn list(&self) -> Vec<Account> {
        let mut names: Vec<String> = fs::read_dir(&self.home).into_iter().flatten().flatten().filter_map(|e| e.file_name().into_string().ok()).collect();
        names.sort();
        let mut list = vec![];
        for way in WAYS {
            let tool = way.tool;
            let told = self.told.get(tool).and_then(|told| if let Told::Folder(folder) = told { Some(folder.clone()) } else { None });
            let usual = Account { tool, name: String::new(), told: told.is_some(), folder: told.unwrap_or_else(|| self.home.join(way.folder)) };
            // Two names for one folder are one account.
            let mut there = vec![real(&usual.folder)];
            list.push(usual);
            for name in names.iter().filter_map(|n| n.strip_prefix(way.folder)?.strip_prefix('-')).filter(|n| good(n)) {
                let folder = self.folder(way, name);
                let used = self.saved.added.contains(&id(tool, name)) || way.signs.iter().any(|sign| folder.join(sign).exists());
                if used && folder.is_dir() && !there.contains(&real(&folder)) {
                    there.push(real(&folder));
                    list.push(Account { tool, name: name.into(), folder, told: false });
                }
            }
        }
        list
    }

    fn folder(&self, way: &Way, name: &str) -> PathBuf {
        self.home.join(format!("{}-{name}", way.folder))
    }

    /// The one of these that new agents of this tool use. Without a choice it is the one that the
    /// user gets in their own terminal.
    pub fn chosen<'a>(&self, list: &'a [Account], tool: &str) -> Option<&'a Account> {
        let own = || if let Some(Told::Account(name)) = self.told.get(tool) { name.as_str() } else { "" };
        let name = self.saved.chosen.get(tool).map_or_else(own, String::as_str);
        let find = |name: &str| list.iter().find(|a| a.tool == tool && a.name == name);
        find(name).or_else(|| find(""))
    }

    /// For the window and the icon's menu. `usages` are by the id of the account. `asks`: one that
    /// is not among them yet will be asked in a moment.
    pub fn info(&self, list: &[Account], usages: &HashMap<String, Usage>, asks: bool) -> Vec<AccountInfo> {
        let info = list.iter().map(|a| {
            let usage = usages.get(&a.id()).cloned().unwrap_or_default();
            AccountInfo { id: a.id(), tool: a.tool, name: a.name.clone(), chosen: self.chosen(list, a.tool) == Some(a), usage }
        });
        // A folder that something else has left behind, without anyone signed in, is no account.
        let used = |i: &AccountInfo| i.usage.signed_in != Some(false) && (usages.contains_key(&i.id) || !asks);
        info.filter(|i| i.name.is_empty() || i.chosen || self.saved.added.contains(&i.id) || used(i)).collect()
    }

    pub fn choose(&mut self, tool: &str, name: &str) -> Result<(), &'static str> {
        let account = self.list().into_iter().find(|a| a.tool == tool && a.name == name).ok_or("noAccount")?;
        self.saved.chosen.insert(account.tool.into(), account.name);
        self.save().map_err(|_| "failed")
    }

    /// Makes an empty folder for another account. The tool fills it when it is first opened, and
    /// asks the user to sign in then.
    pub fn add(&mut self, tool: &str, name: &str) -> Result<Account, &'static str> {
        let way = way(tool).ok_or("oneAccount")?;
        let name = name.trim();
        if !good(name) {
            return Err("accountName");
        }
        // Not every disk sees a difference between "Work" and "work".
        if self.list().iter().any(|a| a.tool == tool && a.name.eq_ignore_ascii_case(name)) {
            return Err("accountThere");
        }
        let folder = self.folder(way, name);
        // Something else has a folder of that name. It is not ours to use.
        fs::create_dir(&folder).map_err(|e| if e.kind() == io::ErrorKind::AlreadyExists { "accountThere" } else { "failed" })?;
        self.saved.added.push(id(tool, name));
        self.save().map_err(|_| "failed")?;
        Ok(Account { tool: way.tool, name: name.into(), folder, told: false })
    }

    /// The user went on with a conversation. `account`: another one than where it is kept, or
    /// nothing when it is there again.
    pub fn moved(&mut self, conversation: &str, account: Option<&str>) {
        let before = self.saved.moved.len();
        self.saved.moved.retain(|(id, _)| id != conversation);
        if let Some(name) = account {
            self.saved.moved.push((conversation.into(), name.into()));
            let many = self.saved.moved.len().saturating_sub(MOST_MOVED);
            self.saved.moved.drain(..many);
        } else if self.saved.moved.len() == before {
            return;
        }
        let _ = self.save(); // it still holds until the app ends
    }

    /// The account that this conversation was moved to, if it is still there.
    pub fn moved_to<'a>(&self, list: &'a [Account], tool: &str, conversation: &str) -> Option<&'a Account> {
        let (_, name) = self.saved.moved.iter().find(|(id, _)| id == conversation)?;
        list.iter().find(|a| a.tool == tool && a.name == *name)
    }

    fn save(&self) -> io::Result<()> {
        if let Some(dir) = self.file.parent() {
            fs::create_dir_all(dir)?;
        }
        let draft = self.file.with_extension("json.new");
        fs::write(&draft, serde_json::to_vec(&self.saved)?)?;
        fs::rename(&draft, &self.file)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn there(dir: &tempfile::TempDir) -> Accounts {
        let home = dir.path();
        Accounts::open(home.join("data/accounts.json"), home)
    }

    fn ids(a: &Accounts) -> Vec<String> {
        a.list().iter().map(Account::id).collect()
    }

    #[test]
    fn finds_the_folders_that_a_tool_has_used() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(ids(&there(&dir)), ["claude", "codex"], "the usual ones are always there");
        for file in [".claude-work/.claude.json", ".claude-mem/settings.json", ".codex-lab/auth.json", ".claude-a b/.claude.json"] {
            let path = dir.path().join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, "{}").unwrap();
        }
        fs::write(dir.path().join(".claude-file"), "").unwrap();
        let accounts = there(&dir);
        assert_eq!(ids(&accounts), ["claude", "claude@work", "codex", "codex@lab"], "a folder of some other program is not an account");
        let all = accounts.list();
        assert_eq!(all[0].variable(), Some(("CLAUDE_CONFIG_DIR", None)), "a start-up file of the shell must not lead to another account");
        assert_eq!(all[1].variable(), Some(("CLAUDE_CONFIG_DIR", Some(dir.path().join(".claude-work").as_path()))));
        assert_eq!(all[3].variable(), Some(("CODEX_HOME", Some(dir.path().join(".codex-lab").as_path()))));
    }

    #[test]
    fn the_folder_that_the_users_own_settings_name() {
        let dir = tempfile::tempdir().unwrap();
        let (work, moved) = (dir.path().join(".claude-work"), dir.path().join("settings/claude"));
        fs::create_dir(&work).unwrap();
        fs::write(work.join(".claude.json"), "{}").unwrap();
        // It is one of the other accounts: both are there, and new agents use that one.
        let mut accounts = there(&dir);
        accounts.told(CLAUDE, None);
        accounts.told(CLAUDE, Some("not/absolute".into()));
        accounts.told(CLAUDE, Some(work.clone()));
        let list = accounts.list();
        assert_eq!(ids(&accounts), ["claude", "claude@work", "codex"]);
        assert_eq!((list[0].variable(), accounts.chosen(&list, CLAUDE)), (Some(("CLAUDE_CONFIG_DIR", None)), Some(&list[1])));
        accounts.choose(CLAUDE, "").unwrap();
        assert_eq!(accounts.chosen(&list, CLAUDE), Some(&list[0]), "unless the user has chosen");
        // Any other folder is where the usual account lives. What was heard first stays.
        let mut accounts = there(&dir);
        accounts.told(CLAUDE, Some(moved.clone()));
        accounts.told(CLAUDE, Some("/elsewhere".into()));
        assert_eq!(accounts.list()[0].variable(), Some(("CLAUDE_CONFIG_DIR", Some(moved.as_path()))));
        assert_eq!(ids(&accounts), ["claude", "claude@work", "codex"]);
    }

    #[cfg(unix)]
    #[test]
    fn two_names_for_one_folder_are_one_account() {
        let dir = tempfile::tempdir().unwrap();
        let usual = dir.path().join(".claude");
        fs::create_dir(&usual).unwrap();
        fs::write(usual.join(".claude.json"), "{}").unwrap();
        std::os::unix::fs::symlink(&usual, dir.path().join(".claude-same")).unwrap();
        assert_eq!(ids(&there(&dir)), ["claude", "codex"]);
    }

    #[test]
    fn adds_one_and_remembers_the_choice() {
        let dir = tempfile::tempdir().unwrap();
        let mut accounts = there(&dir);
        let chosen = |accounts: &Accounts, tool: &str| accounts.chosen(&accounts.list(), tool).unwrap().id();
        assert_eq!(chosen(&accounts, CLAUDE), "claude");
        let added = accounts.add(CLAUDE, " work ").unwrap();
        assert_eq!((added.id().as_str(), added.folder.is_dir()), ("claude@work", true));
        assert_eq!(fs::read_dir(&added.folder).unwrap().count(), 0, "the tool itself fills it");
        accounts.choose(CLAUDE, "work").unwrap();
        assert_eq!(chosen(&there(&dir), CLAUDE), "claude@work", "also after a new start");
        assert_eq!(chosen(&there(&dir), CODEX), "codex");
        assert_eq!(accounts.choose(CLAUDE, "nobody"), Err("noAccount"));
        fs::remove_dir(&added.folder).unwrap();
        assert_eq!(chosen(&there(&dir), CLAUDE), "claude", "its folder is gone");
    }

    #[test]
    fn a_conversation_that_was_moved_stays_with_its_new_account() {
        let dir = tempfile::tempdir().unwrap();
        let mut accounts = there(&dir);
        accounts.add(CLAUDE, "work").unwrap();
        let list = accounts.list();
        let to = |accounts: &Accounts, id: &str| accounts.moved_to(&list, CLAUDE, id).map(|a| a.name.clone());
        accounts.moved("a", Some("work"));
        accounts.moved("b", Some("gone"));
        assert_eq!((to(&there(&dir), "a").as_deref(), to(&there(&dir), "b"), to(&there(&dir), "c")), (Some("work"), None, None), "also after a new start");
        accounts.moved("a", None);
        assert_eq!(to(&there(&dir), "a"), None);
        (0..MOST_MOVED + 5).for_each(|i| accounts.saved.moved.push((format!("x{i}"), "work".into())));
        accounts.moved("last", Some("work"));
        assert_eq!((accounts.saved.moved.len(), to(&accounts, "last").as_deref(), to(&accounts, "x0")), (MOST_MOVED, Some("work"), None));
    }

    #[test]
    fn a_folder_that_was_left_behind_is_not_shown() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["old", "work"] {
            let folder = dir.path().join(format!(".claude-{name}"));
            fs::create_dir(&folder).unwrap();
            fs::write(folder.join(".claude.json"), "{}").unwrap();
        }
        let mut accounts = there(&dir);
        accounts.add(CLAUDE, "new").unwrap();
        let out = || Usage { signed_in: Some(false), ..Usage::default() };
        let usages = HashMap::from(["claude", "claude@old", "claude@new"].map(|id| (id.to_string(), out())));
        let shown = |a: &Accounts| a.info(&a.list(), &usages, false).into_iter().map(|i| (i.id, i.chosen)).collect::<Vec<_>>();
        let row = |id: &str, chosen| (id.to_string(), chosen);
        assert_eq!(shown(&accounts), [row("claude", true), row("claude@new", false), row("claude@work", false), row("codex", true)]);
        let asked = accounts.info(&accounts.list(), &usages, true);
        assert!(!asked.iter().any(|i| i.name == "work"), "not before it is certain");
        accounts.choose(CLAUDE, "old").unwrap();
        assert!(shown(&accounts).contains(&row("claude@old", true)), "unless the user has chosen it");
    }

    #[test]
    fn a_name_cannot_lead_to_another_folder() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join(".claude-mem")).unwrap();
        let mut accounts = there(&dir);
        for bad in ["", "  ", "../x", "a/b", r"a\b", "a b", "-x", "é", "a.b", &"x".repeat(25)] {
            assert_eq!(accounts.add(CLAUDE, bad), Err("accountName"), "{bad}");
        }
        assert_eq!(accounts.add(CLAUDE, "mem"), Err("accountThere"), "it belongs to some other program");
        accounts.add(CLAUDE, "work").unwrap();
        assert_eq!(accounts.add(CLAUDE, "Work"), Err("accountThere"));
        assert_eq!(accounts.add("grok", "work"), Err("oneAccount"));
    }
}
