//! What a program itself says about its state: the open Program Status Protocol, OSC 7501.
//! Codex, Antigravity, Copilot and others send it to any terminal that knows it.
//! <https://www.superlogical.com/rex/docs/build/program-status>
//!
//! Everything in a report comes from a program and is not trusted: a report that breaks a rule or
//! a limit is left out as a whole.

use serde::Serialize;

/// The answer to a program that asks whether this terminal knows the protocol.
pub const ANSWER: &[u8] = b"\x1b]7501;?:states=idle,working,done,blocked,error:kinds=permission,question,auth\x1b\\";
const MAX_RECORDS: usize = 256;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    Idle,
    Working,
    Done,
    Blocked,
    Error,
}

/// What a blocked program needs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Need {
    Permission,
    Question,
    Auth,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Record {
    /// Empty for the program itself, a path for one of its parts.
    id: String,
    /// When it was reported.
    at: i64,
    pub state: State,
    pub need: Option<Need>,
    pub text: String,
}

/// The records of one terminal, the one that changed last at the end.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Records(Vec<Record>);

impl Records {
    /// Takes what stands between `7501;` and the end of the sequence, which came `now`.
    pub fn report(&mut self, body: &str, now: i64) {
        let mut pairs: Vec<(&str, &str)> = vec![];
        for (key, value) in body.split(':').filter_map(|pair| pair.split_once('=')) {
            let (key, value) = (key.trim(), value.trim());
            let fine = !key.is_empty() && key.bytes().all(|b| b.is_ascii_lowercase()) && value.bytes().all(|b| b.is_ascii_alphanumeric() || b"_.,+/=-".contains(&b));
            if fine && key.len() > 16 {
                return;
            }
            if fine {
                pairs.push((key, value));
            }
        }
        let get = |key: &str| pairs.iter().rev().find(|(k, _)| *k == key).map(|(_, v)| *v);
        let id = get("id").unwrap_or("");
        if get("id").is_some() && !is_id(id) {
            return;
        }
        let state = match get("state") {
            Some("clear") => {
                self.0.retain(|r| !(id.is_empty() || r.id == id || r.id.strip_prefix(id).is_some_and(|rest| rest.starts_with('/'))));
                return;
            }
            Some("idle") => State::Idle,
            Some("working") => State::Working,
            Some("done") => State::Done,
            Some("blocked") => State::Blocked,
            Some("error") => State::Error,
            _ => return,
        };
        let need = match get("kind").filter(|_| state == State::Blocked) {
            Some("permission") => Some(Need::Permission),
            Some("question") => Some(Need::Question),
            Some("auth") => Some(Need::Auth),
            _ => None,
        };
        let (Some(text), Some(_)) = (line(get("msg"), 2732), line(get("title"), 256)) else { return };
        self.0.retain(|r| r.id != id);
        self.0.push(Record { id: id.into(), at: now, state, need, text });
        if self.0.len() > MAX_RECORDS {
            self.0.remove(0);
        }
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }

    pub fn forget_before(&mut self, from: i64) {
        self.0.retain(|r| r.at >= from);
    }

    /// The one thing to show for the whole terminal: what stops it, or else the program itself.
    pub fn now(&self) -> Option<&Record> {
        let own = self.0.iter().find(|r| r.id.is_empty());
        let one = |state: State| own.filter(|r| r.state == state).or_else(|| self.0.iter().find(|r| r.state == state));
        self.0.iter().find(|r| r.state == State::Blocked).or_else(|| one(State::Working)).or(own).or(self.0.last())
    }
}

fn is_id(id: &str) -> bool {
    let part = |p: &str| (1..=32).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_alphanumeric() || b"_.+-".contains(&b));
    id.len() <= 128 && id.split('/').count() <= 8 && id.split('/').all(part)
}

/// One line of text, which is sent as base64. `None` when it breaks a rule.
fn line(value: Option<&str>, longest: usize) -> Option<String> {
    let Some(value) = value else { return Some(String::new()) };
    if value.len() > longest {
        return None;
    }
    let text = String::from_utf8(base64(value)?).ok()?;
    if text.chars().any(char::is_control) {
        return None;
    }
    // Characters that cannot be seen, and those that turn the direction of the text around.
    let hidden = |c: &char| matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}');
    Some(text.chars().filter(|c| !hidden(c)).collect::<String>().trim().to_string())
}

