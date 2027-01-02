//! The accounts of the tools, and how much of their plans is used. What this app does with
//! accounts, and what it never does, is in `bellboard_core::accounts`.

use crate::{lock, now_ms, Hub};
use bellboard_core::accounts::{can_have_several, id, Account, Accounts, Folders, Rule};
use bellboard_core::claude::session_settings;
use bellboard_core::project::typed_folder;
use bellboard_core::setup;
use bellboard_core::status_line;
use bellboard_core::tools::{by_id, ANTIGRAVITY, CLAUDE, CODEX, IS_READ};
use bellboard_core::types::{AccountInfo, Lamp, Session, Snapshot};
use bellboard_core::usage::{ask_antigravity, ask_claude, ask_codex, Question, Said, Usage};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager, Runtime, State};

/// The pauses are counted in these.
const MINUTE: Duration = Duration::from_millis(if cfg!(test) { 100 } else { 60_000 });
/// How often it is looked whether there is something to ask.
const LOOK_AGAIN: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 10 });
/// For so long Claude Code is waited for. If it takes longer to say who is signed in, its answer is taken at one of the
/// next looks, whenever that is: it is never ended.
const ANSWERS_AT_ONCE: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 5 });
/// For so long the page waits for the answers after "Look again".
const ANSWERS_WITHIN: Duration = Duration::from_secs(60);

/// For so long an account is left alone after its last answer. A question starts a whole program, and it asks its maker:
/// the one about the use of Claude Code takes 1.7 s of a processor and 200 MB (measured 2027-01-01). So an account is
/// asked often only while somebody can see its number (`seen`) and an agent has worked with it since (`worked`). It is
/// never left out for good: use can come from a phone or from another computer too.
fn pause(seen: bool, worked: bool) -> Duration {
    MINUTE * match (seen, worked) {
        (true, true) => 10,
        (true, false) | (false, true) => 30,
        (false, false) => 60,
    }
}

/// How often the user has wanted all accounts asked, and up to which of these that is done.
#[derive(Default)]
pub struct Again(Mutex<(u64, u64)>, Condvar);

impl Again {
    /// Has them asked soon, and says which wish that was.
    pub fn want(&self) -> u64 {
        let mut state = lock(&self.0);
        state.0 += 1;
        self.1.notify_all();
        state.0
    }

    /// Waits until they were asked, or until it takes too long.
    fn ask(&self) {
        let mine = self.want();
        drop(self.1.wait_timeout_while(lock(&self.0), ANSWERS_WITHIN, |(_, done)| *done < mine));
    }

    /// Until the user wants that, or until it is time to look.
    fn wait(&self) {
        drop(self.1.wait_timeout_while(lock(&self.0), LOOK_AGAIN, |(wanted, done)| wanted == done));
    }

    /// How often that was wanted, and up to which of these it is done.
    pub fn now(&self) -> (u64, u64) {
        *lock(&self.0)
    }

    fn done(&self, up_to: u64) {
        lock(&self.0).1 = up_to;
        self.1.notify_all();
    }
}

/// Two can look at the same thing at once, and the one that began first can end last. What it has seen is older then, and
/// must not take the place of what the other one has seen.
#[derive(Default)]
pub struct Looks {
    begun: u64,
    /// The newest one that has ended.
    ended: u64,
}

impl Looks {
    /// The number of a look that begins now.
    pub fn begins(&mut self) -> u64 {
        self.begun += 1;
        self.begun
    }

    /// This one has ended. Says whether it is newer than all that have ended before.
    pub fn ends(&mut self, look: u64) -> bool {
        let newer = look > self.ended;
        self.ended = self.ended.max(look);
        newer
    }
}

/// When the accounts were asked.
#[derive(Default)]
struct Asked {
    /// Each for itself, by its id.
    last: HashMap<String, LastAsked>,
    /// Those with an agent that has worked since they were asked, and when that was last looked at.
    worked: HashSet<String>,
    looked: i64,
    /// Those of Claude Code that were asked and have not ended yet. There is one for an account at most, and it is kept until it has
    /// ended, whatever else happens.
    open: HashMap<String, Open>,
}

