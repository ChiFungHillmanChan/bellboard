//! The few words that are shown outside the window. All others are in web/i18n.js.

use bellboard_core::attention::{Event, EventKind};
use bellboard_core::tools::{by_id, IS_READ};
use bellboard_core::types::AccountInfo;
use bellboard_core::usage::Limit;

pub fn tool_name(tool: &str) -> &str {
    by_id(tool).map_or(tool, |t| t.name)
}

/// "Claude Code · work", or only the tool for the usual account.
pub fn account_name(a: &AccountInfo) -> String {
    let name = if a.label.is_empty() { &a.name } else { &a.label };
    if name.is_empty() { tool_name(a.tool).to_string() } else { format!("{} · {name}", tool_name(a.tool)) }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Words {
    pub zh: bool,
}

impl Words {
    fn pick(self, zh: impl Into<String>, en: impl Into<String>) -> String {
        if self.zh { zh.into() } else { en.into() }
    }

    pub fn open(self) -> String {
        self.pick("開啟 Bellboard", "Open Bellboard")
    }

    pub fn settings(self) -> String {
        self.pick("設定…", "Settings…")
    }

    pub fn quit(self) -> String {
        self.pick("結束 Bellboard", "Quit Bellboard")
    }

    pub fn waiting(self, n: usize) -> String {
        match n {
            0 => self.pick("沒有 agent 在等你", "No agent is waiting for you"),
            1 => self.pick("1 個 agent 在等你", "1 agent is waiting for you"),
            _ => self.pick(format!("{n} 個 agent 在等你"), format!("{n} agents are waiting for you")),
        }
    }

    pub fn working(self, n: usize) -> String {
        self.pick(format!("{n} 個執行中"), format!("{n} working"))
    }

    pub fn update(self, version: &str) -> String {
        self.pick(format!("更新到 {version}…"), format!("Update to {version}…"))
    }

    /// "Claude Code · work   5 h 43%, 7 d 20% used"
    pub fn account(self, a: &AccountInfo) -> String {
        if !IS_READ.contains(&a.tool) {
            return account_name(a);
        }
        let limits: Vec<String> = a.usage.limits.iter().map(|l| self.limit(l)).collect();
        let says = match a.usage.signed_in {
            Some(false) => self.pick("未登入", "not signed in"),
            _ if limits.is_empty() => self.pick("未有用量", "use not known yet"),
            _ => self.pick(format!("已用 {}", limits.join("，")), format!("{} used", limits.join(", "))),
        };
        format!("{}   {says}", account_name(a))
    }

    fn limit(self, l: &Limit) -> String {
        let (n, zh, en) = if l.minutes.is_multiple_of(1440) { (l.minutes / 1440, "日", "d") } else { (l.minutes / 60, "小時", "h") };
        let models = if l.models.is_empty() { String::new() } else { format!("{} ", l.models) };
        self.pick(format!("{models}{n} {zh} {:.0}%", l.percent), format!("{models}{n} {en} {:.0}%", l.percent))
    }

    /// A session without a name goes by its folder.
    pub fn name(self, name: &str, cwd: &str, tool: &str) -> String {
        let folder = cwd.rsplit(['/', '\\']).find(|part| !part.is_empty());
        let tool = tool_name(tool);
        Some(name).filter(|n| !n.is_empty()).or(folder).unwrap_or(tool).to_string()
    }

    /// The title and the text of a notification.
    pub fn news(self, event: &Event) -> (String, String) {
        let name = self.name(&event.name, &event.cwd, event.tool);
        let title = match event.kind {
            EventKind::Waiting => self.pick(format!("「{name}」在等你"), format!("{name} is waiting for you")),
            EventKind::Finished => self.pick(format!("「{name}」完成了"), format!("{name} has finished")),
            EventKind::Ended => self.pick(format!("「{name}」已結束"), format!("{name} has ended")),
        };
        let tool = tool_name(event.tool);
        let text = if event.text.is_empty() { tool.to_string() } else { format!("{tool}: {}", event.text) };
        (title, text)
    }

    /// The same for a schedule of this name that did not run, or whose agent did not get its first message (`unsent`).
    pub fn not_run(self, name: &str, unsent: bool) -> (String, String) {
        let title = if unsent {
            self.pick(format!("「{name}」的第一則訊息沒有送出"), format!("The first message of {name} was not sent"))
        } else {
            self.pick(format!("「{name}」沒有執行"), format!("{name} did not run"))
        };
        (title, self.pick("原因在「設定」的「自動化」一頁。", "The reason is in Settings, under Automation."))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_line_about_an_account_says() {
        let limit = |minutes, percent| Limit { models: String::new(), minutes, percent, resets_at: None };
        let mut a = AccountInfo { id: "claude@work".into(), tool: "claude", name: "work".into(), chosen: true, ..Default::default() };
        (a.usage.email, a.usage.limits) = ("me@example.com".into(), vec![limit(300, 42.6), limit(10_080, 20.0)]);
        assert_eq!(Words { zh: false }.account(&a), "Claude Code · work   5 h 43%, 7 d 20% used");
        assert_eq!(Words { zh: true }.account(&a), "Claude Code · work   已用 5 小時 43%，7 日 20%");
        (a.name, a.usage.signed_in) = (String::new(), Some(false));
        assert_eq!(Words { zh: false }.account(&a), "Claude Code   not signed in");
    }

    #[test]
    fn what_a_notification_says() {
        let event = Event { at: 1, kind: EventKind::Waiting, key: "k".into(), tool: "codex", name: String::new(), cwd: r"C:\work\shop\".into(), text: "Run rm -rf dist?".into() };
        assert_eq!(Words { zh: false }.news(&event), ("shop is waiting for you".into(), "Codex: Run rm -rf dist?".into()));
        let done = Event { kind: EventKind::Finished, name: "修正登入".into(), text: String::new(), ..event };
        assert_eq!(Words { zh: true }.news(&done), ("「修正登入」完成了".into(), "Codex".into()));
    }

    #[test]
    fn what_a_notification_says_of_a_schedule() {
        let text = "The reason is in Settings, under Automation.";
        assert_eq!(Words { zh: false }.not_run("nightly", false), ("nightly did not run".into(), text.into()));
        assert_eq!(Words { zh: false }.not_run("nightly", true), ("The first message of nightly was not sent".into(), text.into()));
        let text = "原因在「設定」的「自動化」一頁。";
        assert_eq!(Words { zh: true }.not_run("整理筆記", false), ("「整理筆記」沒有執行".into(), text.into()));
        assert_eq!(Words { zh: true }.not_run("整理筆記", true), ("「整理筆記」的第一則訊息沒有送出".into(), text.into()));
    }
}