fn base64(text: &str) -> Option<Vec<u8>> {
    let digits = text.trim_end_matches('=');
    if text.len() - digits.len() > 2 || digits.len() % 4 == 1 {
        return None;
    }
    let (mut bytes, mut bits, mut count) = (vec![], 0u32, 0);
    for c in digits.bytes() {
        let digit = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        };
        bits = bits << 6 | u32::from(digit);
        count += 6;
        if count >= 8 {
            count -= 8;
            bytes.push((bits >> count) as u8);
        }
    }
    Some(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn after(reports: &[&str]) -> Records {
        let mut records = Records::default();
        reports.iter().for_each(|r| records.report(r, 1));
        records
    }

    fn now(reports: &[&str]) -> Option<(State, Option<Need>, String)> {
        after(reports).now().map(|r| (r.state, r.need, r.text.clone()))
    }

    #[test]
    fn what_codex_and_antigravity_really_send() {
        assert_eq!(now(&["state=idle:app=codex", "state=working:app=codex"]), Some((State::Working, None, String::new())));
        assert_eq!(now(&["state=working:app=codex", "state=blocked:app=codex:kind=permission"]), Some((State::Blocked, Some(Need::Permission), String::new())));
        assert_eq!(now(&["state=blocked:app=codex:kind=question:id=startup/update"]), Some((State::Blocked, Some(Need::Question), String::new())));
        let trust = "state=blocked:kind=permission:app=antigravity:msg=VHJ1c3QgdGhpcyBmb2xkZXI/";
        assert_eq!(now(&["state=blocked:kind=auth:app=antigravity:msg=U2lnbiBpbiByZXF1aXJlZA==", trust]), Some((State::Blocked, Some(Need::Permission), "Trust this folder?".into())));
    }

    #[test]
    fn a_blocked_part_counts_before_the_program_itself() {
        let parts = ["state=blocked:id=b:kind=question", "state=working", "state=working:id=a/x"];
        assert_eq!(now(&parts).unwrap().0, State::Blocked);
        assert_eq!(now(&[&parts[..], &["state=clear:id=b"]].concat()).unwrap().0, State::Working);
        assert_eq!(now(&["state=idle", "state=working:id=a"]).unwrap().0, State::Working, "one of its workers is busy");
        assert_eq!(now(&["state=done", "state=idle:id=a"]).unwrap().0, State::Done);
        assert_eq!(now(&["state=blocked", "state=working:id=a", "state=blocked:id=c:kind=auth"]).unwrap().1, None, "the first one that asked");
    }

    #[test]
    fn a_report_replaces_its_record_and_clear_takes_what_is_below() {
        assert_eq!(now(&["state=blocked:kind=auth:msg=aGk=", "state=blocked"]), Some((State::Blocked, None, String::new())));
        let build = ["state=blocked:id=build/test", "state=blocked:id=build", "state=done:id=builder"];
        assert_eq!(now(&[&build[..], &["state=clear:id=build"]].concat()).unwrap().0, State::Done, "builder is not below build");
        assert_eq!(now(&[&build[..], &["state=clear"]].concat()), None);
    }

    #[test]
    fn small_mistakes_are_forgiven() {
        assert_eq!(now(&["later=1: state = blocked :nonsense:=x:kind=wish:state=working:state=blocked"]), Some((State::Blocked, None, String::new())));
        assert_eq!(now(&["state=blocked:msg=aGk"]).unwrap().2, "hi", "padding is optional");
        assert_eq!(now(&["state=blocked:msg=5L2g5aW9"]).unwrap().2, "你好");
        assert_eq!(now(&["state=working", "state=paused"]).unwrap().0, State::Working, "a state from later is not idle");
        assert_eq!(now(&["state=working", "kind=auth"]).unwrap().0, State::Working);
    }

    #[test]
    fn bad_reports_are_left_out_as_a_whole() {
        let long = format!("state=blocked:msg={}", "YWFh".repeat(700));
        let deep = format!("state=blocked:id={}", ["a"; 9].join("/"));
        for bad in ["state=blocked:msg=a*b=:x=1:msg=YQ=a", "state=blocked:msg=YQpi", "state=blocked:msg=/w==", "state=blocked:id=a//b", "state=blocked:id=", &long, &deep] {
            assert_eq!(now(&["state=working", bad]).unwrap().0, State::Working, "{}", &bad[..bad.len().min(60)]);
        }
        let hidden = "state=blocked:msg=YeKArmI="; // "a", U+202E which turns the direction, "b"
        assert_eq!(now(&[hidden]).unwrap().2, "ab");
    }

    #[test]
    fn many_records_do_not_fill_the_memory() {
        let mut records = Records::default();
        records.report("state=blocked:id=first", 1);
        (0..1000).for_each(|i| records.report(&format!("state=working:id=w{i}"), 1));
        assert_eq!(records.0.len(), MAX_RECORDS);
        assert_eq!(records.now().unwrap().state, State::Working);
    }
}
