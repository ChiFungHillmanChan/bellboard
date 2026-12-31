//! Notifications of Windows. They belong to the shortcut that the installer makes, which carries
//! the same id.
//! And which files were copied in the Explorer.

use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use windows::core::{IInspectable, Result, HSTRING};
use windows::Foundation::TypedEventHandler;
use windows::UI::Notifications::{ToastNotification, ToastNotificationManager, ToastTemplateType};
use windows::Win32::System::DataExchange::{CloseClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard};
use windows::Win32::UI::Shell::{DragQueryFileW, HDROP};

const APP: &str = "com.hillmanchan.bellboard";
/// Windows counts at most 64 letters in a tag.
const TAG: usize = 64;

type OnClick = Arc<dyn Fn(String) + Send + Sync>;
static ON_CLICK: OnceLock<OnClick> = OnceLock::new();
/// A click can only come back while the notification is kept.
static SHOWN: Mutex<Vec<(String, ToastNotification)>> = Mutex::new(vec![]);

pub fn listen(on_click: impl Fn(String) + Send + Sync + 'static) {
    let _ = ON_CLICK.set(Arc::new(on_click));
}

fn tag(id: &str) -> HSTRING {
    let plain: Vec<char> = id.chars().filter(char::is_ascii).collect();
    HSTRING::from(plain[plain.len().saturating_sub(TAG)..].iter().collect::<String>())
}

pub fn notify(id: &str, title: &str, text: &str) {
    let _ = show(id, title, text);
}

pub fn show(id: &str, title: &str, text: &str) -> Result<()> {
    let page = ToastNotificationManager::GetTemplateContent(ToastTemplateType::ToastText02)?;
    let lines = page.GetElementsByTagName(&HSTRING::from("text"))?;
    for (i, words) in [title, text].iter().enumerate() {
        // As a text node, so nothing in it is read as markup.
        lines.Item(i as u32)?.AppendChild(&page.CreateTextNode(&HSTRING::from(*words))?)?;
    }
    let toast = ToastNotification::CreateToastNotification(&page)?;
    toast.SetTag(&tag(id))?;
    let key = id.to_string();
    toast.Activated(&TypedEventHandler::<ToastNotification, IInspectable>::new(move |_, _| {
        if let Some(run) = ON_CLICK.get() {
            run(key.clone());
        }
        Ok(())
    }))?;
    ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(APP))?.Show(&toast)?;
    let mut shown = SHOWN.lock().unwrap_or_else(|e| e.into_inner());
    shown.retain(|(old, _)| old != id);
    shown.push((id.to_string(), toast));
    let extra = shown.len().saturating_sub(30);
    shown.drain(..extra);
    Ok(())
}

pub fn withdraw(id: &str) {
    let mut shown = SHOWN.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(at) = shown.iter().position(|(old, _)| old == id) {
        let (_, toast) = shown.remove(at);
        if let Ok(notifier) = ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(APP)) {
            let _ = notifier.Hide(&toast);
        }
    }
}

/// The files and folders on the clipboard, as after "Copy" in the Explorer. Only where they are: nothing of them is
/// opened here.
pub fn copied_paths() -> Vec<PathBuf> {
    /// The number of the format that is a list of files (`CF_HDROP`).
    const FILES: u32 = 15;
    let mut paths = Vec::new();
    // SAFETY: the list is read while the clipboard is open, and that is closed again. Each name gets as much room as
    // the system says that it has letters, and one more for the zero after them.
    unsafe {
        if IsClipboardFormatAvailable(FILES).is_err() || OpenClipboard(None).is_err() {
            return paths;
        }
        if let Ok(list) = GetClipboardData(FILES) {
            let files = HDROP(list.0);
            for i in 0..DragQueryFileW(files, u32::MAX, None) {
                let mut name = vec![0u16; DragQueryFileW(files, i, None) as usize + 1];
                let letters = DragQueryFileW(files, i, Some(&mut name)) as usize;
                paths.push(PathBuf::from(OsString::from_wide(&name[..letters.min(name.len())])));
            }
        }
        let _ = CloseClipboard();
    }
    paths
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tag_fits_and_differs_by_its_end() {
        assert_eq!(tag("claude:1").to_string(), "claude:1");
        let long = format!("claude:{}-end", "x".repeat(90));
        assert!(tag(&long).len() <= TAG && tag(&long).to_string().ends_with("-end"));
    }
}
