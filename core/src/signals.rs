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
    /// When it last reported its state. One that does says nothing new with its bells.
    reported: Option<i64>,
    /// The last bell or notice that nobody has answered, and when it came.
    call: Option<(i64, String)>,
    /// Goes up with every new state, so that an answer can be meant for one of them.
    number: u64,
    /// Only for a plain terminal: the pid of the last agent that the board saw there, when it last did, and
    /// whether it still does.
    agent: Option<(u32, i64)>,
    there: bool,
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
    /// Listens to a piece of the output, which came `now`. Returns what the terminal has to answer, mostly
    /// nothing.
    pub fn hear(&mut self, bytes: &[u8], now: i64) -> Vec<u8> {
        let mut answer = vec![];
        for call in self.sequences(bytes) {
            let before = self.says();
            match call.strip_prefix("7501;") {
                Some(ask) if ask.trim() == "?" => {
                    self.reported = Some(now);
                    answer.extend(ANSWER);
                }
                Some(body) => {
                    self.reported = Some(now);
                    self.records.report(body, now);
                }
                None if call == RESET => self.records.clear(),
                None => {
                    if let Some(words) = if call == BELL { Some(String::new()) } else { notice(&call) } {
                        self.call = Some((now, words));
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

    /// The board has seen `now` who runs in a plain terminal: this agent, with its pid and when it began, or
    /// nobody. They come one after the other there, and what was said before this one began is not its word.
    pub fn runs(&mut self, now: i64, agent: Option<(u32, i64)>) {
        self.there = agent.is_some();
        let Some((pid, began)) = agent else { return };
        let last = self.agent.replace((pid, now));
        if last.is_some_and(|(last, _)| last == pid) {
            return;
        }
        // When it began is known in whole seconds. If the one before it was still there in that second, what came
        // up to then was most likely the word of that one. Later than that says nothing: an agent that was put
        // aside with Ctrl+Z can be there long after the next one has begun.
        let from = last.map_or(began, |(_, seen)| began.max(seen.min(began + 999)));
        self.records.forget_before(from);
        self.reported = self.reported.filter(|at| *at >= from);
        self.call = self.call.take().filter(|(at, _)| *at >= from);
        // Also when both have said the same.
        self.number += 1;
    }

    /// Whether the board saw an agent in this plain terminal when it last looked.
    pub fn has_agent(&self) -> bool {
        self.there
    }

    /// Someone has typed in the terminal.
    pub fn typed(&mut self, keys: &str) {
        // The terminal itself also sends things, such as "the window is in front now", and the
        // arrows and the mouse only look around.
        let looks = keys.len() > 1 && (keys.starts_with("\x1b[") || keys.starts_with("\x1bO"));
        if !looks && self.call.take().is_some() && self.reported.is_none() {
            self.number += 1;
        }
    }

    pub fn says(&self) -> Option<Says> {
        if self.reported.is_some() {
            let now = self.records.now()?;
            return Some(Says { state: now.state, need: now.need, text: now.text.clone(), number: self.number });
        }
        let (_, words) = self.call.as_ref()?;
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
        assert_eq!((l.hear(b"hello", 1), says(&l)), (vec![], None));
        l.hear(b"\x07", 1);
        assert_eq!(says(&l), Some((State::Blocked, None, String::new(), 1)));
        l.typed("\x1b[I");
        l.typed("\x1b[A");
        l.hear(b"more\x07", 1);
        assert_eq!(says(&l).unwrap().3, 1, "the same call");
        l.typed("y");
        assert_eq!(says(&l), None);
        l.hear(b"\x1b]9;Approval requested: ls\x07", 1);
        assert_eq!(says(&l), Some((State::Blocked, None, "Approval requested: ls".into(), 3)));
        l.typed("\x1b");
        assert_eq!(says(&l), None, "Esc is an answer");
    }

    #[test]
    fn a_program_that_reports_is_believed_and_answered() {
        let mut l = Listener::default();
        assert_eq!(l.hear(b"\x07\x1b]7501;?\x1b\\", 1), ANSWER);
        assert_eq!(says(&l), None, "the bell no longer counts");
        assert!(l.hear(b"\x1b]7501;state=working:app=codex\x1b\\", 1).is_empty());
        l.hear(b"\x1b]7501;state=blocked:app=codex:kind=permission\x07\x07", 1);
        let asked = says(&l).unwrap();
        assert_eq!((asked.0, asked.1), (State::Blocked, Some(Need::Permission)));
        l.typed("y");
        l.hear(b"\x1b]7501;state=blocked:app=codex:kind=permission\x07", 1);
        assert_eq!(says(&l).unwrap(), asked, "only the program says when it goes on");
        l.hear(b"\x1b]7501;state=working:app=codex\x1b\\\x1b]7501;state=blocked:app=codex:kind=permission\x1b\\", 1);
        assert!(says(&l).unwrap().3 > asked.3, "another question has another number");
        l.hear(b"\x1bc", 1);
        assert_eq!(says(&l), None, "a full reset");
    }

    /// One agent after the other runs in a plain terminal, and all that they say comes the same way.
    #[test]
    fn an_agent_does_not_answer_for_the_one_before_it() {
        const ASKS: &[u8] = b"\x1b]7501;state=blocked:app=codex:kind=permission\x1b\\";
        let mut l = Listener::default();
        l.hear(ASKS, 5_500);
        l.runs(6_000, Some((7, 5_000)));
        let first = says(&l).expect("said before the board saw it for the first time");
        l.runs(7_000, None);
        l.runs(8_000, Some((7, 5_000)));
        assert_eq!(says(&l), Some(first.clone()), "one look did not find it");
        l.runs(10_000, Some((8, 9_000)));
        assert_eq!(says(&l), None, "the next one has said nothing");

        l.hear(ASKS, 11_000);
        l.runs(12_000, Some((8, 9_000)));
        let second = says(&l).unwrap();
        l.hear(ASKS, 15_000);
        l.runs(16_000, Some((9, 14_000)));
        let third = says(&l).unwrap();
        assert!(first.3 < second.3 && second.3 < third.3, "the same words from another agent are another question");

        l.hear(b"\x1b]7501;state=blocked:app=codex:id=part/1\x1b\\", 17_000);
        l.hear(b"\x1b]7501;state=working:app=codex\x1b\\", 21_000);
        l.runs(22_000, Some((10, 20_000)));
        assert_eq!(says(&l).unwrap().0, State::Working, "nor for a part of the one before it");

        // When it began is known in whole seconds. The one before it was still seen in the same second.
        l.hear(ASKS, 30_500);
        l.runs(30_700, Some((10, 20_000)));
        l.runs(31_500, Some((11, 30_000)));
        assert_eq!(says(&l), None);
    }

    /// One is put aside with Ctrl+Z, another one is started, and then the first one is ended.
    #[test]
    fn an_agent_that_began_beside_the_one_before_it_keeps_its_question() {
        let mut l = Listener::default();
        l.runs(9_000, Some((7, 5_000)));
        l.hear(b"\x1b]7501;state=blocked:app=codex:kind=permission\x1b\\", 15_000);
        l.runs(20_000, Some((7, 5_000)));
        l.runs(23_000, Some((8, 10_000)));
        assert_eq!(says(&l).map(|says| says.0), Some(State::Blocked), "it still waits for its answer");
    }

    #[test]
    fn a_bell_counts_after_an_agent_that_reported() {
        let mut l = Listener::default();
        l.hear(b"\x1b]7501;state=working:app=codex\x1b\\\x1b]7501;state=clear\x1b\\", 5_000);
        l.runs(6_000, Some((7, 4_000)));
        l.hear(b"\x07", 9_000);
        l.runs(10_000, Some((8, 8_000)));
        assert_eq!(says(&l).map(|says| says.0), Some(State::Blocked), "the next one does not report");
        l.typed("y");
        assert_eq!(says(&l), None);
        l.hear(b"\x07", 11_000);
        l.runs(12_000, Some((9, 11_500)));
        assert_eq!(says(&l), None, "a bell from before it began");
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
            pieces.iter().for_each(|p| drop(listener.hear(p.as_bytes(), 1)));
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
