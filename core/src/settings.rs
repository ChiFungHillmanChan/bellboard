//! The user's choices, in one small JSON file.

use crate::file;
use crate::types::Settings;
use serde::de::DeserializeOwned;
use serde_json::{json, Value};
use std::path::PathBuf;

pub struct SettingsStore {
    path: PathBuf,
    current: Settings,
    /// What the file has is in `current`. Until then it is not written, as that would take away what is in it.
    known: bool,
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
        "showUse" => put(&mut settings.show_use, value),
        "showStep" => put(&mut settings.show_step, value),
        "showTimes" => put(&mut settings.show_times, value),
        "showMeter" => put(&mut settings.show_meter, value),
        "refreshMs" if matches!(value.as_u64(), Some(1000 | 5000)) => put(&mut settings.refresh_ms, value),
        _ => false,
    }
}

impl SettingsStore {
    /// A missing or damaged file, or a value this version does not know, gives the default.
    pub fn open(path: PathBuf) -> Self {
        // Until the file could be read nobody is asked anything: the user may have said so.
        let current = Settings { updates: false, usage: false, ..Settings::default() };
        let mut store = SettingsStore { path, current, known: false };
        store.look_again();
        store
    }

    /// Reads the file when it could not be read before, as another program can hold it for a moment.
    fn look_again(&mut self) {
        if self.known {
            return;
        }
        let Ok(bytes) = file::read(&self.path) else { return };
        (self.current, self.known) = (Settings::default(), true);
        let saved = serde_json::from_slice::<Value>(&bytes).ok();
        for (key, value) in saved.as_ref().and_then(Value::as_object).into_iter().flatten() {
            apply(&mut self.current, key, value);
        }
    }

    pub fn get(&mut self) -> Settings {
        self.look_again();
        self.current
    }

    /// Takes some of the settings. A bad patch changes nothing.
    pub fn set(&mut self, patch: &Value) -> Result<Settings, String> {
        self.look_again();
        if !self.known {
            return Err("settingsUnread".into());
        }
        let mut next = self.current;
        let fields = patch.as_object().ok_or("bad-settings")?;
        if !fields.iter().all(|(key, value)| apply(&mut next, key, value)) {
            return Err("bad-settings".into());
        }
        file::write(&self.path, json!(next).to_string().as_bytes()).map_err(|e| format!("could not save settings: {e}"))?;
        self.current = next;
        Ok(next)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{Lang, Notify, OnClose, ShowUse};
    use std::fs;

    #[test]
    fn saves_across_a_reopen_and_creates_missing_folders() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("deep/er/settings.json");
        let mut store = SettingsStore::open(path.clone());
        let new = Settings { lang: Lang::Auto, refresh_ms: 1000, notify: Notify::Waiting, on_close: OnClose::Ask, updates: true, usage: true, bar_usage: false, phone_new: false, most_working: 0, hold_busy: false, show_use: ShowUse::All, show_step: true, show_times: false, show_meter: true };
        assert_eq!(store.get(), new);
        store.set(&json!({ "lang": "en" })).unwrap();
        store.set(&json!({ "refreshMs": 5000 })).unwrap();
        store.set(&json!({ "notify": "all", "onClose": "stay", "updates": false, "usage": false, "barUsage": true })).unwrap();
        store.set(&json!({ "phoneNew": true })).unwrap();
        store.set(&json!({ "mostWorking": 3, "holdBusy": true })).unwrap();
        store.set(&json!({ "showUse": "limit", "showStep": false, "showTimes": true, "showMeter": false })).unwrap();
        let all = Settings { lang: Lang::En, refresh_ms: 5000, notify: Notify::All, on_close: OnClose::Stay, updates: false, usage: false, bar_usage: true, phone_new: true, most_working: 3, hold_busy: true, show_use: ShowUse::Limit, show_step: false, show_times: true, show_meter: false };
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
    /// What the board shows was never chosen there, so it is as this version shows it by itself.
    #[test]
    fn a_file_of_an_older_version_loads() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let old = r#"{"barUsage":true,"lang":"zh","notify":"all","onClose":"quit","refreshMs":5000,"updates":false,"usage":false}"#;
        fs::write(&path, old).unwrap();
        let mut store = SettingsStore::open(path.clone());
        let chosen = Settings { lang: Lang::Zh, refresh_ms: 5000, notify: Notify::All, on_close: OnClose::Quit, updates: false, usage: false, bar_usage: true, phone_new: false, most_working: 0, hold_busy: false, show_use: ShowUse::All, show_step: true, show_times: false, show_meter: true };
        assert_eq!(store.get(), chosen);
        assert_eq!(fs::read_to_string(&path).unwrap(), old, "looking changes nothing");
        assert_eq!(store.set(&json!({ "phoneNew": true })), Ok(Settings { phone_new: true, ..chosen }));
        assert_eq!(SettingsStore::open(path).get(), Settings { phone_new: true, ..chosen });
    }

