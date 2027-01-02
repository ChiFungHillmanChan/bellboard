//! Several accounts of one person with the same tool, through the tool's own setting for it: each
//! account has a folder of its own, and the tool signs in to it by itself, on its own screen.
//! This app only knows which folder is which. It never reads, copies or moves a sign-in, and it
//! never changes to another account by itself.
//!
//! A new agent gets the account that the user names for it, else the one of the rule for its folder,
//! else the one that they have chosen for the tool. That one of them is at its limit changes nothing
//! of this: the window says so, and says which other one has room.

use crate::file;
use crate::project::typed_folder;
use crate::tools::{CLAUDE, CODEX, IS_READ, OPENCLAW};
use crate::transcript::one_line;
use crate::types::{AccountInfo, Near};
use crate::usage::{Limit, Usage};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};

/// The accounts that there are now, for everything that looks at their folders.
pub type Shared = Arc<Mutex<Vec<Account>>>;

const LONGEST_NAME: usize = 24;
/// Of a name to show, in characters.
const LONGEST_LABEL: usize = 40;

/// Where `cswap run` keeps a folder for each account, such as `2-me_example.com`: the number that the user types, and
/// the e-mail with "_" for what a file name should not have.
const CSWAP: &str = ".claude-swap-backup/sessions";
/// In the name of a file beside such a folder, or in an older version inside it: cswap has a newer sign-in for it.
const CSWAP_OLD: &str = ".cswap-stale-credentials";

fn cswap_email(email: &str) -> String {
    email.chars().map(|c| if c.is_ascii_alphanumeric() || "._-".contains(c) { c } else { '_' }).collect()
}
/// As many as the list of past conversations can show.
const MOST_MOVED: usize = crate::history::MOST;

struct Way {
    tool: &'static str,
    /// The variable that tells the tool which folder to use.
    variable: &'static str,
    /// The usual folder; another account has "-" and its name behind it.
    folder: &'static str,
    /// What signs in to the tool before its folder is asked. In the environment of the user it can be a key for another program.
    before: &'static [&'static str],
    /// What the tool itself puts there. Other programs have folders with such names too. Never the file of a sign-in:
    /// that one is not looked for either.
    signs: &'static [&'static str],
}

const CLAUDE_BEFORE: &[&str] =
    &["ANTHROPIC_API_KEY", "ANTHROPIC_AUTH_TOKEN", "CLAUDE_CODE_OAUTH_TOKEN", "CLAUDE_CODE_USE_BEDROCK", "CLAUDE_CODE_USE_VERTEX", "CLAUDE_CODE_USE_FOUNDRY"];
const WAYS: &[Way] = &[
    Way { tool: CLAUDE, variable: "CLAUDE_CONFIG_DIR", folder: ".claude", before: CLAUDE_BEFORE, signs: &[".claude.json"] },
    Way { tool: CODEX, variable: "CODEX_HOME", folder: ".codex", before: &["CODEX_ACCESS_TOKEN"], signs: &["sessions"] },
    // Nobody has seen yet what these leave in such a folder, so only one that was added here is an account.
    Way { tool: "grok", variable: "GROK_HOME", folder: ".grok", before: &["XAI_API_KEY"], signs: &[] },
    Way { tool: "kimi", variable: "KIMI_CODE_HOME", folder: ".kimi-code", before: &[], signs: &[] },
    Way { tool: "qwen", variable: "QWEN_HOME", folder: ".qwen", before: &[], signs: &[] },
    // Its file of settings is looked for in the same folder, unless one of the others names another one.
    Way { tool: OPENCLAW, variable: "OPENCLAW_STATE_DIR", folder: ".openclaw", before: &["OPENCLAW_CONFIG_PATH", "OPENCLAW_PROFILE"], signs: &[] },
];

fn way(tool: &str) -> Option<&'static Way> {
    WAYS.iter().find(|w| w.tool == tool)
}

/// Each tool that can have more than one account, and its variable. What the user's own settings say there is for
/// `Accounts::told`.
pub fn variables() -> impl Iterator<Item = (&'static str, &'static str)> {
    WAYS.iter().map(|way| (way.tool, way.variable))
}

/// What the folder of its usual account is called, where a tool can have more than one.
pub fn folder_of(tool: &str) -> Option<&'static str> {
    way(tool).map(|way| way.folder)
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

    /// The variables that must not be there, or the tool would work with what they say and not with this account. The usual
    /// one is what the user gets in their own terminal, so it keeps them.
    pub fn without(&self) -> &'static [&'static str] {
        way(self.tool).filter(|_| !self.name.is_empty()).map_or(&[], |way| way.before)
    }

    /// One of those that the user opens with `cswap run`. Before it opens one, cswap sees to it that the sign-in in there
    /// is the newest one. One that is not open can have an old copy, and who uses that can cost the user the sign-in. So
    /// this app opens none of them, and asks one only while the user has it open.
    pub fn of_cswap(&self) -> bool {
        self.folder.parent().is_some_and(|folder| folder.ends_with(CSWAP))
    }

    /// cswap has said itself that the sign-in in this folder is an old one.
    pub fn is_outdated(&self) -> bool {
        let beside = || Some(self.folder.with_file_name(format!(".{}{CSWAP_OLD}", self.folder.file_name()?.to_str()?)));
        self.of_cswap() && (self.folder.join(CSWAP_OLD).exists() || beside().is_none_or(|file| file.exists()))
    }

    /// What the name of such a folder says of the e-mail.
    fn cswap_says(&self) -> &str {
        let name = self.folder.file_name().and_then(|name| name.to_str()).filter(|_| self.of_cswap());
        name.and_then(|name| name.split_once('-')).map_or("", |(_, email)| email)
    }

    /// Whether this account finds this conversation of Claude Code by itself: it is in its folder, or in one that it shares.
    pub fn keeps(&self, conversation: &Path) -> bool {
        conversation.starts_with(&self.folder) || real(conversation).starts_with(real(&self.folder.join("projects")))
    }

    /// The same for a program that is started without a shell in between.
    pub fn tell(&self, command: &mut Command) {
        for name in self.without() {
            command.env_remove(name);
        }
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

/// In this folder and below, new agents of this tool use this account.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Rule {
    pub tool: String,
    /// The whole path, as the user has written it.
    pub folder: String,
    /// Empty for the usual account.
    #[serde(default)]
    pub name: String,
}

/// How a system tells the names of folders apart.
#[derive(Clone, Copy, Debug)]
struct Names {
    /// "Work" and "work" are one folder. A Mac can have a disk where they are two. That is rare, and then a rule for the
    /// one counts for the other.
    any_case: bool,
    /// A path can have `\` between its parts, and not only `/`.
    backslash: bool,
}

impl Names {
    const HERE: Names = Names { any_case: cfg!(any(windows, target_os = "macos")), backslash: cfg!(windows) };

    fn parts(self, folder: &str) -> Vec<String> {
        let folder = if self.any_case { folder.to_lowercase() } else { folder.into() };
        folder.split(|c| c == '/' || self.backslash && c == '\\').filter(|part| !part.is_empty()).map(String::from).collect()
    }

    /// Whether the second folder is the first one, or below it. By whole names: `/a/bc` is not below `/a/b`.
    fn holds(self, above: &str, folder: &str) -> bool {
        self.parts(folder).starts_with(&self.parts(above))
    }
}

/// The whole path of a folder that was typed: with the user's home for `~`, and without `..`. Only the words count and
/// not what is on the disk, so a link is a folder of its own, and the answer is the same for a folder that is not there.
fn whole(home: &Path, typed: &str) -> Option<PathBuf> {
    let folder = typed_folder(home, typed);
    let mut whole = PathBuf::new();
    for part in folder.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => drop(whole.pop()),
            part => whole.push(part),
        }
    }
    folder.is_absolute().then_some(whole)
}

#[derive(Clone, Default, PartialEq, Serialize)]
struct Saved {
    /// Accounts that were added here. The tool may not have written anything in their folder yet.
    added: Vec<String>,
    /// The account that new agents of a tool use.
    chosen: BTreeMap<String, String>,
    /// Conversations that the user has moved to another account than the one whose folder they
    /// are in, by their id. The newest last.
    moved: Vec<(String, String)>,
    /// One for a folder at most, by the tool and then by the folder. A file from before 0.4 has none.
    rules: Vec<Rule>,
    /// Accounts that have the setup of the usual one: see `setup::share`. A file from before 0.5 has none of this and of
    /// what follows.
    shares: Vec<String>,
    /// What the user calls an account, by its id.
    labels: BTreeMap<String, String>,
    /// Those that the user has taken off the list. Their folders are still there.
    gone: Vec<String>,
}

