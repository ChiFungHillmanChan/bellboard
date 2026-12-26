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
/// Every way to ask one. A colour is asked for in a string, and that has two ways to end. For the page's
/// terminal the second one ends at its ESC already, and here at the backslash. So a question that is cut
/// between these two bytes, just when the page comes or goes, can get two answers or none. That is rare
/// enough to leave.
///
/// So is this: a question can get no answer when the app gives up a page that is too slow. It is one in a piece that
/// had gone to the page, and that the page's terminal had not come to when it heard of that; or that this terminal
/// refused, as too much waited there already; or that went to a page which has crashed or was loaded again. The app
/// did not answer it, because a page was there, and in its new picture the page answers no old questions. For that
/// the page has to be further behind than the app allows (its `AHEAD_MOST`) and to say nothing for 3 s. A program that
/// asks and then waits is hit only when its question is in the very piece that goes beyond that limit: otherwise it
/// has written on after asking. A question is not lost while the page leaves in time, nor after it has left, and
/// none is ever answered twice because of this.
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
            let next = begun(self.open, byte).or_else(|| match self.open {
                _ if byte == ESC => begun(&[], ESC),
                [_, .., ESC] => begun(&[ESC], byte),
                _ => None,
            });
            self.open = match next {
                Some((_, Some(query))) => {
                    heard.push((at + 1, query));
                    &[]
                }
                Some((open, None)) => open,
                None => &[],
            };
        }
        heard
    }
}

/// What is begun with this byte after `open`, if any question goes on like that, and the question when that
/// is the whole of it. The byte is compared first: most sequences are no question and end the search there.
fn begun(open: &[u8], byte: u8) -> Option<(&'static [u8], Option<Query>)> {
    let (question, query) = QUESTIONS.iter().find(|(question, _)| question.get(open.len()) == Some(&byte) && question.starts_with(open))?;
    let (begun, rest) = question.split_at(open.len() + 1);
    Some((begun, rest.is_empty().then_some(*query)))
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

    /// Questions, parts of them and other sequences in any order, cut anywhere: it finds what a plain search
    /// finds in the whole.
    #[test]
    fn it_finds_what_a_plain_search_finds() {
        let mut seed = 0x2545_f491_4f6c_dd1d_u64;
        let mut below = |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 32) as usize % n
        };
        let others = ["\x1b", "\x1b\x1b", "\\", "\x07", "a", "6n", "一", "\r\n", "\x1b[31m", "\x1b[38;5;114m", "\x1b[0m", "\x1b[6;1H", "\x1b[?1004l", "\x1b[?25h", "\x1b[>1u", "\x1b]0;title\x07", "\x1b]10;#fff\x1b\\"];
        let (mut found, mut cut) = (0, 0);
        for _ in 0..5_000 {
            let mut whole = vec![];
            for _ in 0..below(12) {
                let question = QUESTIONS[below(QUESTIONS.len())].0;
                match below(3) {
                    0 => whole.extend(question),
                    1 => {
                        let from = below(question.len());
                        whole.extend(&question[from..=from + below(question.len() - from)]);
                    }
                    _ => whole.extend(others[below(others.len())].bytes()),
                }
            }
            let at = |start: usize| QUESTIONS.iter().find(|(question, _)| whole[start..].starts_with(question)).map(|(question, query)| (start + question.len(), *query));
            let expected: Vec<_> = (0..whole.len()).filter_map(at).collect();
            let (mut queries, mut heard, mut from) = (Queries::default(), vec![], 0);
            while from < whole.len() {
                let to = from + 1 + below((whole.len() - from).min(9));
                heard.extend(queries.hear(&whole[from..to]).into_iter().map(|(end, query)| (from + end, query)));
                cut += usize::from(!queries.open.is_empty());
                from = to;
            }
            assert_eq!(heard, expected, "{:?}", String::from_utf8_lossy(&whole));
            found += heard.len();
        }
        assert!(found > 5_000 && cut > 5_000, "{found} questions, {cut} cuts inside of something");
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