struct Open {
    /// As it was when it was asked.
    account: Account,
    early: bool,
    question: Box<Question>,
}

impl Asked {
    /// Takes out those that have ended by now.
    fn ended(&mut self) -> Vec<(Account, bool, Said)> {
        let mut ended = vec![];
        self.open.retain(|_, one| match one.question.ended() {
            Some(said) => {
                ended.push((one.account.clone(), one.early, said));
                false
            }
            None => true,
        });
        ended
    }
}

struct LastAsked {
    /// When it had answered, and the same in milliseconds since 1970.
    since: Instant,
    at: i64,
    /// It was asked before its time, because its status line said that somebody is signed in.
    early: bool,
}

/// Nothing while an account has its pause. When it is to be asked now: whether that is before its time.
/// `known`: what it has said, and `last`: when. A new account has said nothing yet, and nor has one that has another
/// folder now. `noted`: when an agent of Claude Code has last written limits down for it. After it was signed out this means that
/// somebody has signed in, so it is asked again, but only once before the pause is over, whatever it says then.
fn is_due(known: Option<&Usage>, last: Option<&LastAsked>, pause: Duration, now: Instant, noted: impl FnOnce() -> Option<i64>) -> Option<bool> {
    let (Some(known), Some(last)) = (known, last) else { return Some(false) };
    if now.duration_since(last.since) >= pause {
        return Some(false);
    }
    (known.signed_in == Some(false) && !last.early && noted().is_some_and(|at| at > last.at)).then_some(true)
}

impl Hub {
    /// Sees which account folders there are now.
    pub fn find_accounts(&self) {
        self.find_accounts_with(Folders::list);
    }

    /// `look` is `Folders::list`, except in a test: that has one that it can hold, as a disk does that does not answer.
    /// Nothing is locked meanwhile.
    pub fn find_accounts_with(&self, look: impl FnOnce(&Folders) -> Vec<Account>) {
        let (mine, folders) = {
            let mut accounts = lock(&self.accounts);
            accounts.look_again();
            // Together: a newer look knows of every account that was added before an older one began.
            let mine = lock(&self.found).begins();
            (mine, accounts.folders())
        };
        let list = look(&folders);
        let mut found = lock(&self.found);
        if !found.ends(mine) {
            return;
        }
        let before = std::mem::replace(&mut *lock(&self.shared), list.clone());
        drop(found);
        // What a tool has said counts for that folder only, and now it can be another one.
        lock(&self.usages).retain(|id, _| before.iter().filter(|a| a.id() == *id).all(|a| list.contains(a)));
    }

