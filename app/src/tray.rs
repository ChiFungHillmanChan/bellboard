//! The icon in the menu bar (Mac) or the notification area (Windows). It stays when the window
//! is closed, so agents can go on and still be heard.

use crate::words::Words;
use crate::{bring_up, lock, Hub};
use bellboard_core::transcript::one_line;
use bellboard_core::types::{Lamp, Session, Snapshot};
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{include_image, AppHandle, Manager, Runtime};

const ID: &str = "tray";
/// Menu items for an agent are "go:" and its key.
pub const GO: &str = "go:";
const LONGEST_LIST: usize = 8;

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
    tray.menu(&menu(app, &words, &lines(&words, &[], 0))?).build(app)?;
    Ok(())
}

/// The language, and each line: what it does when it is chosen, and its words.
pub type Shown = (Words, Vec<(Option<String>, String)>);

pub fn update<R: Runtime>(app: &AppHandle<R>, words: &Words, snapshot: &Snapshot) {
    let Some(tray) = app.tray_by_id(ID) else { return };
    let mut waiting: Vec<&Session> = snapshot.groups.iter().flat_map(|g| &g.sessions).filter(|s| s.lamp() == Lamp::Waiting).collect();
    waiting.sort_by_key(|s| s.since.unwrap_or(0));
    // Only when it has changed: a new menu closes the one that the user has open.
    let shown = Some((*words, lines(words, &waiting, snapshot.counts.working)));
    let hub = app.state::<Hub>();
    if *lock(&hub.menu) == shown {
        return;
    }
    if let Some(Ok(menu)) = shown.as_ref().map(|(words, lines)| menu(app, words, lines)) {
        let _ = tray.set_menu(Some(menu));
    }
    *lock(&hub.menu) = shown;
    let _ = tray.set_tooltip(Some(format!("Bellboard: {}", words.waiting(waiting.len()))));
    if cfg!(target_os = "macos") {
        let _ = tray.set_title((!waiting.is_empty()).then(|| waiting.len().to_string()));
    } else {
        let _ = tray.set_icon(Some(if waiting.is_empty() { include_image!("icons/32x32.png") } else { include_image!("icons/tray-waiting.png") }));
    }
}

fn lines(words: &Words, waiting: &[&Session], working: usize) -> Vec<(Option<String>, String)> {
    let mut lines = vec![(None, words.waiting(waiting.len()))];
    for s in waiting.iter().take(LONGEST_LIST) {
        // "&" marks a shortcut in a menu, so a real one is written twice.
        let label = format!("{}   {}", words.name(&s.name, &s.cwd, s.tool), s.ask_line());
        lines.push((Some(format!("{GO}{}", s.key)), one_line(&label, 70).replace('&', "&&")));
    }
    if working > 0 {
        lines.push((None, words.working(working)));
    }
    lines
}

fn menu<R: Runtime>(app: &AppHandle<R>, words: &Words, lines: &[(Option<String>, String)]) -> tauri::Result<Menu<R>> {
    let menu = Menu::new(app)?;
    for (id, text) in lines {
        match id {
            Some(id) => menu.append(&MenuItem::with_id(app, id, text, true, None::<&str>)?)?,
            None => menu.append(&MenuItem::new(app, text, false, None::<&str>)?)?,
        }
    }
    menu.append(&PredefinedMenuItem::separator(app)?)?;
    menu.append(&MenuItem::with_id(app, "open", words.open(), true, None::<&str>)?)?;
    menu.append(&MenuItem::with_id(app, "quit", words.quit(), true, None::<&str>)?)?;
    Ok(menu)
}
