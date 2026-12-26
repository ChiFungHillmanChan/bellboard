//! The last bytes that a terminal wrote, for whoever looks at it later.

use std::collections::{BTreeMap, VecDeque};

/// Some thousands of lines, and many times what a tool writes to draw its whole screen.
pub const KEEP: usize = 512 * 1024;
/// Longer than any sequence that a tool really writes.
const LONGEST: usize = 64;

#[derive(Default)]
pub struct Scroll {
    bytes: VecDeque<u8>,
    before: Before,
    dropped: bool,
}

impl Scroll {
    pub fn push(&mut self, bytes: &[u8]) {
        self.bytes.extend(bytes);
        let over = self.bytes.len().saturating_sub(KEEP);
        self.dropped |= over > 0;
        for byte in self.bytes.drain(..over) {
            self.before.pass(byte);
        }
    }

    /// Everything that is kept, for an empty terminal.
    pub fn copy(&self) -> Vec<u8> {
        let mut all = self.before.again();
        let (first, rest) = self.bytes.as_slices();
        all.extend_from_slice(first);
        all.extend_from_slice(rest);
        all
    }

    /// Whether the beginning is lost.
    pub fn dropped(&self) -> bool {
        self.dropped
    }
}

/// The modes that a sequence switches, and whether it switches them on. `body` is what stands between
/// ESC [ and the `last` letter.
pub(crate) fn switched(body: &[u8], last: u8) -> Vec<(u16, bool)> {
    let Some(modes) = body.strip_prefix(b"?").filter(|_| matches!(last, b'h' | b'l')) else { return vec![] };
    String::from_utf8_lossy(modes).split(';').filter_map(|mode| Some((mode.parse().ok()?, last == b'h'))).collect()
}

/// What the lost beginning had switched on: the second screen, the mouse, pasting in brackets. A tool
/// says so once, at its start. Without the last one, a text of several lines that the user pastes
/// would be sent line by line.
#[derive(Default)]
struct Before {
    modes: BTreeMap<u16, bool>,
    /// The sequence that the cut goes through, up to the cut.
    open: Vec<u8>,
}

impl Before {
    fn pass(&mut self, byte: u8) {
        match (self.open.as_slice(), byte) {
            (_, 0x1b) => self.open = vec![byte],
            ([], _) => {}
            ([_], b'[') => self.open.push(byte),
            ([_], b'c') => *self = Before::default(),
            ([_, _, ..], 0x20..=0x3f) if self.open.len() < LONGEST => self.open.push(byte),
            (open, _) => {
                self.modes.extend(open.strip_prefix(b"\x1b[").map(|body| switched(body, byte)).unwrap_or_default());
                self.open.clear();
            }
        }
    }

    fn again(&self) -> Vec<u8> {
        let modes = self.modes.iter().map(|(mode, on)| format!("\x1b[?{mode}{}", if *on { 'h' } else { 'l' }));
        [modes.collect::<String>().as_bytes(), &self.open].concat()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_newest_bytes() {
        let mut s = Scroll::default();
        s.push(&vec![b'a'; KEEP]);
        s.push(b"xyz");
        let all = s.copy();
        assert_eq!(all.len(), KEEP);
        assert!(all.ends_with(b"xyz"));
        assert!(s.dropped());
    }

    #[test]
    fn a_short_one_is_whole() {
        let mut s = Scroll::default();
        s.push(b"hello");
        assert_eq!(s.copy(), b"hello");
        assert!(!s.dropped());
    }

    /// A tool says such things once, at its start.
    #[test]
    fn what_was_switched_on_before_the_cut_is_still_on() {
        let mut s = Scroll::default();
        s.push(b"\x1b[?1049h\x1b[?2004;1004h\x1b[?25l\x1b[2J\x1b[31mhello\x1b[?1004l\x1b]0;?7h\x07");
        s.push(&vec![b'a'; KEEP]);
        let all = s.copy();
        let before = String::from_utf8_lossy(&all[..all.len() - KEEP]).into_owned();
        assert_eq!(before, "\x1b[?25l\x1b[?1004l\x1b[?1049h\x1b[?2004h");
        s.push(b"\x1bc");
        s.push(&vec![b'a'; KEEP]);
        assert_eq!(s.copy().len(), KEEP, "a full reset switches everything off");
    }

    #[test]
    fn the_cut_can_go_through_the_middle_of_a_sequence() {
        let start = b"\x1b[?2004hx";
        for cut in 1..=start.len() {
            let mut s = Scroll::default();
            s.push(start);
            s.push(&vec![b'a'; KEEP - start.len() + cut]);
            let all = s.copy();
            assert!(all.starts_with(b"\x1b[?2004h"), "cut after {cut}");
            assert_eq!(all.len(), KEEP + cut.min(start.len() - 1), "cut after {cut}: nothing twice");
        }
    }

    #[test]
    fn it_never_grows_past_its_size() {
        let mut s = Scroll::default();
        for _ in 0..100 {
            s.push(&[&b"\x1b["[..], &[b'1'; 65_536][..]].concat());
        }
        assert!(s.copy().len() < KEEP + 100);
        assert!(s.bytes.capacity() < 3 * KEEP);
    }
}