    pub fn account(&self, tool: &str, name: &str) -> Result<Account, &'static str> {
        if let Some(account) = lock(&self.shared).iter().find(|a| a.tool == tool && a.name == name) {
            return Ok(account.clone());
        }
        // Of most tools there is only the usual one, and nothing to know about it.
        let tool = by_id(tool).ok_or("notInstalled")?.id;
        if name.is_empty() {
            return Ok(Account { tool, name: String::new(), folder: PathBuf::new(), told: false });
        }
        // One that was only added is known to the file alone.
        Err(if can_have_several(tool) && !lock(&self.accounts).is_known() { "accountsUnread" } else { "noAccount" })
    }

    /// The account that a conversation from before goes on with when the user names none: the one that they have moved it
    /// to, or else the one that keeps it. `s` is from the app's own list, which has only the second. Where it was moved to is
    /// looked up now. Only one of Claude Code can have been moved.
    pub fn account_before(&self, s: &Session) -> Result<String, &'static str> {
        let list = lock(&self.shared).clone();
        let accounts = lock(&self.accounts);
        if s.tool == CLAUDE && !accounts.is_known() {
            return Err("accountsUnread");
        }
        let moved = s.session_id.as_deref().and_then(|id| accounts.moved_to(&list, s.tool, id));
        Ok(moved.map_or(&s.account, |account| &account.name).clone())
    }

    /// Does this with the accounts. When that was the first to read their file, the folders are looked at again: an account
    /// that was only added is not among those that were found before.
    pub fn with_accounts<T>(&self, act: impl FnOnce(&mut Accounts) -> T) -> T {
        let mut accounts = lock(&self.accounts);
        let before = accounts.is_known();
        let done = act(&mut accounts);
        let learnt = accounts.is_known() && !before;
        drop(accounts);
        if learnt {
            self.find_accounts();
        }
        done
    }

    /// One that this app may open: see `Account::of_cswap`.
    pub fn account_to_open(&self, tool: &str, name: &str) -> Result<Account, &'static str> {
        self.account(tool, name).and_then(|account| if account.of_cswap() { Err("noAccount") } else { Ok(account) })
    }

    /// For a new agent in this folder: the named one, or that of the folder's rule, or the one that the user has chosen
    /// for this tool. Whether one of them is full does not matter here: only the user goes on with another one. While
    /// nobody knows the rules only a named one is certain, and no other is taken in its place.
    pub fn account_for(&self, tool: &str, name: Option<&str>, folder: &Path) -> Result<Account, &'static str> {
        if let Some(name) = name {
            return self.account_to_open(tool, name);
        }
        let list = lock(&self.shared).clone();
        let account = {
            let accounts = lock(&self.accounts);
            if can_have_several(tool) && !accounts.is_known() {
                return Err("accountsUnread");
            }
            accounts.for_folder(&list, tool, folder).or_else(|| accounts.chosen(&list, tool)).cloned()
        };
        account.map_or_else(|| self.account(tool, ""), Ok)
    }

    /// The rules whose account is there.
    pub fn rules(&self) -> Vec<Rule> {
        let list = lock(&self.shared).clone();
        let mut rules = lock(&self.accounts).rules();
        rules.retain(|rule| list.iter().any(|a| rule.is_for(a.tool, &a.name)));
        rules
    }

    pub fn account_info(&self) -> Vec<AccountInfo> {
        let asks = lock(&self.settings).get().usage;
        let (list, usages) = (lock(&self.shared).clone(), lock(&self.usages).clone());
        let mut info = lock(&self.accounts).info(&list, &usages, asks);
        if let Some(usage) = usages.get(ANTIGRAVITY) {
            info.push(AccountInfo { id: ANTIGRAVITY.into(), tool: ANTIGRAVITY, chosen: true, usage: usage.clone(), ..AccountInfo::default() });
        }
        info.retain(|i| self.is_installed(i.tool));
        for i in info.iter_mut().filter(|i| i.tool == CLAUDE && i.usage.signed_in != Some(false)) {
            if let Some((at, limits)) = status_line::read(&self.notes(&i.name)) {
                i.usage = std::mem::take(&mut i.usage).with_newer(at, limits);
            }
        }
        info
    }

    fn is_installed(&self, tool: &str) -> bool {
        lock(&self.tools).iter().any(|t| t.id == tool && t.installed)
    }

    /// Where the status line of an account writes the limits down.
    fn notes(&self, name: &str) -> PathBuf {
        let file = if name.is_empty() { "claude.json".into() } else { format!("claude-{name}.json") };
        self.scratch.with_file_name("usage").join(file)
    }

    /// The `--settings` for a Claude Code that is started here. Without this file it still runs;
    /// its questions are then answered in its terminal, and nothing is known about its limits.
    pub fn claude_settings(&self, account: &Account, folder: &Path) -> Option<PathBuf> {
        let notes = self.notes(&account.name);
        let line = std::env::current_exe().ok().and_then(|program| status_line::setting(&program, &notes, &account.folder.join("settings.json"), folder));
        let name = if line.is_some() { format!("claude-session-{}", notes.file_name()?.to_str()?) } else { "claude-session.json".into() };
        let (file, text) = (self.scratch.with_file_name(name), session_settings(line));
        // Two agents can begin at once. What the one has written the other must not write again while a program reads it.
        static WRITES: Mutex<()> = Mutex::new(());
        let _mine = lock(&WRITES);
        if !std::fs::read_to_string(&file).is_ok_and(|there| there == text) {
            std::fs::create_dir_all(file.parent()?).ok()?;
            std::fs::write(&file, text).ok()?;
        }
        Some(file)
    }

    /// Before something starts with this account: if it has the setup of the usual one, what the user has made since is linked
    /// too. Says what stays its own, and where the servers of the usual one are, for a Claude Code that is started here.
    pub fn prepare(&self, account: &Account) -> (Vec<&'static str>, Option<PathBuf>) {
        let Some(usual) = self.account(account.tool, "").ok().filter(|_| lock(&self.accounts).shares(account)) else { return (vec![], None) };
        (setup::share(&usual, account), setup::servers(&self.home, &usual))
    }

    /// Keeps with which account each conversation runs now: see `Accounts::seen_with`.
    pub fn note_accounts(&self, board: &Snapshot) {
        let list = lock(&self.shared).clone();
        let mut accounts = lock(&self.accounts);
        for s in board.groups.iter().flat_map(|g| &g.sessions).filter(|s| s.tool == CLAUDE && (s.pid.is_some() || s.job.is_some())) {
            let account = list.iter().find(|a| a.tool == s.tool && a.name == s.account && !a.of_cswap());
            if let (Some(id), Some(account)) = (&s.session_id, account) {
                accounts.seen_with(id, account);
            }
        }
    }

    /// Whether an agent runs with this account, wherever that is. `jobs`: also one in the background, which needs no program.
    fn runs_with(&self, account: &Account, jobs: bool) -> bool {
        let works = |s: &Session| (s.pid.is_some() || jobs && s.job.is_some()) && s.tool == account.tool && s.account == account.name;
        lock(&self.latest).0.iter().flat_map(|s| &s.groups).flat_map(|g| &g.sessions).any(works)
    }

    /// Someone may be signing in to this account now, in a terminal of this window.
    fn is_open_here(&self, account: &Account) -> bool {
        let latest = lock(&self.latest);
        let mut sessions = latest.0.iter().flat_map(|s| &s.groups).flat_map(|g| &g.sessions);
        sessions.any(|s| s.terminal.is_some() && s.tool == account.tool && s.account == account.name)
    }

    /// Whether it can be asked now. One of cswap only while an agent of the user works with its sign-in.
    fn can_be_asked(&self, account: &Account) -> bool {
        IS_READ.contains(&account.tool) && (!account.of_cswap() || (self.runs_with(account, false) && !account.is_outdated()))
    }

    /// What came of asking this account of Claude Code. With an answer its pause begins, however late that comes.
    fn has_said(&self, asked: &mut Asked, account: &Account, early: bool, said: Said) {
        let id = account.id();
        let mut usages = lock(&self.usages);
        // What it said before stands, with its time.
        let usage = usages.entry(id.clone()).or_default();
        (usage.unanswered, usage.too_old) = (false, usage.too_old && matches!(said, Said::Nothing));
        match said {
            Said::NotYet(question) => {
                usage.unanswered = true;
                asked.open.insert(id, Open { account: account.clone(), early, question });
                return;
            }
            Said::Known(mut said) => {
                if !said.limits.is_empty() {
                    said.at = Some(now_ms());
                } else if said.signed_in == Some(true) && said.email == usage.email {
                    // Its maker has not said how much is used, as when it was asked too often. The last numbers stand.
                    (said.limits, said.at) = (std::mem::take(&mut usage.limits), usage.at);
                }
                *usage = said;
            }
            Said::Nothing => {}
        }
        let (email, at, limits) = (usage.email.clone(), usage.at, usage.limits.clone());
        drop(usages);
        asked.last.insert(id, LastAsked { since: Instant::now(), at: now_ms(), early });
        let notes = self.notes(&account.name);
        if !email.is_empty() {
            status_line::signed_in(&notes, &email);
        }
        if let Some(at) = at.filter(|at| status_line::read(&notes).is_none_or(|(before, _)| before < *at)) {
            status_line::keep(&notes, at, &limits);
        }
    }

    /// Notes whose agents work, or have done so since the last look: a short answer can begin and end between two.
    fn note_who_works(&self, asked: &mut Asked) {
        let (before, now) = (asked.looked, now_ms());
        let works = |s: &&Session| s.lamp() == Lamp::Working || s.since.is_some_and(|at| at >= before);
        let latest = lock(&self.latest);
        asked.worked.extend(latest.0.iter().flat_map(|s| &s.groups).flat_map(|g| &g.sessions).filter(works).map(|s| id(s.tool, &s.account)));
        asked.looked = now;
    }

    /// The accounts whose numbers somebody can see now: in the window, or beside the icon. One that is listed under
    /// another name is not among them.
    fn on_the_screen(&self) -> HashSet<String> {
        let shown = self.seen.load(Ordering::SeqCst) || lock(&self.settings).get().bar_usage;
        if shown { self.account_info().into_iter().map(|i| i.id).collect() } else { HashSet::new() }
    }

    /// `again`: the user wants to know it now.
    fn ask_usage(&self, asked: &mut Asked, again: bool) {
        let programs = self.programs();
        let mut accounts = lock(&self.shared).clone();
        // What was asked about another folder than the account has now says nothing about it.
        for (account, early, said) in asked.ended().into_iter().filter(|(account, ..)| accounts.contains(account)) {
            self.has_said(asked, &account, early, said);
        }
        accounts.extend(self.account(ANTIGRAVITY, ""));
        self.note_who_works(asked);
        let seen = self.on_the_screen();
        for account in accounts.into_iter().filter(|account| self.can_be_asked(account)) {
            if asked.open.contains_key(&account.id()) {
                lock(&self.usages).entry(account.id()).or_default().unanswered = true;
                continue;
            }
            let (id, known) = (account.id(), lock(&self.usages).get(&account.id()).cloned());
            let noted = || Some(status_line::read(&self.notes(&account.name)).filter(|_| account.tool == CLAUDE)?.0);
            let signs_in = || account.tool == CODEX && known.as_ref().is_some_and(|u| u.signed_in == Some(false)) && self.is_open_here(&account);
            let pause = pause(seen.contains(&id), asked.worked.contains(&id));
            let due = if again || signs_in() { Some(false) } else { is_due(known.as_ref(), asked.last.get(&id), pause, Instant::now(), noted) };
            let (Some(early), Some(program)) = (due, self.program(account.tool)) else { continue };
            // Who still works is noted again at the next look.
            asked.worked.remove(&id);
            let usage = match account.tool {
                CLAUDE => {
                    let said = ask_claude(&program, &programs, &self.home, &account, &self.scratch.with_file_name("usage"), ANSWERS_AT_ONCE);
                    self.has_said(asked, &account, early, said);
                    continue;
                }
                CODEX => ask_codex(&program, &programs, &self.home, &account, now_ms()),
                _ => ask_antigravity(&program, &programs, &self.home, now_ms()),
            };
            let mut usages = lock(&self.usages);
            match usage {
                Some(usage) => drop(usages.insert(account.id(), usage)),
                // What it said before stands, with its time.
                None => drop(usages.entry(account.id()).or_default()),
            }
            drop(usages);
            asked.last.insert(id, LastAsked { since: Instant::now(), at: now_ms(), early });
        }
    }
}

