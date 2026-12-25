//! Notifications of Windows. They belong to the shortcut that the installer makes, which carries
//! the same id.

use std::sync::{Arc, Mutex, OnceLock};
use windows::core::{IInspectable, Result, HSTRING};
use windows::Foundation::TypedEventHandler;
use windows::UI::Notifications::{ToastNotification, ToastNotificationManager, ToastTemplateType};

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
