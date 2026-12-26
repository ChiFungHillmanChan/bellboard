//! The icon in the menu bar (Mac) or the notification area (Windows). It stays when the window
//! is closed, so agents can go on and still be heard.

use crate::words::{account_name, Words};
use crate::{bring_up, lock, Hub};
use bellboard_core::transcript::one_line;
use bellboard_core::types::{AccountInfo, Lamp, Session, Snapshot};
use std::cmp::Reverse;
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{include_image, AppHandle, Manager, Runtime};

const ID: &str = "tray";
/// Menu items for an agent are "go:" and its key.
pub const GO: &str = "go:";
/// "use:" and the id of an account.
pub const USE: &str = "use:";
pub const ACCOUNTS: &str = "accounts";
pub const UPDATE: &str = "update";
/// Also in the app's own menu on a Mac.
pub const SETTINGS: &str = "settings";
const LONGEST_LIST: usize = 8;
/// The menu bar has little room, and other apps need some too.
const MOST_ACCOUNTS: usize = 4;

pub fn make<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<()> {
    let tray = TrayIconBuilder::with_id(ID).tooltip("Bellboard").show_menu_on_left_click(cfg!(target_os = "macos"));
    let tray = if cfg!(target_os = "macos") {
        tray.icon(include_image!("icons/tray.png")).icon_as_template(true)
    } else {
        tray.icon(include_image!("icons/32x32.png"))
    };
    let tray = tray.on_tray_icon_event(|tray, event| {
        // On Windows a click opens the window, and the other button has the menu.
        if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
            if !cfg!(target_os = "macos") {
                bring_up(tray.app_handle(), None);
            }
        }
    });
    let words = app.state::<Hub>().words();
    let lines: Vec<Line> = [Line::Says(words.waiting(0))].into_iter().chain(always(&words)).collect();
    tray.menu(&menu(app, &lines)?).build(app)?;
    Ok(())
}

/// One line of the menu.
#[derive(Clone, Debug, PartialEq)]
pub enum Line {
    Says(String),
    /// Something to choose: what it does, and its words.
    Does(String, String),
    /// One of several, and whether it is the one now.
    Picks(String, String, bool),
    Break,
}

/// The language, and each line.
pub type Shown = (Words, Vec<Line>);

pub fn update<R: Runtime>(app: &AppHandle<R>, words: &Words, snapshot: &Snapshot) {
    let Some(tray) = app.tray_by_id(ID) else { return };
    let mut waiting: Vec<&Session> = snapshot.groups.iter().flat_map(|g| &g.sessions).filter(|s| s.lamp() == Lamp::Waiting).collect();
    waiting.sort_by_key(|s| s.since.unwrap_or(0));
    let hub = app.state::<Hub>();
    let newer = lock(&hub.newer).as_ref().map(|n| n.version.clone());
    let lines = lines(words, &waiting, snapshot, newer.as_deref());
    let _ = tray.set_tooltip(Some(format!("Bellboard: {}", words.waiting(waiting.len()))));
    if cfg!(target_os = "macos") {
        let _ = tray.set_title(title(waiting.len(), snapshot));
    } else {
        let _ = tray.set_icon(Some(if waiting.is_empty() { include_image!("icons/32x32.png") } else { include_image!("icons/tray-waiting.png") }));
    }
    // Only when it has changed: a new menu closes the one that the user has open.
    let shown = Some((*words, lines));
    if *lock(&hub.menu) == shown {
        return;
    }
    if let Some(Ok(menu)) = shown.as_ref().map(|(_, lines)| menu(app, lines)) {
        let _ = tray.set_menu(Some(menu));
    }
    *lock(&hub.menu) = shown;
}

/// Beside the icon: how many wait, and the use of every account if the user wants that. When there
/// are too many, the fullest ones, but each in its usual place: numbers that move are hard to read.
pub fn title(waiting: usize, snapshot: &Snapshot) -> Option<String> {
    let mut parts: Vec<String> = (waiting > 0).then(|| waiting.to_string()).into_iter().collect();
    if snapshot.settings.bar_usage {
        let mut used: Vec<(usize, u64, &AccountInfo)> = snapshot.accounts.iter().enumerate().filter_map(|(place, a)| Some((place, fullest(a)?, a))).collect();
        used.sort_by_key(|(_, percent, _)| Reverse(*percent));
        used.truncate(MOST_ACCOUNTS);
        used.sort_by_key(|(place, ..)| *place);
        parts.extend(used.iter().map(|(_, percent, a)| format!("{} {percent}%", account_name(a).replace("Claude Code", "Claude"))));
    }
    (!parts.is_empty()).then(|| parts.join("  "))
}

fn fullest(account: &AccountInfo) -> Option<u64> {
    account.usage.limits.iter().map(|l| l.percent.round() as u64).max()
}

pub fn lines(words: &Words, waiting: &[&Session], snapshot: &Snapshot, newer: Option<&str>) -> Vec<Line> {
    let mut lines = vec![Line::Says(words.waiting(waiting.len()))];
    for s in waiting.iter().take(LONGEST_LIST) {
        let label = format!("{}   {}", words.name(&s.name, &s.cwd, s.tool), s.ask_line());
        lines.push(Line::Does(format!("{GO}{}", s.key), one_line(&label, 70)));
    }
    if snapshot.counts.working > 0 {
        lines.push(Line::Says(words.working(snapshot.counts.working)));
    }
    if !snapshot.accounts.is_empty() {
        lines.push(Line::Break);
    }
    for a in &snapshot.accounts {
        // No address here: a menu bar is often on a shared screen.
        let label = one_line(&words.account(a), 90);
        if snapshot.accounts.iter().filter(|b| b.tool == a.tool).count() > 1 {
            lines.push(Line::Picks(format!("{USE}{}", a.id), label, a.chosen));
        } else {
            lines.push(Line::Does(ACCOUNTS.into(), label));
        }
    }
    if let Some(version) = newer {
        lines.extend([Line::Break, Line::Does(UPDATE.into(), words.update(version))]);
    }
    lines.extend(always(words));
    lines
}

/// The end of the menu, whatever else is in it.
fn always(words: &Words) -> [Line; 4] {
    [Line::Break, Line::Does("open".into(), words.open()), Line::Does(SETTINGS.into(), words.settings()), Line::Does("quit".into(), words.quit())]
}

fn menu<R: Runtime>(app: &AppHandle<R>, lines: &[Line]) -> tauri::Result<Menu<R>> {
    let menu = Menu::new(app)?;
    // "&" marks a shortcut in a menu, so a real one is written twice.
    let plain = |text: &str| text.replace('&', "&&");
    for line in lines {
        match line {
            Line::Says(text) => menu.append(&MenuItem::new(app, plain(text), false, None::<&str>)?)?,
            Line::Does(id, text) => menu.append(&MenuItem::with_id(app, id, plain(text), true, None::<&str>)?)?,
            Line::Picks(id, text, on) => menu.append(&CheckMenuItem::with_id(app, id, plain(text), true, *on, None::<&str>)?)?,
            Line::Break => menu.append(&PredefinedMenuItem::separator(app)?)?,
        }
    }
    Ok(menu)
}
