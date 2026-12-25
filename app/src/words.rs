//! The few words that are shown outside the window. All others are in web/i18n.js.

use bellboard_core::attention::{Event, EventKind};
use bellboard_core::tools::by_id;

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

    /// A session without a name goes by its folder.
    pub fn name(self, name: &str, cwd: &str, tool: &str) -> String {
        let folder = cwd.rsplit(['/', '\\']).find(|part| !part.is_empty());
        let tool = by_id(tool).map_or(tool, |t| t.name);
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
        let tool = by_id(event.tool).map_or(event.tool, |t| t.name);
        let text = if event.text.is_empty() { tool.to_string() } else { format!("{tool}: {}", event.text) };
        (title, text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_notification_says() {
        let event = Event { at: 1, kind: EventKind::Waiting, key: "k".into(), tool: "codex", name: String::new(), cwd: r"C:\work\shop\".into(), text: "Run rm -rf dist?".into() };
        assert_eq!(Words { zh: false }.news(&event), ("shop is waiting for you".into(), "Codex: Run rm -rf dist?".into()));
        let done = Event { kind: EventKind::Finished, name: "修正登入".into(), text: String::new(), ..event };
        assert_eq!(Words { zh: true }.news(&done), ("「修正登入」完成了".into(), "Codex".into()));
    }
}
