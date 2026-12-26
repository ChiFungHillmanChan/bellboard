//! What a program asks its terminal and then waits for: where the cursor is, what kind of terminal this
//! is, its colours, and whether it is in front. The page answers while it shows the terminal, and the app
//! while no page does. These are a terminal's own housekeeping. What a tool asks the user is on the screen
//! and never in these codes, and nothing here answers it.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Query {
    Cursor,
    Device,
    /// The second kind of that question, which asks for the version too.
    Device2,
    /// The colour of the text.
    Fore,
    /// The colour of the background.
    Back,
    /// It wants to hear whether it is in front, now and whenever that changes.
    Focus,
}

const ESC: u8 = 0x1b;
/// Every way to ask one. A colour is asked for in a string, and that has two ways to end.
const QUESTIONS: [(&[u8], Query); 10] = [
    (b"\x1b[6n", Query::Cursor),
    (b"\x1b[c", Query::Device),
    (b"\x1b[0c", Query::Device),
    (b"\x1b[>c", Query::Device2),
    (b"\x1b[>0c", Query::Device2),
    (b"\x1b]10;?\x07", Query::Fore),
    (b"\x1b]10;?\x1b\\", Query::Fore),
    (b"\x1b]11;?\x07", Query::Back),
    (b"\x1b]11;?\x1b\\", Query::Back),
    (b"\x1b[?1004h", Query::Focus),
];

/// Listens to everything one program writes. Output comes in pieces that can end anywhere.
#[derive(Debug, Default)]
pub struct Queries {
    /// The beginning of a question that is not complete: a part of `QUESTIONS`, so nothing of the output
    /// is copied.
    open: &'static [u8],
}

impl Queries {
    /// The questions in this piece, each with the number of bytes of it after which the question is complete.
    pub fn hear(&mut self, bytes: &[u8]) -> Vec<(usize, Query)> {
        let mut heard = vec![];
        for (at, &byte) in bytes.iter().enumerate() {
            if self.open.is_empty() && byte != ESC {
                continue;
            }
            // An ESC that does not go on as the end of one question can be the beginning of another.
            let last = if self.open.ends_with(&[ESC]) { &self.open[self.open.len() - 1..] } else { &[] };
            self.open = [self.open, last, &[]].into_iter().find_map(|open| begun(open, byte)).unwrap_or_default();
            if let Some((_, query)) = QUESTIONS.iter().find(|(question, _)| *question == self.open) {
                heard.push((at + 1, *query));
                self.open = &[];
            }
        }
        heard
    }
}

/// What is begun with this byte after `open`, if any question goes on like that.
fn begun(open: &[u8], byte: u8) -> Option<&'static [u8]> {
    let goes_on = |question: &&[u8]| question.strip_prefix(open).is_some_and(|rest| rest.first() == Some(&byte));
    QUESTIONS.iter().map(|(question, _)| *question).find(goes_on).map(|question| &question[..=open.len()])
}