impl Saved {
    /// What is in the file. What is not there means nothing, and one thing that this version cannot read is left out by
    /// itself: it must not take all the others with it. The same for a rule whose folder is no whole path: an empty one
    /// would count everywhere.
    fn read(bytes: &[u8]) -> Self {
        fn each<T: DeserializeOwned>(list: &Value) -> Vec<T> {
            list.as_array().into_iter().flatten().filter_map(|one| T::deserialize(one).ok()).collect()
        }
        let v: Value = serde_json::from_slice(bytes).unwrap_or_default();
        let chosen = v["chosen"].as_object().into_iter().flatten().filter_map(|(tool, name)| Some((tool.clone(), name.as_str()?.into())));
        let labels = v["labels"].as_object().into_iter().flatten().filter_map(|(id, label)| Some((id.clone(), label.as_str()?.into())));
        let mut rules: Vec<Rule> = each(&v["rules"]);
        rules.retain(|rule| Path::new(&rule.folder).is_absolute());
        Saved { added: each(&v["added"]), chosen: chosen.collect(), moved: each(&v["moved"]), rules, shares: each(&v["shares"]), labels: labels.collect(), gone: each(&v["gone"]) }
    }

    /// Nothing that was said about this account counts any more. Only conversations of Claude Code can go on with another one.
    fn forgets(&mut self, account: &Account) {
        let id = account.id();
        for ids in [&mut self.added, &mut self.shares, &mut self.gone] {
            ids.retain(|one| *one != id);
        }
        self.labels.remove(&id);
        self.rules.retain(|rule| !rule.is_for(account.tool, &account.name));
        self.chosen.retain(|tool, name| tool != account.tool || *name != account.name);
        self.moved.retain(|(_, name)| account.tool != CLAUDE || *name != account.name);
    }

    fn goes_on(&mut self, conversation: &str, account: Option<&str>) {
        self.moved.retain(|(id, _)| id != conversation);
        if let Some(name) = account {
            self.moved.push((conversation.into(), name.into()));
            let many = self.moved.len().saturating_sub(MOST_MOVED);
            self.moved.drain(..many);
        }
    }
}

/// Which accounts there are, and which one a new agent gets. Whoever asks for that waits for no disk: `Folders`
/// looks at it, on its own.
pub struct Accounts {
    file: PathBuf,
    home: PathBuf,
    /// What the user's own settings say about the folder of each tool.
    told: HashMap<&'static str, Told>,
    saved: Saved,
    /// What the file has is in `saved`. Until then it is not written, as that would take away what is in it.
    known: bool,
    /// The conversations that went on until then: see `moved`.
    unwritten: Vec<(String, Option<String>)>,
}

/// Where the folders of the accounts are looked for: a copy, for the one who looks. Their disk can take its time.
pub struct Folders {
    home: PathBuf,
    told: HashMap<&'static str, Told>,
    added: Vec<String>,
    gone: Vec<String>,
}

#[derive(Clone)]
enum Told {
    /// The usual account is in this folder.
    Folder(PathBuf),
    /// It is the folder of one of the other accounts, so that is the one the user works with.
    Account(String),
}

impl Accounts {
    /// A missing or damaged file is an empty one, and stays as it is until something changes.
    pub fn open(file: PathBuf, home: &Path) -> Self {
        let mut all = Accounts { file, home: home.into(), told: HashMap::new(), saved: Saved::default(), known: false, unwritten: vec![] };
        all.look_again();
        all
    }

    /// Reads the file when it could not be read before: no rule of the user may stay away for good because another program
    /// held the file for a moment. Does nothing when what is in it is known.
    pub fn look_again(&mut self) {
        if self.known {
            return;
        }
        let Ok(bytes) = file::read(&self.file) else { return };
        (self.saved, self.known) = (Saved::read(&bytes), true);
        if !self.unwritten.is_empty() {
            for (conversation, account) in std::mem::take(&mut self.unwritten) {
                self.saved.goes_on(&conversation, account.as_deref());
            }
            let _ = self.write(&self.saved);
        }
    }

    /// Whether it is known what the user has added, chosen and ruled. If not, nobody can say which account a folder has,
    /// and nothing of it can be changed.
    pub fn is_known(&self) -> bool {
        self.known
    }

    /// The new state, or the old one when it cannot be written: what comes back with the next start of the app must not be
    /// something else than the user has seen.
    fn change(&mut self, change: impl FnOnce(&mut Saved)) -> Result<(), &'static str> {
        self.look_again();
        if !self.known {
            return Err("accountsUnread");
        }
        let mut saved = self.saved.clone();
        change(&mut saved);
        if saved != self.saved {
            self.write(&saved).map_err(|_| "failed")?;
            self.saved = saved;
        }
        Ok(())
    }

    fn write(&self, saved: &Saved) -> io::Result<()> {
        file::write(&self.file, &serde_json::to_vec(saved)?)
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

    pub fn folders(&self) -> Folders {
        Folders { home: self.home.clone(), told: self.told.clone(), added: self.saved.added.clone(), gone: self.saved.gone.clone() }
    }

    /// What `Folders` finds, for someone who has this alone.
    pub fn list(&self) -> Vec<Account> {
        self.folders().list()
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
        let info = |a: &Account| {
            let mut usage = usages.get(&a.id()).cloned().unwrap_or_default();
            if usage.email.is_empty() {
                usage.email = a.cswap_says().into();
            }
            let label = self.saved.labels.get(&a.id()).cloned().unwrap_or_default();
            AccountInfo { id: a.id(), tool: a.tool, name: a.name.clone(), label, shares: self.shares(a), chosen: self.chosen(list, a.tool) == Some(a), watched: a.of_cswap(), usage, ..AccountInfo::default() }
        };
        // One of cswap may not be asked now, and is there all the same. Who the others are has to be known first.
        // Only what both have said themselves. Codex can have several plans for one e-mail, and does not say which one it is.
        let sign_in = |a: &Account| usages.get(&a.id()).filter(|u| u.signed_in == Some(true) && !u.email.is_empty()).map(|u| (a.tool, &u.email, &u.org, &u.plan));
        let same = |a: &Account, before: &[Account]| sign_in(a).and_then(|who| before.iter().find(|b| sign_in(b) == Some(who))).map(|b| b.name.clone());
        let known = |a: &Account| usages.contains_key(&a.id()) || !asks || a.of_cswap() && usages.contains_key(a.tool);
        // A folder that something else has left behind, without anyone signed in, is no account; cswap has none of those.
        // Nor is a second one of somebody who is there already.
        let used = |i: &AccountInfo, a: &Account, before: &[Account]| (i.watched || i.usage.signed_in != Some(false)) && known(a) && !before.iter().any(|b| is_same(usages, b, a));
        let ruled = |i: &AccountInfo| self.saved.rules.iter().any(|rule| rule.is_for(i.tool, &i.name));
        let all = list.iter().enumerate().map(|(place, a)| (AccountInfo { same: same(a, &list[..place]), ..info(a) }, a, &list[..place]));
        // Of a tool whose use nobody reads there is something to see only once it has a second account.
        let alone = |a: &Account| !IS_READ.contains(&a.tool) && list.iter().filter(|b| b.tool == a.tool).count() == 1;
        let all = all.filter(|(_, a, _)| !alone(a));
        all.filter(|(i, a, before)| i.name.is_empty() || i.chosen || self.saved.added.contains(&i.id) || ruled(i) || used(i, a, before)).map(|(i, ..)| i).collect()
    }

    /// `list`: the accounts that there are.
    pub fn choose(&mut self, list: &[Account], tool: &str, name: &str) -> Result<(), &'static str> {
        let account = list.iter().find(|a| a.tool == tool && a.name == name && !a.of_cswap()).ok_or("noAccount")?;
        self.change(|saved| drop(saved.chosen.insert(account.tool.into(), account.name.clone())))
    }

    /// This one was made with `Folders::make`. It is a new one and can be somebody else's, so what was said about an account
    /// of its name before does not count for it: no rule, no choice and no conversation that went on with that one.
    pub fn added(&mut self, account: &Account) -> Result<(), &'static str> {
        self.change(|saved| {
            saved.forgets(account);
            saved.added.push(account.id());
        })
    }

    /// The user has taken it off the list. Its folder stays as it is, with its sign-in and its conversations, and is there
    /// again when an account of this name is added. The usual one and those of another program stay on the list.
    pub fn forget(&mut self, account: &Account) -> Result<(), &'static str> {
        if account.name.is_empty() || account.of_cswap() {
            return Err("noAccount");
        }
        self.change(|saved| {
            saved.forgets(account);
            saved.gone.push(account.id());
        })
    }

    /// What the user calls this account from now on. Nothing but spaces: by its name again. `list`: the accounts that there are.
    pub fn rename(&mut self, list: &[Account], tool: &str, name: &str, label: &str) -> Result<(), &'static str> {
        let account = list.iter().find(|a| a.tool == tool && a.name == name).ok_or("noAccount")?;
        let label = one_line(label, LONGEST_LABEL);
        self.change(|saved| {
            saved.labels.remove(&account.id());
            if !label.is_empty() {
                saved.labels.insert(account.id(), label);
            }
        })
    }

    /// Whether this one has the setup of the usual one: see `setup::share`.
    pub fn shares(&self, account: &Account) -> bool {
        self.saved.shares.contains(&account.id())
    }

    pub fn share(&mut self, account: &Account) -> Result<(), &'static str> {
        self.change(|saved| {
            saved.shares.retain(|id| *id != account.id());
            saved.shares.push(account.id());
        })
    }

    /// All of them, also one whose folder or whose account is not there now.
    pub fn rules(&self) -> Vec<Rule> {
        self.saved.rules.clone()
    }

    /// New agents of this tool use this account in this folder and below, or no certain one any more. A folder has one
    /// rule at most. Whether the account is there is not looked at: without it the rule does nothing.
    pub fn rule(&mut self, tool: &str, folder: &str, name: Option<&str>) -> Result<(), &'static str> {
        let tool = way(tool).ok_or("oneAccount")?.tool;
        let folder = whole(&self.home, folder).ok_or("noFolder")?.to_string_lossy().into_owned();
        if name.is_some_and(|name| !name.is_empty() && !good(name)) {
            return Err("noAccount");
        }
        let parts = Names::HERE.parts(&folder);
        self.change(|saved| {
            saved.rules.retain(|rule| rule.tool != tool || Names::HERE.parts(&rule.folder) != parts);
            if let Some(name) = name {
                saved.rules.push(Rule { tool: tool.into(), folder, name: name.into() });
                saved.rules.sort_by(|a, b| (&a.tool, &a.folder).cmp(&(&b.tool, &b.folder)));
            }
        })
    }

    /// The rule that counts in this folder: the longest one that holds it. One whose account is not among these does not
    /// count. The folder can be written as the user types it.
    pub fn rule_for(&self, list: &[Account], tool: &str, folder: &Path) -> Option<&Rule> {
        let folder = whole(&self.home, &folder.to_string_lossy())?.to_string_lossy().into_owned();
        let holds = |rule: &&Rule| rule.tool == tool && Names::HERE.holds(&rule.folder, &folder) && list.iter().any(|a| rule.is_for(a.tool, &a.name));
        self.saved.rules.iter().filter(holds).max_by_key(|rule| Names::HERE.parts(&rule.folder).len())
    }

    /// The account of that rule.
    pub fn for_folder<'a>(&self, list: &'a [Account], tool: &str, folder: &Path) -> Option<&'a Account> {
        let rule = self.rule_for(list, tool, folder)?;
        list.iter().find(|a| rule.is_for(a.tool, &a.name))
    }

    /// The user went on with a conversation. `account`: another one than where it is kept, or
    /// nothing when it is there again. That is so whether it can be written or not: then it is known until the app ends.
    pub fn moved(&mut self, conversation: &str, account: Option<&str>) {
        self.look_again();
        let before = self.saved.moved.clone();
        self.saved.goes_on(conversation, account);
        if !self.known {
            self.unwritten.push((conversation.into(), account.map(String::from)));
        } else if self.saved.moved != before {
            let _ = self.write(&self.saved);
        }
    }

    /// This conversation runs with this account now. Where that one shares its conversations with the usual one their folder
    /// does not say so, and it is kept here. Whoever runs it last counts, also in a terminal of the user's own.
    pub fn seen_with(&mut self, conversation: &str, account: &Account) {
        let before = self.saved.moved.iter().find(|(id, _)| id == conversation).map(|(_, name)| name.as_str());
        let shared = |name: &str| self.saved.shares.contains(&id(account.tool, name));
        let now = (!account.name.is_empty()).then_some(account.name.as_str());
        if account.tool == CLAUDE && self.known && before != now && (shared(&account.name) || before.is_some_and(shared)) {
            self.moved(conversation, now);
        }
    }

    /// The account that this conversation was moved to, if it is still there.
    pub fn moved_to<'a>(&self, list: &'a [Account], tool: &str, conversation: &str) -> Option<&'a Account> {
        let (_, name) = self.saved.moved.iter().find(|(id, _)| id == conversation)?;
        list.iter().find(|a| a.tool == tool && a.name == *name)
    }
}

