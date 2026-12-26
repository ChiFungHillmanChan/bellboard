//! How a program tells its terminal that it needs someone. The good way is a report of its state
//! (see `status`). The old ways are the bell, and a notice with words in it.
//! An agent needs no change and no setting to be heard.

use crate::scroll::switched;
use crate::status::{Need, Records, State, ANSWER};
use serde::Serialize;

/// Longer than any notice. The rest of a longer one is left out.
const MAX: usize = 4_096;
/// The mode in which a paste stands between two marks.
const PASTES: u16 = 2004;
/// These two can never be the text of a command, which starts with a number.
const BELL: &str = "bell";
const RESET: &str = "reset";

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum At {
    #[default]
    Text,
    /// After ESC.
    Escape,
    /// ESC [ and what follows, up to its last letter.
    Control,
    /// ESC ] and what follows: the title, colours, links and notices.
    Command,
    /// The same kind of string for something else (DCS, SOS, PM, APC).
    Other,
}

/// Listens to everything one program writes. Output comes in pieces that can end anywhere.
#[derive(Debug, Default)]
pub struct Listener {
    at: At,
    /// Inside a string, after an ESC that may end it.
    ending: bool,
    /// What the open string or ESC [ holds up to now.
    command: Vec<u8>,
    /// It has switched on pasting in brackets.
    pastes: bool,
    records: Records,
    /// It reports its state, so its bells say nothing new.
    reports: bool,
    /// The last bell or notice that nobody has answered.
    call: Option<String>,
    /// Goes up with every new state, so that an answer can be meant for one of them.
    number: u64,
}

/// What the program in a terminal says about itself.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Says {
    pub state: State,
    pub need: Option<Need>,
    pub text: String,
    pub number: u64,
}

impl Listener {
    /// Listens to a piece of the output. Returns what the terminal has to answer, mostly nothing.
    pub fn hear(&mut self, bytes: &[u8]) -> Vec<u8> {
        let mut answer = vec![];
        for call in self.sequences(bytes) {
            let before = self.says();
            match call.strip_prefix("7501;") {
                Some(ask) if ask.trim() == "?" => {
                    self.reports = true;
                    answer.extend(ANSWER);
                }
                Some(body) => {
                    self.reports = true;
                    self.records.report(body);
                }
                None if call == RESET => self.records.clear(),
                None => {
                    if let Some(words) = if call == BELL { Some(String::new()) } else { notice(&call) } {
                        self.call = Some(words);
                    }
                }
            }
            let after = self.says();
            if before != after {
                self.number += 1;
            }
        }
        answer
    }

    /// Someone has typed in the terminal.
    pub fn typed(&mut self, keys: &str) {
        // The terminal itself also sends things, such as "the window is in front now", and the
        // arrows and the mouse only look around.
        let looks = keys.len() > 1 && (keys.starts_with("\x1b[") || keys.starts_with("\x1bO"));
        if !looks && self.call.take().is_some() && !self.reports {
            self.number += 1;
        }
    }

    pub fn says(&self) -> Option<Says> {
        if self.reports {
            let now = self.records.now()?;
            return Some(Says { state: now.state, need: now.need, text: now.text.clone(), number: self.number });
        }
        let words = self.call.as_ref()?;
        Some(Says { state: State::Blocked, need: None, text: words.clone(), number: self.number })
    }

    /// Whether a text can be given to the program as one piece, between two marks. Without that, every
    /// character is a key of its own, and a new line in it is Enter.
    pub fn pastes(&self) -> bool {
        self.pastes
    }