pub fn watch<R: Runtime>(app: AppHandle<R>) {
    let hub = app.state::<Hub>();
    let mut asked = Asked::default();
    loop {
        let (wanted, done) = hub.again.now();
        if lock(&hub.settings).get().usage {
            hub.ask_usage(&mut asked, wanted > done);
        } else {
            asked = Asked { open: asked.open, ..Asked::default() };
            asked.ended(); // nobody wants to know what they say
            lock(&hub.usages).clear();
        }
        if wanted > done {
            hub.refresh_now();
            hub.again.done(wanted);
        }
        hub.again.wait();
    }
}

/// The user wants to know now who is signed in and how much is used. No pause holds that back, but a Claude Code that is
/// too old is not asked for this either.
#[tauri::command(async)]
pub fn ask_accounts(hub: State<Hub>) {
    hub.find_accounts();
    hub.again.ask();
}

/// New agents of this tool use this account from now on, where no rule says something else. Agents that run stay as
/// they are.
#[tauri::command(async)]
pub fn choose_account(hub: State<Hub>, tool: &str, name: &str) -> Result<(), &'static str> {
    let list = lock(&hub.shared).clone();
    hub.with_accounts(|accounts| accounts.choose(&list, tool, name))?;
    hub.refresh_now();
    Ok(())
}