impl Rule {
    pub fn is_for(&self, tool: &str, name: &str) -> bool {
        self.tool == tool && self.name == name
    }
}

impl Folders {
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
                let used = self.added.contains(&id(tool, name)) || way.signs.iter().any(|sign| folder.join(sign).exists());
                if used && !self.gone.contains(&id(tool, name)) && folder.is_dir() && !there.contains(&real(&folder)) {
                    there.push(real(&folder));
                    list.push(Account { tool, name: name.into(), folder, told: false });
                }
            }
            for (name, folder) in self.of_cswap().into_iter().filter(|_| tool == CLAUDE) {
                if !there.contains(&real(&folder)) && !list.iter().any(|a| a.tool == tool && a.name == name) {
                    there.push(real(&folder));
                    list.push(Account { tool, name, folder, told: false });
                }
            }
        }
        list
    }

    /// The folders of `cswap run`, by their number. An account there is called as its number is typed.
    fn of_cswap(&self) -> Vec<(String, PathBuf)> {
        let folders = fs::read_dir(self.home.join(CSWAP)).into_iter().flatten().flatten().map(|e| e.path());
        let number = |folder: &Path| folder.file_name()?.to_str()?.split_once('-')?.0.parse::<u32>().ok();
        let mut found: Vec<(u32, PathBuf)> = folders.filter_map(|folder| Some((number(&folder)?, folder))).filter(|(_, folder)| folder.join(".claude.json").exists()).collect();
        found.sort();
        found.into_iter().map(|(number, folder)| (format!("cswap-{number}"), folder)).collect()
    }

    fn folder(&self, way: &Way, name: &str) -> PathBuf {
        self.home.join(format!("{}-{name}", way.folder))
    }

    /// Makes an empty folder for another account. The tool fills it when it is first opened, and
    /// asks the user to sign in then. One that was taken off the list is there again, with its folder as it was left. Goes on
    /// with `Accounts::added`.
    pub fn make(&self, tool: &str, name: &str) -> Result<Account, &'static str> {
        let way = way(tool).ok_or("oneAccount")?;
        let name = name.trim();
        if !good(name) {
            return Err("accountName");
        }
        // Not every disk sees a difference between "Work" and "work".
        if self.list().iter().any(|a| a.tool == tool && a.name.eq_ignore_ascii_case(name)) {
            return Err("accountThere");
        }
        let left = self.gone.iter().filter_map(|id| id.strip_prefix(tool)?.strip_prefix('@')).find(|gone| gone.eq_ignore_ascii_case(name));
        if let Some(account) = left.map(|name| Account { tool: way.tool, name: name.into(), folder: self.folder(way, name), told: false }).filter(|a| a.folder.is_dir()) {
            return Ok(account);
        }
        let folder = self.folder(way, name);
        // Something else has a folder of that name. It is not ours to use.
        fs::create_dir(&folder).map_err(|e| if e.kind() == io::ErrorKind::AlreadyExists { "accountThere" } else { "failed" })?;
        Ok(Account { tool: way.tool, name: name.into(), folder, told: false })
    }
}

/// Whether the second of these is signed in as the first one is. Of an account of cswap that was not asked only the name
/// of its folder is known. Codex can have several plans for one e-mail and does not say which one it is.
fn is_same(usages: &HashMap<String, Usage>, first: &Account, second: &Account) -> bool {
    let Some(one) = usages.get(&first.id()).filter(|one| one.signed_in == Some(true) && !one.email.is_empty()) else { return false };
    let same = match usages.get(&second.id()).filter(|other| !other.email.is_empty()) {
        Some(other) => one.email == other.email && one.org == other.org,
        None => cswap_email(&one.email) == second.cswap_says(),
    };
    first.tool == CLAUDE && second.tool == CLAUDE && same
}

/// From so much of a limit on there is nothing left to work with, in percent.
const FULL: f64 = 98.0;
/// From so much on the user is told, as long as another account has more room: a long step could use up the rest.
const NEAR: f64 = 90.0;
/// For so long a reading counts that does not say when its limit starts again, in milliseconds.
const READING_HOLDS: i64 = 30 * 60_000;

/// Whether the limit starts again later than now, as far as it says so.
fn is_ahead(limit: &Limit, now: i64) -> Option<bool> {
    limit.resets_at.map(|at| at * 1000 > now)
}

/// Nothing while there is room. Otherwise when the account is free again, in seconds, if that is known. `now` is in
/// milliseconds. One limit that is full is enough where it counts for every model, whatever one of a single kind says
/// beside it. A plan that has only limits for some kinds of models is full when no kind has room. `usage` has to have
/// the limits that have started again too: a kind of which nothing is left would not be seen to have room.
pub fn full_until(usage: &Usage, now: i64) -> Option<Option<i64>> {
    from_until(usage, now, FULL)
}

/// The same for the limits of which at least so much is used.
fn from_until(usage: &Usage, now: i64, least: f64) -> Option<Option<i64>> {
    let holds = usage.at.is_some_and(|at| now - at <= READING_HOLDS);
    // When this kind has room again. The largest number: nobody knows.
    let until = |models: &str| {
        let full = usage.limits.iter().filter(|l| l.models == models && l.percent >= least && is_ahead(l, now).unwrap_or(holds));
        full.map(|l| l.resets_at.unwrap_or(i64::MAX)).max()
    };
    let kinds: BTreeSet<&str> = usage.limits.iter().map(|l| l.models.as_str()).collect();
    let first = if kinds.contains("") { until("")? } else { kinds.into_iter().map(until).collect::<Option<Vec<_>>>()?.into_iter().min()? };
    Some((first != i64::MAX).then_some(first))
}