    /// 0.4.1 showed the use of an account only near a limit, and wrote that into the file with every other choice. Nobody
    /// can tell there whether it was chosen, so it is taken for the default of then, and the bar says how the plans run
    /// again. Who chose all or none has chosen, and keeps that.
    #[test]
    fn the_use_in_the_bar_that_an_older_version_wrote_by_itself_is_no_choice() {
        for (was, now) in [("near", ShowUse::All), ("off", ShowUse::Off), ("all", ShowUse::All), ("limit", ShowUse::Limit)] {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("settings.json");
            fs::write(&path, format!(r#"{{"lang":"zh","showUse":"{was}","showStep":false}}"#)).unwrap();
            let got = SettingsStore::open(path).get();
            assert_eq!((got.show_use, got.lang, got.show_step), (now, Lang::Zh, false), "{was}");
        }
    }

    #[test]
    fn bad_patches_change_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = SettingsStore::open(dir.path().join("settings.json"));
        for bad in [json!({ "lang": "fr" }), json!({ "refreshMs": 2000 }), json!({ "refreshMs": "1000" }), json!({ "notify": true }), json!({ "onClose": "never" }), json!({ "updates": "true" }), json!({ "phoneNew": 1 }), json!({ "mostWorking": 5 }), json!({ "mostWorking": -1 }), json!({ "mostWorking": 256 }), json!({ "mostWorking": 2.0 }), json!({ "mostWorking": "2" }), json!({ "holdBusy": 1 }), json!({ "showUse": "some" }), json!({ "showUse": true }), json!({ "showStep": "yes" }), json!({ "showTimes": 1 }), json!({ "showMeter": null }), json!({ "lang": "en", "extra": 1 }), json!(null), json!("x"), json!([])] {
            assert_eq!(store.set(&bad), Err("bad-settings".into()), "{bad}");
        }
        assert_eq!(store.get(), Settings::default());
    }

    /// Another program can hold it for a moment, and no choice must be lost for that. The user may have said that nobody is
    /// asked anything, so until it is known nobody is.
    #[test]
    fn a_file_that_cannot_be_read_now_is_not_an_empty_one() {
        for asks in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("settings.json");
            let chosen = SettingsStore::open(path.clone()).set(&json!({ "lang": "zh", "onClose": "stay", "updates": asks, "usage": asks, "mostWorking": 3, "holdBusy": true })).unwrap();
            let written = fs::read_to_string(&path).unwrap();
            let again = file::held(&path);
            let [mut looks, mut changes] = [(); 2].map(|()| SettingsStore::open(path.clone()));
            assert_eq!(looks.get(), Settings { updates: false, usage: false, ..Settings::default() });
            assert_eq!(changes.set(&json!({ "notify": "all" })), Err("settingsUnread".into()), "nobody can say what would be lost");
            again();
            assert_eq!(fs::read_to_string(&path).unwrap(), written);
            assert_eq!(looks.get(), chosen, "without a restart");
            assert_eq!(changes.set(&json!({ "notify": "all" })), Ok(Settings { notify: Notify::All, ..chosen }));
        }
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