/// Makes room for another account. The user signs in on the tool's own screen, once it is open. `share`: with the setup of
/// the usual one.
#[tauri::command(async)]
pub fn add_account(hub: State<Hub>, tool: &str, name: &str, share: Option<bool>) -> Result<String, &'static str> {
    let folders = lock(&hub.accounts).folders();
    let account = folders.make(tool, name)?;
    if let Err(why) = lock(&hub.accounts).added(&account) {
        // It has just been made, and only an empty one goes this way. Left there, it would be in the way of the next try.
        let _ = std::fs::remove_dir(&account.folder);
        return Err(why);
    }
    if share == Some(true) {
        lock(&hub.accounts).share(&account)?;
        hub.prepare(&account);
    }
    hub.find_accounts();
    hub.refresh_now();
    Ok(account.name)
}

/// This one has the setup of the usual one from now on. The answer is what it has of its own, which stays like that.
#[tauri::command(async)]
pub fn share_account(hub: State<Hub>, tool: &str, name: &str) -> Result<Vec<&'static str>, &'static str> {
    let account = hub.account_to_open(tool, name)?;
    if name.is_empty() || !setup::can_share(tool) {
        return Err("noAccount");
    }
    hub.with_accounts(|accounts| accounts.share(&account))?;
    let own = hub.prepare(&account).0;
    hub.refresh_now();
    Ok(own)
}