/// The other account of this tool that has the most room, by the fullest limit of each. What is not known counts as
/// nothing. The first one of the list when several are the same.
pub fn roomiest<'a>(infos: &'a [AccountInfo], tool: &str, not: &str, now: i64) -> Option<&'a AccountInfo> {
    let fullest = |i: &AccountInfo| fullest(&i.usage, now);
    let others = infos.iter().filter(|i| i.tool == tool && i.name != not && !i.watched && i.usage.signed_in != Some(false) && full_until(&i.usage, now).is_none());
    others.min_by(|a, b| fullest(a).total_cmp(&fullest(b)))
}

/// How much of its fullest limit is used.
fn fullest(usage: &Usage, now: i64) -> f64 {
    usage.limits.iter().filter(|l| is_ahead(l, now) == Some(true)).map(|l| l.percent).fold(0.0, f64::max)
}

/// The same of those that count for every model, where there are such, and also where nobody knows when one starts again.
fn most_used(usage: &Usage, now: i64) -> f64 {
    let all = usage.limits.iter().any(|l| l.models.is_empty());
    usage.limits.iter().filter(|l| (!all || l.models.is_empty()) && is_ahead(l, now) != Some(false)).map(|l| l.percent).fold(0.0, f64::max)
}

/// Says of each of them whether it is full or nearly so, and which other one the user could go on with. Once their limits are the
/// newest that are known, and before those that have started again are taken away: see `full_until`.
pub fn see_limits(infos: &mut [AccountInfo], now: i64) {
    let next: Vec<_> = infos.iter().map(|i| roomiest(infos, i.tool, &i.name, now).map(|other| (other.name.clone(), from_until(&other.usage, now, NEAR).is_none()))).collect();
    for (info, next) in infos.iter_mut().zip(next) {
        let until = full_until(&info.usage, now);
        let near = from_until(&info.usage, now, NEAR).filter(|_| until.is_none());
        info.near = near.map(|until| Near { percent: most_used(&info.usage, now), until });
        // From one that is nearly full nobody is sent to another that is so too.
        info.next = next.filter(|(_, has_room)| *has_room || near.is_none()).map(|(name, _)| name);
        (info.full, info.until) = (until.is_some(), until.flatten());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::usage::Limit;

    fn add(accounts: &mut Accounts, tool: &str, name: &str) -> Result<Account, &'static str> {
        let account = accounts.folders().make(tool, name)?;
        accounts.added(&account).map(|()| account)
    }

    fn there(dir: &tempfile::TempDir) -> Accounts {
        let home = dir.path();
        Accounts::open(home.join("data/accounts.json"), home)
    }

    fn ids(a: &Accounts) -> Vec<String> {
        a.list().iter().filter(|a| [CLAUDE, CODEX].contains(&a.tool)).map(Account::id).collect()
    }

    #[test]
    fn finds_the_folders_that_a_tool_has_used() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(ids(&there(&dir)), ["claude", "codex"], "the usual ones are always there");
        for file in [".claude-work/.claude.json", ".claude-mem/settings.json", ".codex-lab/sessions/a", ".codex-dotfiles/config.toml", ".codex-out/auth.json", ".claude-a b/.claude.json"] {
            let path = dir.path().join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, "{}").unwrap();
        }
        fs::write(dir.path().join(".claude-file"), "").unwrap();
        let accounts = there(&dir);
        assert_eq!(ids(&accounts), ["claude", "claude@work", "codex", "codex@lab"], "a folder of some other program is not an account, and nobody looks for a sign-in");
        let all = accounts.list();
        assert_eq!(all[0].variable(), Some(("CLAUDE_CONFIG_DIR", None)), "a start-up file of the shell must not lead to another account");
        assert_eq!(all[1].variable(), Some(("CLAUDE_CONFIG_DIR", Some(dir.path().join(".claude-work").as_path()))));
        assert_eq!(all[3].variable(), Some(("CODEX_HOME", Some(dir.path().join(".codex-lab").as_path()))));
    }

    #[test]
    fn every_tool_that_keeps_its_sign_in_in_a_folder_can_have_several_accounts() {
        let dir = tempfile::tempdir().unwrap();
        let mut accounts = there(&dir);
        for (tool, variable, folder) in [("grok", "GROK_HOME", ".grok"), ("kimi", "KIMI_CODE_HOME", ".kimi-code"), ("qwen", "QWEN_HOME", ".qwen"), (OPENCLAW, "OPENCLAW_STATE_DIR", ".openclaw")] {
            assert!(crate::tools::by_id(tool).is_some() && can_have_several(tool), "{tool}");
            fs::create_dir(dir.path().join(format!("{folder}-dev"))).unwrap();
            let of = |accounts: &Accounts| accounts.list().into_iter().filter(|a| a.tool == tool).collect::<Vec<_>>();
            assert_eq!(of(&accounts).len(), 1, "a folder of that name can be anything");
            let shown = |accounts: &Accounts| accounts.info(&accounts.list(), &HashMap::new(), true).iter().filter(|i| i.tool == tool).count();
            assert_eq!(shown(&accounts), 0, "there is nothing to tell of it");
            add(&mut accounts, tool, "work").unwrap();
            assert_eq!(shown(&accounts), 2);
            let [usual, work] = &of(&accounts)[..] else { panic!("{tool}") };
            assert_eq!((usual.variable(), work.variable()), (Some((variable, None)), Some((variable, Some(dir.path().join(format!("{folder}-work")).as_path())))));
            // Where the user's own settings name a folder, the usual one stays there.
            accounts.told(tool, Some(dir.path().join("elsewhere")));
            assert_eq!(of(&accounts)[0].variable(), Some((variable, Some(dir.path().join("elsewhere").as_path()))));
        }
        assert_eq!(variables().count(), 6);
        for tool in ["antigravity", "cursor", "muse", "opencode", "copilot", "amp"] {
            assert!(!can_have_several(tool), "{tool}");
        }
    }

    /// Seen with Claude Code 2.1.358 and Codex 0.177.3: with one of these the tool asks nobody who is signed in to the folder.
    #[test]
    fn a_key_in_the_users_shell_is_not_used_in_place_of_an_account_that_was_added() {
        let dir = tempfile::tempdir().unwrap();
        for file in [".claude-work/.claude.json", ".codex-lab/sessions/a"] {
            fs::create_dir_all(dir.path().join(file)).unwrap();
        }
        let all = there(&dir).list();
        for (account, names) in [(&all[1], &["ANTHROPIC_API_KEY", "ANTHROPIC_AUTH_TOKEN", "CLAUDE_CODE_OAUTH_TOKEN", "CLAUDE_CODE_USE_BEDROCK"][..]), (&all[3], &["CODEX_ACCESS_TOKEN"])] {
            let mut command = Command::new("x");
            account.tell(command.envs(names.iter().map(|name| (name, "a key"))));
            for name in names {
                assert!(account.without().contains(name) && command.get_envs().any(|(key, value)| key == *name && value.is_none()), "{name} for {}", account.id());
            }
        }
        // The usual one is what the user gets in their own terminal, with a key or without.
        assert!(all[0].without().is_empty() && all[2].without().is_empty());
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
        accounts.choose(&accounts.list(), CLAUDE, "").unwrap();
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
        let added = add(&mut accounts, CLAUDE, " work ").unwrap();
        assert_eq!((added.id().as_str(), added.folder.is_dir()), ("claude@work", true));
        assert_eq!(fs::read_dir(&added.folder).unwrap().count(), 0, "the tool itself fills it");
        accounts.choose(&accounts.list(), CLAUDE, "work").unwrap();
        assert_eq!(chosen(&there(&dir), CLAUDE), "claude@work", "also after a new start");
        assert_eq!(chosen(&there(&dir), CODEX), "codex");
        assert_eq!(accounts.choose(&accounts.list(), CLAUDE, "nobody"), Err("noAccount"));
        fs::remove_dir(&added.folder).unwrap();
        assert_eq!(chosen(&there(&dir), CLAUDE), "claude", "its folder is gone");
    }

    #[test]
    fn a_conversation_that_was_moved_stays_with_its_new_account() {
        let dir = tempfile::tempdir().unwrap();
        let mut accounts = there(&dir);
        add(&mut accounts, CLAUDE, "work").unwrap();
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
        add(&mut accounts, CLAUDE, "new").unwrap();
        let out = || Usage { signed_in: Some(false), ..Usage::default() };
        let usages = HashMap::from(["claude", "claude@old", "claude@new"].map(|id| (id.to_string(), out())));
        let shown = |a: &Accounts| a.info(&a.list(), &usages, false).into_iter().map(|i| (i.id, i.chosen)).collect::<Vec<_>>();
        let row = |id: &str, chosen| (id.to_string(), chosen);
        assert_eq!(shown(&accounts), [row("claude", true), row("claude@new", false), row("claude@work", false), row("codex", true)]);
        let asked = accounts.info(&accounts.list(), &usages, true);
        assert!(!asked.iter().any(|i| i.name == "work"), "not before it is certain");
        accounts.rule(CLAUDE, "~/w", Some("old")).unwrap();
        assert!(shown(&accounts).contains(&row("claude@old", false)), "unless a rule names it");
        accounts.rule(CLAUDE, "~/w", None).unwrap();
        accounts.choose(&accounts.list(), CLAUDE, "old").unwrap();
        assert!(shown(&accounts).contains(&row("claude@old", true)), "unless the user has chosen it");
    }

    /// The folders that `cswap run` has made for these, as 1, 2 and so on.
    fn cswap_has(dir: &tempfile::TempDir, emails: &[&str]) {
        for (i, email) in emails.iter().enumerate() {
            let folder = dir.path().join(CSWAP).join(format!("{}-{email}", i + 1));
            fs::create_dir_all(&folder).unwrap();
            fs::write(folder.join(".claude.json"), "{}").unwrap();
        }
    }

    fn signed_in(email: &str, org: &str) -> Usage {
        Usage { signed_in: Some(true), email: email.into(), org: org.into(), ..Usage::default() }
    }

    #[test]
    fn the_accounts_of_cswap_are_there_and_cannot_be_chosen() {
        let dir = tempfile::tempdir().unwrap();
        cswap_has(&dir, &["me_example.com", "me_work.example"]);
        for other in ["x-none/.claude.json", "3-empty/settings.json"] {
            let file = dir.path().join(CSWAP).join(other);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, "{}").unwrap();
        }
        let mut accounts = there(&dir);
        let list = accounts.list();
        assert_eq!(ids(&accounts), ["claude", "claude@cswap-1", "claude@cswap-2", "codex"]);
        assert_eq!(list.iter().filter(|a| a.of_cswap()).map(|a| a.name.as_str()).collect::<Vec<_>>(), ["cswap-1", "cswap-2"]);
        assert_eq!(list[2].variable(), Some(("CLAUDE_CONFIG_DIR", Some(dir.path().join(CSWAP).join("2-me_work.example").as_path()))));
        assert_eq!(accounts.choose(&list, CLAUDE, "cswap-2"), Err("noAccount"));

        // Only the usual one was asked: nobody has the others open. The first one is that same account.
        let usages = HashMap::from([("claude".to_string(), signed_in("me@example.com", "a"))]);
        let shown = |usages: &HashMap<String, Usage>, asks: bool| accounts.info(&list, usages, asks).into_iter().filter(|i| i.tool == CLAUDE).map(|i| (i.id, i.usage.email, i.watched)).collect::<Vec<_>>();
        let usual = ("claude".to_string(), "me@example.com".to_string(), false);
        assert_eq!(shown(&usages, true), [usual, ("claude@cswap-2".into(), "me_work.example".into(), true)]);
        assert_eq!(shown(&HashMap::new(), true).len(), 1, "not before it is known who the usual one is");

        let mut infos = accounts.info(&list, &usages, true);
        see_limits(&mut infos, 0);
        assert_eq!(infos[0].next, None, "nobody is sent to an account that this app does not open");
    }

    #[test]
    fn cswap_says_when_a_sign_in_is_old() {
        for marker in [".1-me_example.com.cswap-stale-credentials", "1-me_example.com/.cswap-stale-credentials"] {
            let dir = tempfile::tempdir().unwrap();
            cswap_has(&dir, &["me_example.com"]);
            let account = there(&dir).list()[1].clone();
            assert!(!account.is_outdated());
            fs::write(dir.path().join(CSWAP).join(marker), "").unwrap();
            assert!(account.is_outdated(), "{marker}");
        }
    }

    #[test]
    fn somebody_who_is_signed_in_twice_is_one_account() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["again", "company"] {
            let folder = dir.path().join(format!(".claude-{name}"));
            fs::create_dir(&folder).unwrap();
            fs::write(folder.join(".claude.json"), "{}").unwrap();
        }
        let mut accounts = there(&dir);
        let me = |org: &str| signed_in("me@example.com", org);
        let usages = HashMap::from([("claude", me("a")), ("claude@again", me("a")), ("claude@company", me("b"))].map(|(id, usage)| (id.to_string(), usage)));
        let shown = |accounts: &Accounts| accounts.info(&accounts.list(), &usages, true).into_iter().filter(|i| i.tool == CLAUDE).map(|i| i.name).collect::<Vec<_>>();
        assert_eq!(shown(&accounts), ["", "company"], "one e-mail can have two plans");
        accounts.rule(CLAUDE, "~/w", Some("again")).unwrap();
        assert_eq!(shown(&accounts), ["", "again", "company"], "what the user has said something about stays in sight");
    }

    #[test]
    fn an_account_can_have_another_name_to_show() {
        let dir = tempfile::tempdir().unwrap();
        cswap_has(&dir, &["me_example.com"]);
        let mut accounts = with_two(&dir);
        let labels = |accounts: &Accounts| accounts.info(&accounts.list(), &HashMap::new(), false).into_iter().filter(|i| !i.label.is_empty()).map(|i| (i.id, i.label)).collect::<Vec<_>>();
        let list = accounts.list();
        accounts.rename(&list, CLAUDE, "work", "  公司\n帳戶 ").unwrap();
        accounts.rename(&list, CLAUDE, "", "Mine").unwrap();
        accounts.rename(&list, CODEX, "work", &"x".repeat(99)).unwrap();
        let now = [("claude".to_string(), "Mine".to_string()), ("claude@work".into(), "公司 帳戶".into()), ("codex@work".into(), format!("{}…", "x".repeat(39)))];
        assert_eq!(labels(&accounts), now, "one line, and not too long for its place");
        assert_eq!(labels(&there(&dir)), now, "it is kept");
        assert_eq!(accounts.list(), list, "the folder and the name that leads to it stay as they are");
        accounts.rename(&list, CLAUDE, "work", " ").unwrap();
        assert_eq!(labels(&accounts).len(), 2, "without one it is called by its name again");
        assert_eq!(accounts.rename(&list, CLAUDE, "nobody", "x"), Err("noAccount"));
    }

    #[test]
    fn an_account_that_was_taken_off_is_gone_with_all_that_was_said_about_it_and_keeps_its_folder() {
        let dir = tempfile::tempdir().unwrap();
        cswap_has(&dir, &["me_example.com"]);
        let mut accounts = with_two(&dir);
        let list = accounts.list();
        let find = |name: &str| list.iter().find(|a| a.tool == CLAUDE && a.name == name).unwrap();
        fs::write(find("work").folder.join(".claude.json"), "its sign-in").unwrap();
        accounts.rule(CLAUDE, "~/w", Some("work")).unwrap();
        accounts.choose(&list, CLAUDE, "work").unwrap();
        accounts.rename(&list, CLAUDE, "work", "Company").unwrap();
        accounts.share(find("work")).unwrap();
        assert!(there(&dir).shares(find("work")) && !accounts.shares(find("home")));

        accounts.forget(find("work")).unwrap();
        for accounts in [&accounts, &there(&dir)] {
            assert_eq!(ids(accounts), ["claude", "claude@home", "claude@cswap-1", "codex", "codex@work"], "although the folder is used");
            assert_eq!((accounts.rules(), accounts.chosen(&accounts.list(), CLAUDE).map(|a| a.name.clone()), accounts.shares(find("work"))), (vec![], Some(String::new()), false));
        }
        assert_eq!(fs::read_to_string(find("work").folder.join(".claude.json")).unwrap(), "its sign-in");
        for not_ours in ["", "cswap-1"] {
            assert_eq!(accounts.forget(find(not_ours)), Err("noAccount"), "{not_ours:?}");
        }

        // Added again, it is the same folder, and what was said about it before does not count.
        assert_eq!(accounts.folders().make(CODEX, "work"), Err("accountThere"), "that one is there");
        let back = add(&mut accounts, CLAUDE, "Work").unwrap();
        assert_eq!((&back.name, &back.folder), (&"work".to_string(), &find("work").folder));
        let info = accounts.info(&accounts.list(), &HashMap::new(), false).into_iter().find(|i| i.id == "claude@work").unwrap();
        assert_eq!((info.label.as_str(), info.chosen, info.shares), ("", false, false));
        // If its folder has gone meanwhile, it is a new one.
        accounts.forget(&back).unwrap();
        fs::remove_dir_all(&back.folder).unwrap();
        assert!(add(&mut accounts, CLAUDE, "work").unwrap().folder.is_dir());
    }

    #[test]
    fn a_file_of_0_4_shares_nothing_and_has_taken_off_nothing() {
        let saved = Saved::read(br#"{"added":["claude@work"],"chosen":{},"moved":[],"rules":[],"labels":{"claude@work":7,"claude":"Mine"},"gone":"x"}"#);
        assert_eq!((saved.added.len(), saved.shares.len(), saved.gone.len()), (1, 0, 0));
        assert_eq!(saved.labels, BTreeMap::from([("claude".to_string(), "Mine".to_string())]), "and what cannot be read is left out by itself");
    }

    /// A browser that is signed in already answers the sign-in of a new account by itself, and with the same person.
    #[test]
    fn an_account_that_has_the_same_sign_in_as_another_one_says_so_and_stays_in_sight() {
        let dir = tempfile::tempdir().unwrap();
        let accounts = with_two(&dir);
        let who = |email: &str, org: &str, plan: &str| Usage { plan: plan.into(), ..signed_in(email, org) };
        let same = |usages: &[(&str, Usage)]| {
            let usages: HashMap<String, Usage> = usages.iter().map(|(id, usage)| (id.to_string(), usage.clone())).collect();
            accounts.info(&accounts.list(), &usages, true).into_iter().map(|i| (i.id, i.same)).collect::<Vec<_>>()
        };
        let row = |id: &str, same: Option<&str>| (id.to_string(), same.map(String::from));
        let me = || who("me@example.com", "a", "max");
        let all = [("claude", me()), ("claude@home", who("me@example.com", "b", "max")), ("claude@work", me()), ("codex", who("me@example.com", "", "plus")), ("codex@work", who("me@example.com", "", "plus"))];
        assert_eq!(same(&all), [row("claude", None), row("claude@home", None), row("claude@work", Some("")), row("codex", None), row("codex@work", Some(""))], "one e-mail can have two plans");
        let other = [("claude", me()), ("claude@home", who("", "", "")), ("claude@work", Usage { signed_in: Some(false), ..me() }), ("codex", who("me@example.com", "", "plus")), ("codex@work", who("me@example.com", "", "pro"))];
        assert!(same(&other).iter().all(|(_, same)| same.is_none()), "somebody else, nobody, and another plan");
    }

    /// Where two accounts share their conversations, the folder does not say with which of them one was last.
    #[test]
    fn a_shared_conversation_stays_with_the_account_that_it_was_last_seen_with() {
        let dir = tempfile::tempdir().unwrap();
        let mut accounts = with_two(&dir);
        let list = accounts.list();
        let [usual, home, work] = [&list[0], &list[1], &list[2]];
        accounts.share(work).unwrap();
        let now = |accounts: &Accounts| accounts.moved_to(&list, CLAUDE, "a-1").map(|a| a.name.clone());
        accounts.seen_with("a-1", usual);
        accounts.seen_with("a-1", home);
        assert_eq!(now(&accounts), None, "these have folders of their own, which say it");
        accounts.seen_with("a-1", work);
        assert_eq!((now(&accounts), now(&there(&dir))), (Some("work".into()), Some("work".into())));
        accounts.seen_with("a-1", usual);
        assert_eq!(now(&there(&dir)), None, "the user has gone on with the usual one in a terminal of their own");
        accounts.moved("b-2", Some("home"));
        accounts.seen_with("b-2", usual);
        assert!(accounts.moved_to(&list, CLAUDE, "b-2").is_some(), "only the user says that of one that shares nothing");
    }

    /// "work" and "home", and the usual one, of both tools. The folders of the rules are made up.
    fn with_two(dir: &tempfile::TempDir) -> Accounts {
        let mut accounts = there(dir);
        for (tool, name) in [(CLAUDE, "work"), (CLAUDE, "home"), (CODEX, "work")] {
            add(&mut accounts, tool, name).unwrap();
        }
        accounts
    }

    fn rule(tool: &str, folder: &Path, name: &str) -> Rule {
        Rule { tool: tool.into(), folder: folder.to_str().unwrap().into(), name: name.into() }
    }

    #[test]
    fn a_rule_counts_for_its_folder_and_all_below_it() {
        let dir = tempfile::tempdir().unwrap();
        let (mut accounts, made_up) = (with_two(&dir), dir.path().join("a"));
        let at = |folder: &str| made_up.join(folder).to_str().unwrap().to_string();
        accounts.rule(CLAUDE, &at("b"), Some("work")).unwrap();
        accounts.rule(CLAUDE, &at("b/c/d"), Some("home")).unwrap();
        accounts.rule(CLAUDE, &at("b/c/d/usual"), Some("")).unwrap();
        accounts.rule(CODEX, &at("e"), Some("work")).unwrap();
        let list = accounts.list();
        let gets = |accounts: &Accounts, tool: &str, folder: &str| accounts.for_folder(&list, tool, Path::new(folder)).map(Account::id);
        for (folder, id) in [("b", Some("claude@work")), ("b/", Some("claude@work")), ("b/c", Some("claude@work")), ("b/c/d", Some("claude@home")), ("b/c/d/x/y", Some("claude@home")), ("b/c/d/usual", Some("claude")), ("bc", None), ("b c", None), ("", None), ("e", None)] {
            assert_eq!(gets(&accounts, CLAUDE, &at(folder)).as_deref(), id, "{folder}");
        }
        assert_eq!((gets(&accounts, CODEX, &at("e/f")).as_deref(), gets(&accounts, CODEX, &at("b"))), (Some("codex@work"), None), "each tool has its own");
        assert_eq!(gets(&accounts, "grok", &at("b")), None);
        // As it was typed, also when that leads back up.
        assert_eq!((gets(&accounts, CLAUDE, &at("b/../bc")), gets(&accounts, CLAUDE, &at("x/../b/./c")).as_deref()), (None, Some("claude@work")));
        assert_eq!((gets(&accounts, CLAUDE, "~/a/b").as_deref(), gets(&accounts, CLAUDE, "a/b")), (Some("claude@work"), None), "home is made whole, and nothing else is guessed");
        assert_eq!(accounts.rule_for(&list, CLAUDE, Path::new(&at("b/c"))).map(|rule| rule.folder.clone()), Some(at("b")), "the page can say which one it is");
        // The rule goes with its account, and then the next longest one counts.
        fs::remove_dir(dir.path().join(".claude-home")).unwrap();
        assert_eq!(accounts.for_folder(&accounts.list(), CLAUDE, Path::new(&at("b/c/d"))).map(Account::id).as_deref(), Some("claude@work"));
    }

    /// What `for_folder` does on each system, with folders that are nowhere.
    #[test]
    fn folders_are_compared_as_the_system_does_it() {
        let (windows, mac, linux) = (Names { any_case: true, backslash: true }, Names { any_case: true, backslash: false }, Names { any_case: false, backslash: false });
        for (names, rule, folder, holds) in [
            (windows, r"C:\Work\Shop", r"c:/work\SHOP/api", true),
            (windows, r"C:\Work\Shop", r"C:\Work\Shopping", false),
            (windows, r"C:\Work", r"D:\Work", false),
            (windows, r"C:\", r"C:\Work", true),
            (windows, r"\\server\share\x", r"\\SERVER\share\x\y", true),
            (mac, "/w/Work", "/w/work/api", true),
            (mac, "/w/ÉTÉ", "/w/été", true),
            (mac, r"/w/a\b", r"/w/a", false),
            (mac, r"/w/a", r"/w/a\b", false),
            (linux, "/w/Work", "/w/work", false),
            (linux, "/w/Work", "/w/Work/api", true),
            (linux, "/", "/w", true),
        ] {
            assert_eq!(names.holds(rule, folder), holds, "{names:?}: {rule} and {folder}");
        }
        assert_eq!((Names::HERE.any_case, Names::HERE.backslash), (!cfg!(target_os = "linux"), cfg!(windows)));
    }

    #[test]
    fn a_folder_has_one_rule_and_all_of_them_are_kept() {
        let dir = tempfile::tempdir().unwrap();
        let mut accounts = with_two(&dir);
        let at = |folder: &str| folder.split('/').fold(dir.path().to_path_buf(), |path, part| path.join(part));
        accounts.rule(CLAUDE, " ~/w/shop/ ", Some("work")).unwrap();
        accounts.rule(CLAUDE, at("w/x/../api").to_str().unwrap(), Some("")).unwrap();
        accounts.rule(CODEX, "~/w/shop", Some("work")).unwrap();
        let all = [rule(CLAUDE, &at("w/api"), ""), rule(CLAUDE, &at("w/shop"), "work"), rule(CODEX, &at("w/shop"), "work")];
        assert_eq!(accounts.rules(), all, "whole, and in an order that stays");
        assert_eq!(there(&dir).rules(), all, "also after a new start");

        accounts.rule(CLAUDE, "~/w/x/../shop", Some("home")).unwrap();
        let all = [all[0].clone(), rule(CLAUDE, &at("w/shop"), "home"), all[2].clone()];
        assert_eq!(there(&dir).rules(), all, "the second one takes the place of the first");
        if Names::HERE.any_case {
            accounts.rule(CLAUDE, "~/W/Shop", Some("home")).unwrap();
            assert_eq!(accounts.rules().len(), 3, "that is the same folder");
        }

        accounts.rule(CLAUDE, "~/w/shop/", None).unwrap();
        accounts.rule(CLAUDE, "~/w", None).unwrap();
        assert_eq!(there(&dir).rules(), [all[0].clone(), all[2].clone()], "and one without a rule is no mistake");

        assert_eq!(accounts.rule("cursor", "~/w", Some("work")), Err("oneAccount"));
        assert_eq!(accounts.rule(CLAUDE, "~/w", Some("../x")), Err("noAccount"));
        for bad in ["", "  ", "w/shop", "~other/w"] {
            assert_eq!(accounts.rule(CLAUDE, bad, Some("work")), Err("noFolder"), "{bad}");
        }
        assert_eq!(accounts.rules().len(), 2);

        // An account that is made anew has nothing of the one that had its name.
        fs::remove_dir(dir.path().join(".codex-work")).unwrap();
        add(&mut accounts, CODEX, "work").unwrap();
        assert_eq!(there(&dir).rules(), [all[0].clone()]);
    }

    /// Somebody can have the folder of an account taken away, and make one of that name later. It may be for someone else.
    #[test]
    fn an_account_that_is_made_anew_has_nothing_of_the_one_before() {
        let dir = tempfile::tempdir().unwrap();
        let mut accounts = with_two(&dir);
        let list = accounts.list();
        for tool in [CLAUDE, CODEX] {
            accounts.choose(&list, tool, "work").unwrap();
            accounts.rule(tool, "~/w", Some("work")).unwrap();
        }
        accounts.moved("a", Some("work"));
        accounts.moved("b", Some("home"));
        let has = |accounts: &Accounts| {
            let chosen = |tool: &str| accounts.chosen(&list, tool).unwrap().id();
            let moved = |id: &str| accounts.moved_to(&list, CLAUDE, id).map(Account::id);
            (chosen(CLAUDE), chosen(CODEX), accounts.rules().len(), moved("a"), moved("b"))
        };
        let id = |id: &str| Some(id.to_string());
        fs::remove_dir(dir.path().join(".codex-work")).unwrap();
        add(&mut accounts, CODEX, "work").unwrap();
        assert_eq!(has(&accounts), ("claude@work".into(), "codex".into(), 1, id("claude@work"), id("claude@home")), "only what was said of that one goes");
        fs::remove_dir(dir.path().join(".claude-work")).unwrap();
        add(&mut accounts, CLAUDE, "work").unwrap();
        assert_eq!(has(&accounts), ("claude".into(), "codex".into(), 0, None, id("claude@home")));
        assert_eq!(has(&there(&dir)), has(&accounts), "in the file too");
    }

    /// The draft cannot be written here, as when the disk is full, or when another program holds the file for a moment.
    #[test]
    fn what_cannot_be_written_has_not_changed() {
        let dir = tempfile::tempdir().unwrap();
        let mut accounts = with_two(&dir);
        let list = accounts.list();
        accounts.rule(CLAUDE, "~/w", Some("work")).unwrap();
        accounts.choose(&list, CLAUDE, "work").unwrap();
        let has = |accounts: &Accounts| (accounts.rules(), accounts.chosen(&list, CLAUDE).map(Account::id), accounts.folders().added);
        let before = has(&accounts);
        fs::create_dir(dir.path().join("data/accounts.json.new")).unwrap();
        for name in ["home", ""] {
            assert_eq!(accounts.rule(CLAUDE, "~/w", Some(name)), Err("failed"));
        }
        assert_eq!(accounts.rule(CLAUDE, "~/x", Some("home")), Err("failed"));
        assert_eq!(accounts.rule(CLAUDE, "~/w", None), Err("failed"), "it would be back after a new start");
        assert_eq!(accounts.choose(&list, CLAUDE, "home"), Err("failed"));
        assert_eq!(add(&mut accounts, CODEX, "lab"), Err("failed"));
        assert_eq!(has(&accounts), before);
        assert_eq!(has(&there(&dir)), before, "and that is what the next start has");
        // A conversation goes on with another account whether that can be written or not. Then it is known until the app ends.
        accounts.moved("a", Some("work"));
        assert_eq!(accounts.moved_to(&list, CLAUDE, "a").map(Account::id).as_deref(), Some("claude@work"));
    }

    /// Another program can hold it for a moment, and nothing that is in it must be lost for that.
    #[test]
    fn a_file_that_cannot_be_read_now_is_not_an_empty_one() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("data/accounts.json");
        let mut before = with_two(&dir);
        let list = before.list();
        before.rule(CLAUDE, "~/w", Some("work")).unwrap();
        before.choose(&list, CLAUDE, "work").unwrap();
        before.moved("a", Some("work"));
        before.moved("b", Some("work"));
        let written = fs::read_to_string(&path).unwrap();

        let again = file::held(&path);
        let mut accounts = there(&dir);
        let unread = Err("accountsUnread");
        assert_eq!((accounts.rule(CLAUDE, "~/x", Some("home")), accounts.rule(CLAUDE, "~/w", None), accounts.choose(&list, CLAUDE, "home")), (unread, unread, unread), "nobody can say what would be lost");
        assert_eq!(add(&mut accounts, CODEX, "lab"), Err("accountsUnread"));
        // What the user does with a conversation meanwhile is so.
        accounts.moved("b", None);
        accounts.moved("c", Some("home"));
        let moved = |accounts: &Accounts| ["a", "b", "c"].map(|id| accounts.moved_to(&list, CLAUDE, id).map(|a| a.name.clone()));
        assert_eq!(moved(&accounts), [None, None, Some("home".into())]);
        again();
        assert_eq!(fs::read_to_string(&path).unwrap(), written);

        accounts.rule(CLAUDE, "~/x", Some("home")).unwrap();
        for accounts in [&accounts, &there(&dir)] {
            assert_eq!((accounts.rules().len(), accounts.chosen(&list, CLAUDE).map(Account::id).as_deref(), accounts.folders().added.len()), (2, Some("claude@work"), 3));
            assert_eq!(moved(accounts), [Some("work".into()), None, Some("home".into())]);
        }
    }

    /// As a newer version writes it, or a hand that has made a mistake.
    #[test]
    fn what_nobody_can_read_is_left_out_by_itself() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["work", "home"] {
            fs::create_dir(dir.path().join(format!(".claude-{name}"))).unwrap();
        }
        let file = dir.path().join("data/accounts.json");
        fs::create_dir(file.parent().unwrap()).unwrap();
        let whole = |folder: &str| if cfg!(windows) { format!("C:{folder}") } else { folder.to_string() };
        let of = |folder: &str, name: &str| serde_json::json!({ "tool": CLAUDE, "folder": whole(folder), "name": name });
        let mut later = of("/w/later", "work");
        later["only"] = serde_json::json!(["a"]);
        let saved = serde_json::json!({
            "added": ["claude@work", 7, "claude@home"], "chosen": { "claude": "work", "codex": ["work"] }, "moved": [["a", "home"], ["b"], "c"],
            "rules": [of("/w/a", "work"), { "tool": CLAUDE, "folder": whole("/w/usual") }, 7, { "tool": CLAUDE, "name": "work" }, { "tool": CLAUDE, "folder": whole("/w/b"), "name": ["work"] }, later],
        });
        fs::write(&file, saved.to_string()).unwrap();
        let accounts = there(&dir);
        let list = accounts.list();
        assert_eq!(ids(&accounts), ["claude", "claude@home", "claude@work", "codex"]);
        assert_eq!(accounts.chosen(&list, CLAUDE).map(Account::id).as_deref(), Some("claude@work"));
        assert_eq!(accounts.moved_to(&list, CLAUDE, "a").map(Account::id).as_deref(), Some("claude@home"));
        let rules: Vec<_> = accounts.rules().into_iter().map(|rule| (rule.folder, rule.name)).collect();
        assert_eq!(rules, [("/w/a", "work"), ("/w/usual", ""), ("/w/later", "work")].map(|(folder, name)| (whole(folder), name.to_string())), "a rule without a name is for the usual account, and one without a folder is none");

        // A damaged one is empty, and stays as it is until something changes.
        for damaged in ["{half", "", "[1]", "null"] {
            fs::write(&file, damaged).unwrap();
            let mut accounts = there(&dir);
            assert_eq!((accounts.rules(), accounts.folders().added), (vec![], vec![]), "{damaged:?}");
            accounts.rule(CLAUDE, "~/w", None).unwrap();
            assert_eq!(fs::read_to_string(&file).unwrap(), damaged);
            accounts.rule(CLAUDE, "~/w", Some("work")).unwrap();
            assert_eq!(there(&dir).rules().len(), 1, "{damaged:?}");
        }
    }

    /// Written by hand. An empty folder has no parts, and so every folder would be below it.
    #[test]
    fn a_rule_of_the_file_counts_only_with_a_whole_path() {
        let dir = tempfile::tempdir().unwrap();
        let shop = dir.path().join("shop");
        let file = dir.path().join("data/accounts.json");
        let mut accounts = with_two(&dir);
        accounts.rule(CLAUDE, shop.to_str().unwrap(), Some("home")).unwrap();
        let mut saved: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
        for folder in ["", "w/shop", "~/w"] {
            saved["rules"].as_array_mut().unwrap().insert(0, serde_json::json!({ "tool": CLAUDE, "folder": folder, "name": "work" }));
        }
        fs::write(&file, saved.to_string()).unwrap();
        let accounts = there(&dir);
        let gets = |folder: &Path| accounts.for_folder(&accounts.list(), CLAUDE, folder).map(Account::id);
        assert_eq!((gets(dir.path()), gets(&shop).as_deref()), (None, Some("claude@home")));
        assert_eq!(accounts.rules(), [rule(CLAUDE, &shop, "home")]);
    }

    #[test]
    fn the_file_of_0_3_has_no_rules_and_loses_nothing() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["work", "home"] {
            fs::create_dir(dir.path().join(format!(".claude-{name}"))).unwrap();
        }
        let file = dir.path().join("data/accounts.json");
        let before = r#"{"added":["claude@work","claude@home"],"chosen":{"claude":"work"},"moved":[["a","home"]]}"#;
        fs::create_dir(file.parent().unwrap()).unwrap();
        fs::write(&file, before).unwrap();
        let mut accounts = there(&dir);
        let list = accounts.list();
        assert_eq!(ids(&accounts), ["claude", "claude@home", "claude@work", "codex"]);
        assert_eq!(accounts.chosen(&list, CLAUDE).map(Account::id).as_deref(), Some("claude@work"));
        assert_eq!(accounts.moved_to(&list, CLAUDE, "a").map(Account::id).as_deref(), Some("claude@home"));
        assert_eq!((accounts.rules(), accounts.for_folder(&list, CLAUDE, dir.path())), (vec![], None));
        assert_eq!(fs::read_to_string(&file).unwrap(), before, "and it is not written until something changes");
        accounts.rule(CLAUDE, "~/w", Some("home")).unwrap();
        let after = there(&dir);
        assert_eq!((after.rules().len(), ids(&after), after.chosen(&list, CLAUDE).map(Account::id).as_deref()), (1, ids(&accounts), Some("claude@work")));
        assert_eq!(after.moved_to(&list, CLAUDE, "a").map(Account::id).as_deref(), Some("claude@home"));
    }

    const NOW: i64 = 1_800_000_000_000;
    /// In seconds, as the tools say it.
    const LATER: i64 = NOW / 1000 + 3600;
    const BEFORE: i64 = NOW / 1000 - 60;

    fn limit(models: &str, percent: f64, resets_at: Option<i64>) -> Limit {
        Limit { models: models.into(), minutes: 300, percent, resets_at }
    }

    /// Read so many minutes ago.
    fn read(minutes: i64, limits: &[Limit]) -> Usage {
        Usage { signed_in: Some(true), limits: limits.to_vec(), at: Some(NOW - minutes * 60_000), ..Usage::default() }
    }

    #[test]
    fn an_account_is_full_until_its_limit_starts_again() {
        let full = |minutes: i64, limits: &[Limit]| full_until(&read(minutes, limits), NOW);
        assert_eq!(full(600, &[limit("", 98.0, Some(LATER))]), Some(Some(LATER)), "however long ago that was read");
        assert_eq!(full(0, &[limit("", 98.0, Some(BEFORE))]), None, "it has started again");
        assert_eq!((full(30, &[limit("", 98.0, None)]), full(31, &[limit("", 98.0, None)])), (Some(None), None), "nobody knows how long that holds");
        assert_eq!(full_until(&Usage { at: None, ..read(0, &[limit("", 99.0, None)]) }, NOW), None, "nor when it was read");
        assert_eq!((full(0, &[limit("", 50.0, Some(LATER))]), full(0, &[limit("", 97.9, None)]), full(0, &[])), (None, None, None));
        // One of its limits is enough, and it is free again when none of them is full.
        assert_eq!(full(0, &[limit("", 100.0, Some(LATER)), limit("", 5.0, Some(LATER + 9))]), Some(Some(LATER)));
        assert_eq!(full(0, &[limit("", 100.0, Some(LATER)), limit("", 98.0, Some(LATER + 9))]), Some(Some(LATER + 9)));
        assert_eq!(full(0, &[limit("", 100.0, Some(LATER)), limit("", 98.0, None)]), Some(None));
        // A plan with limits of their own for some models goes on with the others.
        assert_eq!(full(0, &[limit("a", 100.0, Some(LATER)), limit("b", 5.0, Some(LATER))]), None);
        assert_eq!(full(0, &[limit("a", 100.0, Some(LATER)), limit("b", 100.0, Some(LATER + 9))]), Some(Some(LATER)), "until there is room for one of them");
        assert_eq!(full(0, &[limit("a", 100.0, Some(LATER)), limit("b", 100.0, Some(BEFORE))]), None, "that one has room again");
        // One for all of them decides alone.
        assert_eq!(full(0, &[limit("", 100.0, Some(LATER)), limit("a", 5.0, Some(LATER))]), Some(Some(LATER)));
        assert_eq!(full(0, &[limit("", 100.0, Some(LATER)), limit("a", 100.0, Some(LATER + 9))]), Some(Some(LATER)), "then the other models have room");
        assert_eq!(full(0, &[limit("", 5.0, Some(LATER)), limit("a", 100.0, Some(LATER))]), None);
    }

    #[test]
    fn the_user_is_told_before_an_account_is_full_if_another_one_has_room() {
        let info = |name: &str, percent: f64| AccountInfo { id: id(CLAUDE, name), tool: CLAUDE, name: name.into(), usage: read(0, &[limit("", percent, Some(LATER)), limit("", 20.0, Some(LATER + 9))]), ..AccountInfo::default() };
        let seen = |usual: f64, work: f64| {
            let mut infos = [info("", usual), info("work", work)];
            see_limits(&mut infos, NOW);
            let [usual, _] = infos;
            (usual.near, usual.full, usual.next)
        };
        let (near, work) = (|percent| Some(Near { percent, until: Some(LATER) }), || Some("work".to_string()));
        assert_eq!(seen(89.9, 5.0), (None, false, work()));
        assert_eq!(seen(90.0, 5.0), (near(90.0), false, work()));
        assert_eq!(seen(97.9, 89.9), (near(97.9), false, work()));
        assert_eq!(seen(95.0, 90.0), (near(95.0), false, None), "nobody is sent from one that is nearly full to another");
        assert_eq!(seen(98.0, 90.0), (None, true, work()), "one that is full can go on with any that is not");
        let mut one = [AccountInfo { usage: read(0, &[limit("", 91.0, None), limit("a", 99.0, Some(LATER))]), ..info("", 0.0) }];
        see_limits(&mut one, NOW);
        assert_eq!(one[0].near, Some(Near { percent: 91.0, until: None }), "the limit for every model is the one that counts");
    }

    #[test]
    fn the_roomiest_of_the_other_accounts() {
        let info = |tool: &'static str, name: &str, usage: Usage| AccountInfo { id: id(tool, name), tool, name: name.into(), usage, ..AccountInfo::default() };
        let used = |percent: f64| read(0, &[limit("", 1.0, Some(LATER)), limit("", percent, Some(LATER))]);
        let out = Usage { signed_in: Some(false), ..Usage::default() };
        let mut infos = vec![info(CLAUDE, "", used(99.0)), info(CLAUDE, "a", used(60.0)), info(CLAUDE, "b", used(40.0)), info(CLAUDE, "c", used(40.0)), info(CLAUDE, "full", used(98.0)), info(CLAUDE, "out", out.clone()), info(CODEX, "", used(98.0))];
        let next = |infos: &[AccountInfo], tool: &str, not: &str| roomiest(infos, tool, not, NOW).map(|i| i.name.clone());
        assert_eq!(next(&infos, CLAUDE, "").as_deref(), Some("b"), "the first of two that are the same");
        assert_eq!(next(&infos, CLAUDE, "b").as_deref(), Some("c"), "never the one that it is for");
        assert_eq!((next(&infos, CODEX, ""), next(&infos, "cursor", "")), (None, None), "there is no other one");
        // What is not known, or does not say when it starts again, counts as nothing.
        infos.push(info(CLAUDE, "old", read(0, &[limit("", 90.0, None), limit("", 97.0, Some(BEFORE))])));
        infos.push(info(CLAUDE, "new", Usage::default()));
        assert_eq!(next(&infos, CLAUDE, "").as_deref(), Some("old"));
        assert_eq!(next(&infos, CLAUDE, "old").as_deref(), Some("new"));

        see_limits(&mut infos, NOW);
        let seen = |name: &str| infos.iter().find(|i| i.tool == CLAUDE && i.name == name).map(|i| (i.full, i.until, i.next.as_deref())).unwrap();
        assert_eq!((seen(""), seen("a"), seen("old")), ((true, Some(LATER), Some("old")), (false, None, Some("old")), (false, None, Some("new"))));
        assert_eq!((infos[6].full, &infos[6].next), (true, &None));
        // The usual account has no name, and can be the next one too.
        let mut two = vec![info(CODEX, "", Usage::default()), info(CODEX, "work", used(98.0))];
        see_limits(&mut two, NOW);
        assert_eq!((two[1].next.as_deref(), &two[0].next), (Some(""), &None));
    }

    #[test]
    fn a_name_cannot_lead_to_another_folder() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join(".claude-mem")).unwrap();
        let mut accounts = there(&dir);
        for bad in ["", "  ", "../x", "a/b", r"a\b", "a b", "-x", "é", "a.b", &"x".repeat(25)] {
            assert_eq!(add(&mut accounts, CLAUDE, bad), Err("accountName"), "{bad}");
        }
        assert_eq!(add(&mut accounts, CLAUDE, "mem"), Err("accountThere"), "it belongs to some other program");
        add(&mut accounts, CLAUDE, "work").unwrap();
        assert_eq!(add(&mut accounts, CLAUDE, "Work"), Err("accountThere"));
        assert_eq!(add(&mut accounts, "cursor", "work"), Err("oneAccount"));
    }
}