    /// The bells and the commands in this piece.
    fn sequences(&mut self, bytes: &[u8]) -> Vec<String> {
        let mut calls = vec![];
        for &b in bytes {
            let string = matches!(self.at, At::Command | At::Other);
            if string && (b == 0x07 || (self.ending && b == b'\\')) {
                if self.at == At::Command {
                    calls.push(String::from_utf8_lossy(&self.command).into_owned());
                }
                self.at = At::Text;
            } else if string && b == 0x1b {
                self.ending = true;
            } else if string && !self.ending {
                if self.command.len() < MAX {
                    self.command.push(b);
                }
            } else if string || self.at == At::Escape {
                // An ESC inside a string that does not end it begins something new.
                self.ending = false;
                self.command.clear();
                self.at = match b {
                    b'[' => At::Control,
                    b']' => At::Command,
                    b'P' | b'X' | b'^' | b'_' => At::Other,
                    0x1b => At::Escape,
                    b'c' => {
                        self.pastes = false;
                        calls.push(RESET.into());
                        At::Text
                    }
                    _ => At::Text,
                };
            } else if b == 0x1b {
                self.at = At::Escape;
            } else if self.at == At::Control {
                if (0x40..=0x7e).contains(&b) {
                    self.at = At::Text;
                    if let Some((_, on)) = switched(&self.command, b).into_iter().rfind(|(mode, _)| *mode == PASTES) {
                        self.pastes = on;
                    }
                } else if self.command.len() < MAX {
                    self.command.push(b);
                }
            } else if b == 0x07 {
                calls.push(BELL.into());
            }
        }
        calls
    }
}