/// What the user calls it. Its folder and the name that leads to it stay.
#[tauri::command(async)]
pub fn rename_account(hub: State<Hub>, tool: &str, name: &str, label: &str) -> Result<(), &'static str> {
    let list = lock(&hub.shared).clone();
    hub.with_accounts(|accounts| accounts.rename(&list, tool, name, label))?;
    hub.refresh_now();
    Ok(())
}

/// Takes it off the list. Its folder stays, with the sign-in and the conversations in it. Not while something runs with it:
/// the board would not know any more whose that is.
#[tauri::command(async)]
pub fn forget_account(hub: State<Hub>, tool: &str, name: &str) -> Result<(), &'static str> {
    let account = hub.account_to_open(tool, name)?;
    let here = lock(&hub.terminals).open.values().any(|open| open.terminal.account.as_deref() == Some(name) && (open.tool == tool || open.terminal.plain.is_some()));
    if here || hub.runs_with(&account, true) {
        return Err("accountBusy");
    }
    hub.with_accounts(|accounts| accounts.forget(&account))?;
    hub.find_accounts();
    lock(&hub.usages).remove(&account.id());
    hub.refresh_now();
    Ok(())
}

/// In this folder and below, new agents of this tool use this account from now on. The folder has to be there when the
/// user says so: a rule for a folder that was typed wrong would do nothing, and nobody would know.
#[tauri::command(async)]
pub fn rule_put(hub: State<Hub>, tool: &str, folder: &str, name: &str) -> Result<(), &'static str> {
    hub.folder(folder)?;
    hub.account_to_open(tool, name)?;
    hub.with_accounts(|accounts| accounts.rule(tool, folder, Some(name)))?;
    hub.refresh_now();
    Ok(())
}