/// What the page's terminal answers as well. The colours are those of `web/term.js`. `cursor`: its row and
/// its column, both counted from 1.
pub fn answer(query: Query, cursor: (u16, u16)) -> Vec<u8> {
    match query {
        Query::Cursor => return format!("\x1b[{};{}R", cursor.0, cursor.1).into(),
        Query::Device => &b"\x1b[?1;2c"[..],
        Query::Device2 => b"\x1b[>0;276;0c",
        Query::Fore => b"\x1b]10;rgb:f2f2/f2f2/f7f7\x1b\\",
        Query::Back => b"\x1b]11;rgb:1c1c/1c1c/1e1e\x1b\\",
        // Nobody looks. The page tells it when that changes.
        Query::Focus => b"\x1b[O",
    }
    .to_vec()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_questions_and_their_answers() {
        let mut a = Queries::default();
        assert_eq!(a.hear(b"hi\x1b[6n"), vec![(6, Query::Cursor)]);
        assert_eq!(a.hear(b"\x1b[c\x1b[>0c"), vec![(3, Query::Device), (8, Query::Device2)]);
        assert_eq!(a.hear(b"\x1b[0c\x1b[>c"), vec![(4, Query::Device), (8, Query::Device2)]);
        assert_eq!(a.hear(b"\x1b["), vec![]);
        assert_eq!(a.hear(b"6n"), vec![(2, Query::Cursor)], "cut in two");
        assert_eq!(a.hear(b"\x1b[?6n\x1b[5n\x1b[1;2c"), vec![], "none of these is one of ours");
        assert_eq!(a.hear(b"\x1b]10;?\x07\x1b]11;?\x1b\\"), vec![(7, Query::Fore), (15, Query::Back)]);
        assert_eq!(a.hear(b"\x1b[?1004h"), vec![(8, Query::Focus)]);
        for (query, says) in [
            (Query::Cursor, &b"\x1b[3;14R"[..]),
            (Query::Device, b"\x1b[?1;2c"),
            (Query::Device2, b"\x1b[>0;276;0c"),
            (Query::Fore, b"\x1b]10;rgb:f2f2/f2f2/f7f7\x1b\\"),
            (Query::Back, b"\x1b]11;rgb:1c1c/1c1c/1e1e\x1b\\"),
            (Query::Focus, b"\x1b[O"),
        ] {
            assert_eq!(answer(query, (3, 14)), says, "{query:?}");
        }
    }

    #[test]
    fn what_only_looks_like_a_question() {
        for other in ["6n", "[6n", "\x1b6n", "\x1b[6m", "\x1b[16n", "\x1b[6;1n", "\x1b[1c", "\x1b[>1c", "\x1b[=c", "\x1b[?1004l", "\x1b[?1004$p", "\x1b[?10040h", "\x1b[?u", "\x1b[>0q", "\x1b]12;?\x07", "\x1b]10;#fff\x07", "\x1b]10;?x\x07"] {
            assert_eq!(Queries::default().hear(other.as_bytes()), vec![], "{other:?}");
        }
        // An echo of an answer is no question, or it would never end.
        for query in [Query::Cursor, Query::Device, Query::Device2, Query::Fore, Query::Back, Query::Focus] {
            assert_eq!(Queries::default().hear(&answer(query, (6, 6))), vec![], "{query:?}");
        }
    }

    /// What does not go on as a question can still be the beginning of one.
    #[test]
    fn a_question_right_after_half_of_another() {
        for half in ["\x1b", "\x1b[", "\x1b[>", "\x1b[?100", "\x1b]10;?", "\x1b]10;?\x1b", "\x1b\x1b"] {
            for question in ["\x1b[6n", "\x1b]11;?\x1b\\"] {
                let heard = Queries::default().hear(format!("{half}{question}").as_bytes());
                assert_eq!(heard.iter().map(|(at, _)| *at).collect::<Vec<_>>(), [half.len() + question.len()], "{half:?} {question:?}");
            }
        }
        // This ESC can only belong to one of the two.
        assert_eq!(Queries::default().hear(b"\x1b]10;?\x1b[6n"), vec![(10, Query::Cursor)]);
    }

    #[test]
    fn a_question_can_be_cut_anywhere() {
        let whole = "a\x1b[6nb\x1b[c\x1b[>0c\x1b[1m\x1b]10;?\x07\x1b]11;?\x1b\\c\x1b[?1004h一";
        let all = Queries::default().hear(whole.as_bytes());
        assert_eq!(all.len(), 6);
        for i in 0..=whole.len() {
            for j in i..=whole.len() {
                let mut queries = Queries::default();
                let mut heard = vec![];
                for (from, to) in [(0, i), (i, j), (j, whole.len())] {
                    heard.extend(queries.hear(&whole.as_bytes()[from..to]).into_iter().map(|(at, query)| (from + at, query)));
                }
                assert_eq!(heard, all, "cut at {i} and {j}");
            }
        }
    }

    /// It hears every piece of output of every terminal.
    #[test]
    fn a_piece_without_a_question_takes_no_memory() {
        let mut queries = Queries::default();
        for piece in [&b"\x1b[31mred\x1b[0m \x1b]0;title\x07"[..], &[b'x'; 65_536], b"\x1b[?100"] {
            assert_eq!(queries.hear(piece).capacity(), 0);
        }
    }
}