/// `9;words`, `777;notify;title;words` and `99;options;words` are notices.
fn notice(text: &str) -> Option<String> {
    let (number, rest) = text.split_once(';')?;
    let words = match number {
        // Windows terminals use "9;4;…" and other numbers for progress bars and folders.
        "9" if rest.split(';').next().is_some_and(|w| !w.is_empty() && w.chars().all(|c| c.is_ascii_digit())) => return None,
        "9" => rest,
        "777" => rest.strip_prefix("notify;")?.rsplit(';').find(|w| !w.is_empty())?,
        "99" => rest.split_once(';')?.1,
        _ => return None,
    };
    let words: String = words.chars().filter(|c| !c.is_control()).collect();
    Some(words.trim().to_string()).filter(|w| !w.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every call, one after the other.
    fn heard(pieces: &[&str]) -> Vec<String> {
        let mut listener = Listener::default();
        let calls = pieces.iter().flat_map(|p| listener.sequences(p.as_bytes()));
        calls.filter_map(|c| if c == BELL { Some(String::new()) } else { notice(&c) }).collect()
    }

    fn says(listener: &Listener) -> Option<(State, Option<Need>, String, u64)> {
        listener.says().map(|s| (s.state, s.need, s.text, s.number))
    }

    #[test]
    fn a_bell_counts_until_someone_types() {
        let mut l = Listener::default();
        assert_eq!((l.hear(b"hello"), says(&l)), (vec![], None));
        l.hear(b"\x07");
        assert_eq!(says(&l), Some((State::Blocked, None, String::new(), 1)));
        l.typed("\x1b[I");
        l.typed("\x1b[A");
        l.hear(b"more\x07");
        assert_eq!(says(&l).unwrap().3, 1, "the same call");
        l.typed("y");
        assert_eq!(says(&l), None);
        l.hear(b"\x1b]9;Approval requested: ls\x07");
        assert_eq!(says(&l), Some((State::Blocked, None, "Approval requested: ls".into(), 3)));
        l.typed("\x1b");
        assert_eq!(says(&l), None, "Esc is an answer");
    }

    #[test]
    fn a_program_that_reports_is_believed_and_answered() {
        let mut l = Listener::default();
        assert_eq!(l.hear(b"\x07\x1b]7501;?\x1b\\"), ANSWER);
        assert_eq!(says(&l), None, "the bell no longer counts");
        assert!(l.hear(b"\x1b]7501;state=working:app=codex\x1b\\").is_empty());
        l.hear(b"\x1b]7501;state=blocked:app=codex:kind=permission\x07\x07");
        let asked = says(&l).unwrap();
        assert_eq!((asked.0, asked.1), (State::Blocked, Some(Need::Permission)));
        l.typed("y");
        l.hear(b"\x1b]7501;state=blocked:app=codex:kind=permission\x07");
        assert_eq!(says(&l).unwrap(), asked, "only the program says when it goes on");
        l.hear(b"\x1b]7501;state=working:app=codex\x1b\\\x1b]7501;state=blocked:app=codex:kind=permission\x1b\\");
        assert!(says(&l).unwrap().3 > asked.3, "another question has another number");
        l.hear(b"\x1bc");
        assert_eq!(says(&l), None, "a full reset");
    }

    #[test]
    fn a_bell_and_the_three_kinds_of_notice() {
        assert_eq!(heard(&["working\x07done"]), [""]);
        assert_eq!(heard(&["\x1b]9;Approval requested: ls\x07"]), ["Approval requested: ls"]);
        assert_eq!(heard(&["\x1b]777;notify;Codex;它在等你\x1b\\"]), ["它在等你"]);
        assert_eq!(heard(&["\x1b]99;i=1:d=1;Ready\x1b\\"]), ["Ready"]);
    }

    #[test]
    fn what_only_looks_like_a_call() {
        assert_eq!(heard(&["\x1b]0;title\x07\x1b]8;;https://x.test\x07link\x1b]8;;\x07"]), [""; 0], "this BEL only ends the title");
        assert_eq!(heard(&["\x1b]9;4;1;50\x07", "\x1b]9;9;/w\x1b\\", "\x1b]777;precmd\x07", "\x1b]52;c;aGk=\x07"]), [""; 0]);
        assert_eq!(heard(&["\x1bP+q544e\x07more\x1b\\"]), [""; 0]);
        assert_eq!(heard(&["\x1b[31mred\x1b[0m\x1b[?25h"]), [""; 0]);
    }

    #[test]
    fn a_call_can_be_cut_anywhere() {
        let whole = "a\x1b[1mb\x1b]9;need you\x1b\\c\x07";
        for i in 0..whole.len() {
            for j in i..whole.len() {
                assert_eq!(heard(&[&whole[..i], &whole[i..j], &whole[j..]]), ["need you", ""], "cut at {i} and {j}");
            }
        }
    }

    #[test]
    fn whether_the_program_takes_a_paste_as_one_piece() {
        let after = |pieces: &[&str]| {
            let mut listener = Listener::default();
            pieces.iter().for_each(|p| drop(listener.hear(p.as_bytes())));
            listener.pastes()
        };
        assert!(!after(&[]) && !after(&["hello"]));
        assert!(after(&["\x1b[?2004h"]) && after(&["\x1b[?1049;2004h\x1b[?25l\x1b[1mhi"]));
        assert!(!after(&["\x1b[?2004h", "\x1b[?2004l"]) && !after(&["\x1b[?2004h", "\x1bc"]), "off again");
        assert!(!after(&["\x1b[2004h"]) && !after(&["\x1b[?12004h"]) && !after(&["\x1b[?2004$p"]) && !after(&["\x1b]0;[?2004h\x07"]), "something else");
        let whole = "a\x1b[?2004hb";
        for i in 0..whole.len() {
            assert!(after(&[&whole[..i], &whole[i..]]), "cut at {i}");
        }
        assert!(after(&["\x1b[", &"1".repeat(1_000_000), "m\x1b[?2004h"]), "after one that is far too long");
    }

    #[test]
    fn a_string_that_never_ends_does_not_fill_the_memory() {
        let mut listener = Listener::default();
        for _ in 0..100 {
            assert!(listener.sequences(&[b"\x1b]9;", &[b'x'; 10_000][..]].concat()).is_empty());
        }
        assert!(listener.command.capacity() <= 2 * MAX);
        let calls = listener.sequences(b"\x1b\\\x07");
        assert_eq!(calls.iter().map(String::len).collect::<Vec<_>>(), [MAX, BELL.len()]);
    }
}