#[tauri::command(async)]
pub fn rule_remove(hub: State<Hub>, tool: &str, folder: &str) -> Result<(), &'static str> {
    hub.with_accounts(|accounts| accounts.rule(tool, folder, None))?;
    hub.refresh_now();
    Ok(())
}

/// The rule that a new agent of this tool gets its account from in this folder, as it was typed. From memory alone and
/// not from the disk, so the page can ask this while the user types.
#[tauri::command(async)]
pub fn rule_for(hub: State<Hub>, tool: &str, folder: &str) -> Option<Rule> {
    let list = lock(&hub.shared).clone();
    let accounts = lock(&hub.accounts);
    accounts.rule_for(&list, tool, &typed_folder(&hub.home, folder)).cloned()
}

/// Whether this key, such as "claude@work:id" or "past:claude:id", is of this conversation.
pub fn is_conversation(key: &str, tool: &str, conversation: &str) -> bool {
    let key = key.strip_prefix("past:").unwrap_or(key);
    key.split_once(':').is_some_and(|(account, rest)| rest == conversation && (account == tool || account.strip_prefix(tool).is_some_and(|name| name.starts_with('@'))))
}

/// A choice in the icon's menu: "claude@work".
pub fn choose_from_menu(hub: &Hub, chosen: &str) -> Result<(), &'static str> {
    let list = lock(&hub.shared).clone();
    let account = list.iter().find(|a| id(a.tool, &a.name) == chosen).ok_or("noAccount")?;
    hub.with_accounts(|accounts| accounts.choose(&list, account.tool, &account.name))?;
    hub.refresh_now();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_account_that_nobody_works_with_or_sees_has_a_longer_pause() {
        let minutes = |seen, worked| (pause(seen, worked).as_millis() / MINUTE.as_millis()) as u32;
        assert_eq!([minutes(true, true), minutes(true, false), minutes(false, true), minutes(false, false)], [10, 30, 30, 60]);
    }

    #[test]
    fn an_account_is_asked_after_its_pause_or_once_somebody_has_signed_in() {
        let (since, pause) = (Instant::now(), pause(true, true));
        let says = |signed_in: Option<bool>| Usage { signed_in, ..Usage::default() };
        let due = |known: Option<Usage>, early: bool, after: Duration, noted: Option<i64>| is_due(known.as_ref(), Some(&LastAsked { since, at: 1_000, early }), pause, since + after, || noted);
        let (soon, over) = (pause - Duration::from_millis(1), pause);
        assert_eq!(is_due(None, None, pause, since, || None), Some(false), "a new account");
        assert_eq!(due(None, false, Duration::ZERO, None), Some(false), "another folder than the one that was asked");
        for signed_in in [None, Some(true), Some(false)] {
            assert_eq!((due(Some(says(signed_in)), false, soon, None), due(Some(says(signed_in)), true, over, None)), (None, Some(false)), "{signed_in:?}");
        }
        assert_eq!(due(Some(says(Some(false))), false, soon, Some(1_001)), Some(true), "somebody has signed in since");
        assert_eq!(due(Some(says(Some(false))), false, soon, Some(1_000)), None, "that was before");
        assert_eq!(due(Some(says(Some(false))), true, soon, Some(1_001)), None, "it was asked for that already");
        assert_eq!(due(Some(says(Some(true))), false, soon, Some(1_001)), None, "who works is signed in, and that is known");
    }

    #[test]
    fn one_conversation_by_any_account() {
        for key in ["claude:a-1", "past:claude:a-1", "claude@work:a-1", "past:claude@work:a-1"] {
            assert!(is_conversation(key, "claude", "a-1"), "{key}");
            assert!(!is_conversation(key, "codex", "a-1") && !is_conversation(key, "claude", "a"), "{key}");
        }
    }
}
