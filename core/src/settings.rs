//! The user's choices, in one small JSON file.

use crate::types::Settings;
use serde::de::DeserializeOwned;
use serde_json::{json, Value};
use std::fs;
use std::io;
use std::path::PathBuf;

pub struct SettingsStore {
    path: PathBuf,
    current: Settings,
}

fn apply(settings: &mut Settings, key: &str, value: &Value) -> bool {
    fn put<T: DeserializeOwned>(place: &mut T, value: &Value) -> bool {
        serde_json::from_value(value.clone()).map(|v| *place = v).is_ok()
    }
    match key {
        "lang" => put(&mut settings.lang, value),
        "notify" => put(&mut settings.notify, value),
        "onClose" => put(&mut settings.on_close, value),
        "updates" => put(&mut settings.updates, value),
        "usage" => put(&mut settings.usage, value),
        "barUsage" => put(&mut settings.bar_usage, value),
        "phoneNew" => put(&mut settings.phone_new, value),
        "mostWorking" if matches!(value.as_u64(), Some(0..=4 | 6 | 8)) => put(&mut settings.most_working, value),
        "holdBusy" => put(&mut settings.hold_busy, value),
        "refreshMs" if matches!(value.as_u64(), Some(1000 | 5000)) => put(&mut settings.refresh_ms, value),
        _ => false,
    }
}

impl SettingsStore {
    /// A missing or damaged file, or a value this version does not know, gives the default.
    pub fn open(path: PathBuf) -> Self {
        let mut current = Settings::default();
        let saved = fs::read(&path).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok());
        for (key, value) in saved.as_ref().and_then(Value::as_object).into_iter().flatten() {
            apply(&mut current, key, value);
        }
        SettingsStore { path, current }
    }

    pub fn get(&self) -> Settings {
        self.current
    }

    /// Takes some of the settings. A bad patch changes nothing.
    pub fn set(&mut self, patch: &Value) -> Result<Settings, String> {
        let mut next = self.current;
        let fields = patch.as_object().ok_or("bad-settings")?;
        if !fields.iter().all(|(key, value)| apply(&mut next, key, value)) {
            return Err("bad-settings".into());
        }
        self.save(next).map_err(|e| format!("could not save settings: {e}"))?;
        self.current = next;
        Ok(next)
    }

    /// Written beside the real file and moved into place, so a crash cannot leave half a file.
    fn save(&self, settings: Settings) -> io::Result<()> {
        if let Some(dir) = self.path.parent() {
            fs::create_dir_all(dir)?;
        }
        let draft = self.path.with_extension("json.new");
        fs::write(&draft, json!(settings).to_string())?;
        fs::rename(&draft, &self.path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{Lang, Notify, OnClose};

    #[test]
    fn saves_across_a_reopen_and_creates_missing_folders() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("deep/er/settings.json");
        let mut store = SettingsStore::open(path.clone());
        let new = Settings { lang: Lang::Auto, refresh_ms: 1000, notify: Notify::Waiting, on_close: OnClose::Ask, updates: true, usage: true, bar_usage: false, phone_new: false, most_working: 0, hold_busy: false };
        assert_eq!(store.get(), new);
        store.set(&json!({ "lang": "en" })).unwrap();
        store.set(&json!({ "refreshMs": 5000 })).unwrap();
        store.set(&json!({ "notify": "all", "onClose": "stay", "updates": false, "usage": false, "barUsage": true })).unwrap();
        store.set(&json!({ "phoneNew": true })).unwrap();
        store.set(&json!({ "mostWorking": 3, "holdBusy": true })).unwrap();
        let all = Settings { lang: Lang::En, refresh_ms: 5000, notify: Notify::All, on_close: OnClose::Stay, updates: false, usage: false, bar_usage: true, phone_new: true, most_working: 3, hold_busy: true };
        assert_eq!(SettingsStore::open(path).get(), all);
    }

    #[test]
    fn a_limit_is_one_of_those_that_the_page_offers() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = SettingsStore::open(dir.path().join("settings.json"));
        for most in 0..=255_u8 {
            let set = store.set(&json!({ "mostWorking": most })).map(|settings| settings.most_working);
            assert_eq!(set, if [0, 1, 2, 3, 4, 6, 8].contains(&most) { Ok(most) } else { Err("bad-settings".into()) });
        }
    }

    /// Nothing goes to a phone and nobody waits in a line that nobody has asked for, and what they did choose is kept.
    #[test]
    fn a_file_of_an_older_version_loads() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let old = r#"{"barUsage":true,"lang":"zh","notify":"all","onClose":"quit","refreshMs":5000,"updates":false,"usage":false}"#;
        fs::write(&path, old).unwrap();
        let mut store = SettingsStore::open(path.clone());
        let chosen = Settings { lang: Lang::Zh, refresh_ms: 5000, notify: Notify::All, on_close: OnClose::Quit, updates: false, usage: false, bar_usage: true, phone_new: false, most_working: 0, hold_busy: false };
        assert_eq!(store.get(), chosen);
        assert_eq!(fs::read_to_string(&path).unwrap(), old, "looking changes nothing");
        assert_eq!(store.set(&json!({ "phoneNew": true })), Ok(Settings { phone_new: true, ..chosen }));
        assert_eq!(SettingsStore::open(path).get(), Settings { phone_new: true, ..chosen });
    }

    #[test]
    fn bad_patches_change_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = SettingsStore::open(dir.path().join("settings.json"));
        for bad in [json!({ "lang": "fr" }), json!({ "refreshMs": 2000 }), json!({ "refreshMs": "1000" }), json!({ "notify": true }), json!({ "onClose": "never" }), json!({ "updates": "true" }), json!({ "phoneNew": 1 }), json!({ "mostWorking": 5 }), json!({ "mostWorking": -1 }), json!({ "mostWorking": 256 }), json!({ "mostWorking": 2.0 }), json!({ "mostWorking": "2" }), json!({ "holdBusy": 1 }), json!({ "lang": "en", "extra": 1 }), json!(null), json!("x"), json!([])] {
            assert_eq!(store.set(&bad), Err("bad-settings".into()), "{bad}");
        }
        assert_eq!(store.get(), Settings::default());
    }

    #[test]
    fn a_damaged_file_or_value_falls_back_to_the_default() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        fs::write(&path, r#"{"lang":"zh","refreshMs":"banana","later":true}"#).unwrap();
        assert_eq!(SettingsStore::open(path.clone()).get(), Settings { lang: Lang::Zh, ..Settings::default() });
        fs::write(&path, "{half").unwrap();
        assert_eq!(SettingsStore::open(path).get(), Settings::default());
    }
}
