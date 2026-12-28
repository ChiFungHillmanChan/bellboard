//! A newer version: looked for once a day, and put in place when the user says so.
//!
//! This is the only thing that this app itself asks of the network: one small file on GitHub that
//! names the newest version. Nothing about the user or their agents goes with it. What it then
//! downloads must carry the signature of this project, or it is thrown away.

use crate::auto::Line;
use crate::{end_terminals, lock, refresh_tray, Hub, Terminals};
use serde::Serialize;
use std::path::Path;
use std::sync::atomic::Ordering;
use std::time::{Duration, SystemTime};
use tauri::{async_runtime, AppHandle, Emitter, Manager, Runtime, State};
use tauri_plugin_updater::{Error, Update, UpdaterExt};

/// The start of the app has more important things to do.
const FIRST_LOOK: Duration = Duration::from_secs(10);
const DAY: Duration = Duration::from_secs(24 * 60 * 60);
/// After a look that failed, for example without a network.
const AGAIN: Duration = Duration::from_secs(60 * 60);
const ANSWER: Duration = Duration::from_secs(30);
const DOWNLOAD: Duration = Duration::from_secs(15 * 60);

/// What the page and the menu show.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Newer {
    pub version: String,
    pub notes: String,
    /// How much of it has arrived, from the moment that the user wants it.
    pub percent: Option<u8>,
}

/// A build that nobody signs updates for, such as one from the source, never looks for one.
pub fn signed<R: Runtime>(app: &AppHandle<R>) -> bool {
    let settings = app.config().plugins.0.get("updater");
    settings.and_then(|s| s["pubkey"].as_str()).is_some_and(|key| !key.is_empty())
}

fn show<R: Runtime>(app: &AppHandle<R>, newer: Option<Newer>) {
    let version = newer.as_ref().map(|n| n.version.clone());
    let before = std::mem::replace(&mut *lock(&app.state::<Hub>().newer), newer.clone());
    let _ = app.emit("newer", newer);
    if before.map(|n| n.version) != version {
        refresh_tray(app);
    }
}

fn describe(update: &Update, percent: Option<u8>) -> Newer {
    Newer { version: update.version.clone(), notes: update.body.clone().unwrap_or_default(), percent }
}

async fn ask<R: Runtime>(app: &AppHandle<R>) -> Result<Option<Update>, Error> {
    app.updater_builder().timeout(ANSWER).build()?.check().await
}

/// Whether one is on its way right now.
fn busy<R: Runtime>(app: &AppHandle<R>) -> bool {
    lock(&app.state::<Hub>().newer).as_ref().is_some_and(|n| n.percent.is_some())
}

/// Whether the user wants it looked for, and it is time.
pub(crate) fn is_due(hub: &Hub, next: SystemTime) -> bool {
    lock(&hub.settings).get().updates && SystemTime::now() >= next
}

pub fn watch<R: Runtime>(app: AppHandle<R>) {
    std::thread::sleep(FIRST_LOOK);
    let mut next = SystemTime::now();
    loop {
        if is_due(&app.state(), next) {
            let answer = async_runtime::block_on(ask(&app));
            next = SystemTime::now() + if answer.is_ok() { DAY } else { AGAIN };
            if let Some(found) = answer.ok().filter(|_| !busy(&app)) {
                show(&app, found.map(|update| describe(&update, None)));
            }
        }
        std::thread::sleep(Duration::from_secs(20));
    }
}

#[tauri::command]
pub fn get_newer(hub: State<Hub>) -> Option<Newer> {
    lock(&hub.newer).clone()
}

/// A Mac app that was opened straight from the disk image, or that macOS runs from a hidden copy,
/// cannot be replaced where it is.
fn must_move(program: &Path) -> bool {
    cfg!(target_os = "macos") && (program.starts_with("/Volumes") || program.components().any(|part| part.as_os_str() == "AppTranslocation"))
}

/// Downloads the new version, checks it, puts it in place and starts it. Agents in this window end
/// with the old one, and those in the line are forgotten, so only when `end` says that the user has
/// agreed to that, and only those that were there then; and only after the download is here and good.
#[tauri::command]
pub async fn update_now<R: Runtime>(app: AppHandle<R>, end: bool) -> Result<(), &'static str> {
    if std::env::current_exe().is_ok_and(|program| must_move(&program)) {
        return Err("mustMove");
    }
    let hub = app.state::<Hub>();
    if busy(&app) {
        return Ok(()); // a second click
    }
    let agreed = if end { Agreed::to_all(&hub) } else { Agreed::default() };
    if agreed.misses(&hub) {
        return Err("agentsRun");
    }
    let begins = {
        let mut newer = lock(&hub.newer);
        let Some(newer) = newer.as_mut() else { return Err("updateGone") };
        if newer.percent.replace(0).is_some() {
            return Ok(());
        }
        newer.clone()
    };
    show(&app, Some(begins));
    let done = replace(&app, &agreed).await;
    // Still here, so it did not work. It can be tried again.
    let newer = lock(&hub.newer).clone();
    show(&app, newer.map(|n| Newer { percent: None, ..n }));
    done
}

