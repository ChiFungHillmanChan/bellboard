//! The accounts of the tools, and how much of their plans is used. What this app does with
//! accounts, and what it never does, is in `bellboard_core::accounts`.

use crate::{lock, now_ms, Hub};
use bellboard_core::accounts::{id, Account};
use bellboard_core::claude::session_settings;
use bellboard_core::status_line;
use bellboard_core::tools::{by_id, ANTIGRAVITY, CLAUDE, CODEX};
use bellboard_core::types::AccountInfo;
use bellboard_core::usage::{ask_antigravity, ask_claude, ask_codex};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager, Runtime, State};

/// The tools ask their makers for the numbers, so not often.
const ASK_AGAIN: Duration = Duration::from_secs(300);
/// Someone may be signing in at this moment.
const LOOK_AGAIN: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 10 });

impl Hub {
    /// Sees which account folders there are now.
    pub fn find_accounts(&self) {
        let list = lock(&self.accounts).list();
        let before = std::mem::replace(&mut *lock(&self.shared), list.clone());
        // What a tool has said counts for that folder only, and now it can be another one.
        lock(&self.usages).retain(|id, _| before.iter().filter(|a| a.id() == *id).all(|a| list.contains(a)));
    }

    pub fn account(&self, tool: &str, name: &str) -> Result<Account, &'static str> {
        if let Some(account) = lock(&self.shared).iter().find(|a| a.tool == tool && a.name == name) {
            return Ok(account.clone());
        }
        // Of most tools there is only the usual one, and nothing to know about it.
        let tool = by_id(tool).ok_or("notInstalled")?.id;
        if name.is_empty() { Ok(Account { tool, name: String::new(), folder: PathBuf::new(), told: false }) } else { Err("noAccount") }
    }

    /// For a new agent: the named one, or the one that the user has chosen for this tool.
    pub fn account_for(&self, tool: &str, name: Option<&str>) -> Result<Account, &'static str> {
        if let Some(name) = name {
            return self.account(tool, name);
        }
        let list = lock(&self.shared).clone();
        let chosen = lock(&self.accounts).chosen(&list, tool).cloned();
        chosen.map_or_else(|| self.account(tool, ""), Ok)
    }

    pub fn account_info(&self) -> Vec<AccountInfo> {
        let asks = lock(&self.settings).get().usage;
        let (list, usages) = (lock(&self.shared).clone(), lock(&self.usages).clone());
        let mut info = lock(&self.accounts).info(&list, &usages, asks);
        if let Some(usage) = usages.get(ANTIGRAVITY) {
            info.push(AccountInfo { id: ANTIGRAVITY.into(), tool: ANTIGRAVITY, name: String::new(), chosen: true, usage: usage.clone() });
        }
        info.retain(|i| self.is_installed(i.tool));
        for i in info.iter_mut().filter(|i| i.tool == CLAUDE && i.usage.signed_in != Some(false)) {
            if let Some((at, limits)) = status_line::read(&self.notes(&i.name)) {
                (i.usage.at, i.usage.limits) = (Some(at), limits);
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

    /// Someone may be signing in to this account now, in a terminal of this window.
    fn is_open_here(&self, account: &Account) -> bool {
        let latest = lock(&self.latest);
        let mut sessions = latest.0.iter().flat_map(|s| &s.groups).flat_map(|g| &g.sessions);
        sessions.any(|s| s.terminal.is_some() && s.tool == account.tool && s.account == account.name)
    }

    fn ask_usage(&self, all: bool) {
        let programs = self.programs();
        let mut accounts = lock(&self.shared).clone();
        accounts.extend(self.account(ANTIGRAVITY, ""));
        for account in accounts {
            let known = lock(&self.usages).get(&account.id()).cloned();
            let signs_in = known.as_ref().is_some_and(|u| u.signed_in == Some(false)) && self.is_open_here(&account);
            let Some(program) = self.program(account.tool).filter(|_| all || known.is_none() || signs_in) else { continue };
            let usage = match account.tool {
                CLAUDE => ask_claude(&program, &programs, &self.home, &account),
                CODEX => ask_codex(&program, &programs, &self.home, &account, now_ms()),
                _ => ask_antigravity(&program, &programs, &self.home, now_ms()),
            };
            if let Some(usage) = usage.as_ref().filter(|u| account.tool == CLAUDE && !u.email.is_empty()) {
                status_line::signed_in(&self.notes(&account.name), &usage.email);
            }
            let mut usages = lock(&self.usages);
            match usage {
                Some(usage) => drop(usages.insert(account.id(), usage)),
                // What it said before stands, with its time.
                None => drop(usages.entry(account.id()).or_default()),
            }
        }
    }
}

pub fn watch<R: Runtime>(app: AppHandle<R>) {
    let hub = app.state::<Hub>();
    let mut asked: Option<Instant> = None;
    loop {
        if lock(&hub.settings).get().usage {
            let all = asked.is_none_or(|at| at.elapsed() >= ASK_AGAIN);
            if all {
                asked = Some(Instant::now());
            }
            hub.ask_usage(all);
        } else {
            asked = None;
            lock(&hub.usages).clear();
        }
        std::thread::sleep(LOOK_AGAIN);
    }
}

/// New agents of this tool use this account from now on. Agents that run stay as they are.
#[tauri::command(async)]
pub fn choose_account(hub: State<Hub>, tool: &str, name: &str) -> Result<(), &'static str> {
    lock(&hub.accounts).choose(tool, name)?;
    hub.refresh_now();
    Ok(())
}

/// Makes room for another account. The user signs in on the tool's own screen, once it is open.
#[tauri::command(async)]
pub fn add_account(hub: State<Hub>, tool: &str, name: &str) -> Result<String, &'static str> {
    let account = lock(&hub.accounts).add(tool, name)?;
    hub.find_accounts();
    hub.refresh_now();
    Ok(account.name)
}

/// Whether this key, such as "claude@work:id" or "past:claude:id", is of this conversation.
pub fn is_conversation(key: &str, tool: &str, conversation: &str) -> bool {
    let key = key.strip_prefix("past:").unwrap_or(key);
    key.split_once(':').is_some_and(|(account, rest)| rest == conversation && (account == tool || account.strip_prefix(tool).is_some_and(|name| name.starts_with('@'))))
}

/// A choice in the icon's menu: "claude@work".
pub fn choose_from_menu(hub: &Hub, chosen: &str) {
    let account = lock(&hub.shared).iter().find(|a| id(a.tool, &a.name) == chosen).cloned();
    if let Some(account) = account {
        let _ = lock(&hub.accounts).choose(account.tool, &account.name);
        hub.refresh_now();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_conversation_by_any_account() {
        for key in ["claude:a-1", "past:claude:a-1", "claude@work:a-1", "past:claude@work:a-1"] {
            assert!(is_conversation(key, "claude", "a-1"), "{key}");
            assert!(!is_conversation(key, "codex", "a-1") && !is_conversation(key, "claude", "a"), "{key}");
        }
    }
}