/// What the user has agreed to lose: these terminals, and the agents in the line up to this number.
#[derive(Default)]
pub(crate) struct Agreed {
    pub terminals: Vec<u32>,
    pub line: u64,
}

impl Agreed {
    pub fn to_all(hub: &Hub) -> Self {
        Agreed { terminals: lock(&hub.terminals).open.keys().copied().collect(), line: lock(&hub.line).last() }
    }

    /// Whether there are others by now.
    pub fn misses(&self, hub: &Hub) -> bool {
        let terminals = lock(&hub.terminals);
        self.misses_one(&terminals, &lock(&hub.line))
    }

    fn misses_one(&self, terminals: &Terminals, line: &Line) -> bool {
        terminals.open.keys().any(|id| !self.terminals.contains(id)) || line.has_after(self.line)
    }
}

/// From here on no agent can start in this window, or wait for that. Not when there are others than the user knows of,
/// nor when the user quits already: whoever hears `Ok` may take it back, and the line would go on.
pub(crate) fn leave<R: Runtime>(app: &AppHandle<R>, agreed: &Agreed) -> Result<(), &'static str> {
    // A terminal that is being opened now looks at this before it is on the list, or is on it. So does who joins the line.
    let hub = app.state::<Hub>();
    let (terminals, line) = (lock(&hub.terminals), lock(&hub.line));
    if agreed.misses_one(&terminals, &line) {
        return Err("agentsRun"); // one was started in the meantime
    }
    if hub.leaves() || hub.updates.swap(true, Ordering::SeqCst) { Err("updating") } else { Ok(()) }
}

async fn replace<R: Runtime>(app: &AppHandle<R>, agreed: &Agreed) -> Result<(), &'static str> {
    // Asked again: the last look can be a day old, and what it found may have been corrected since.
    let Some(update) = ask(app).await.map_err(|_| "updateLoad")? else { return Err("updateGone") };
    let progress = |percent| show(app, Some(describe(&update, Some(percent))));
    progress(0);
    let (mut arrived, mut last) = (0_u64, 0_u8);
    let mut on_part = |size: usize, all: Option<u64>| {
        arrived += size as u64;
        let percent = all.filter(|all| *all > 0).map_or(0, |all| (arrived * 100 / all).min(100) as u8);
        if percent != last {
            last = percent;
            progress(percent);
        }
    };
    let mut slow = update.clone();
    slow.timeout = Some(DOWNLOAD);
    let bytes = slow.download(&mut on_part, || {}).await.map_err(|e| match e {
        Error::Minisign(_) | Error::Base64(_) | Error::SignatureUtf8(_) => "updateWrong",
        _ => "updateLoad",
    })?;
    leave(app, agreed)?;
    let handle = app.clone();
    let end_them = move || async_runtime::spawn_blocking(move || end_terminals(&handle));
    let installed = if cfg!(windows) {
        // The installer cannot replace a program that runs, so `install` ends the app itself.
        let _ = end_them().await;
        update.install(bytes)
    } else {
        // A Mac can. Agents end only when the new version is really there.
        let installed = update.install(bytes);
        if installed.is_ok() {
            let _ = end_them().await;
        }
        installed
    };
    if installed.is_err() {
        stay(&app.state());
        return Err("updateFailed");
    }
    app.restart()
}

/// The new version has not come, so the app stays, and the line goes on. Not when the user quits by now.
pub(crate) fn stay(hub: &Hub) {
    hub.updates.store(false, Ordering::SeqCst);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[cfg(target_os = "macos")]
    fn an_app_that_cannot_be_replaced_where_it_is() {
        for (program, moves) in [
            ("/Volumes/Bellboard/Bellboard.app/Contents/MacOS/bellboard", true),
            ("/private/var/folders/x/T/AppTranslocation/0A-1/d/Bellboard.app/Contents/MacOS/bellboard", true),
            ("/Applications/Bellboard.app/Contents/MacOS/bellboard", false),
            ("/Users/me/Volumes/Bellboard.app/Contents/MacOS/bellboard", false),
        ] {
            assert_eq!(must_move(Path::new(program)), moves, "{program}");
        }
    }
}
