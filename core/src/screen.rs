//! What a terminal of this app shows now, and whether a text that was typed into it stands alone on
//! the tool's input line. Only then may Enter be pressed: on anything else it could answer a question
//! or send words that the user did not write.

use std::num::NonZeroU16;

/// More characters than anyone types. A longer text belongs in a file.
pub const LONGEST: usize = 20_000;
/// The input line is this near to the last row that is not empty.
const NEAR: usize = 14;
/// A tool may show a longer text than this, or one of several lines, as a short note.
const FOLDED: usize = 200;
/// What the tools draw before the place to type.
const MARKS: [char; 5] = ['>', '❯', '›', '»', '▌'];
/// The sides of a box around it.
const SIDES: [char; 4] = ['│', '┃', '║', '|'];

/// The text without anything that a terminal would take for a key or a command.
pub fn clean(text: &str) -> String {
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let mut text: String = text.chars().filter(|c| matches!(c, '\n' | '\t') || !matches!(c, '\0'..='\x1f' | '\x7f' | '\u{9b}')).collect();
    text.truncate(text.trim_end().len());
    text
}

/// What to write so that the tool has the text on its input line. Never with Enter at the end.
/// `pastes`: see `Listener::pastes`.
pub fn keys(text: &str, pastes: bool) -> Result<Vec<u8>, &'static str> {
    match pastes {
        true => Ok(format!("\x1b[200~{text}\x1b[201~").into_bytes()),
        false if text.contains('\n') => Err("oneLine"),
        false => Ok(text.into()),
    }
}

/// What a terminal shows after it was sent these bytes: its rows from top to bottom, without the
/// spaces at their ends.
pub fn rows(bytes: &[u8], cols: u16, rows: u16) -> Vec<String> {
    let size = |n| NonZeroU16::new(n).unwrap_or(NonZeroU16::MIN);
    let mut terminal = vt100::Parser::new(size(rows), size(cols), 0);
    terminal.process(bytes);
    terminal.screen().rows(0, cols).map(|row| row.trim_end().to_string()).collect()
}

/// Whether exactly this text stands on the tool's input line, and nothing else. The lowest input line
/// decides: what stands above it was sent before.
pub fn typed_alone(rows: &[String], text: &str) -> bool {
    let end = rows.iter().rposition(|row| !row.trim().is_empty()).map_or(0, |last| last + 1);
    let rows = &rows[end.saturating_sub(NEAR)..end];
    let Some((at, first)) = input_line(rows) else { return false };
    let below = &rows[at + 1..];
    let border = below.iter().position(|row| is_border(row));
    // What stands in the input. In a box that is everything. Without one an empty row ends it, after
    // as many others as belong to the text.
    let shown = |mut empty: usize| {
        let mut shown = first.to_string();
        for row in below[..border.unwrap_or(below.len())].iter().map(|row| inside(row)) {
            if row.is_empty() && border.is_none() {
                if empty == 0 {
                    break;
                }
                empty -= 1;
            }
            shown = shown + " " + row;
        }
        shown
    };
    // Where a line is broken, and with how many spaces, is the tool's own way to draw it.
    let bare = |text: &str| text.chars().filter(|c| !c.is_whitespace()).collect::<String>();
    // A note has no empty rows, whatever the text has.
    let note = || shown(0).trim_end().strip_prefix("[Pasted ").and_then(|rest| rest.strip_suffix(']')).is_some_and(|rest| !rest.contains(']'));
    let empty = text.lines().filter(|line| line.trim().is_empty()).count();
    bare(&shown(empty)) == bare(text) || ((text.contains('\n') || text.chars().count() > FOLDED) && note())
}

/// Whether the tool shows a numbered list to choose from where its input line would be. In such a list
/// Enter takes the choice that is marked, and a digit takes another one.
pub fn offers_choice(rows: &[String]) -> bool {
    input_line(rows).is_some_and(|(_, first)| {
        let rest = first.trim_start_matches(|c: char| c.is_ascii_digit());
        rest.len() < first.len() && rest.strip_prefix('.').is_some_and(|rest| rest.starts_with(char::is_whitespace))
    })
}

/// The lowest input line, and what stands after its mark.
fn input_line(rows: &[String]) -> Option<(usize, &str)> {
    rows.iter().enumerate().rev().find_map(|(at, row)| {
        let rest = inside(row).strip_prefix(MARKS)?;
        (rest.is_empty() || rest.starts_with(char::is_whitespace)).then(|| (at, rest.trim_start()))
    })
}

/// A row without the sides of a box around it.
fn inside(row: &str) -> &str {
    row.trim_matches(|c: char| c.is_whitespace() || SIDES.contains(&c))
}

/// A rule, or the top or bottom of a box. A row that has only the two sides of a box is not one, but an
/// empty row in it: what stands below that is still in the box.
fn is_border(row: &str) -> bool {
    let row = inside(row);
    !row.is_empty() && row.chars().filter(|c| !c.is_whitespace()).all(|c| matches!(c, '\u{2500}'..='\u{257f}'))
}

#[cfg(test)]
mod tests {
    use super::*;

    const RULE: &str = "────────────────────────────────────────────────────────────────────────────────────────────────────";

    // What the real tools drew in a terminal of 100 columns and 30 rows, without the empty rows at the
    // end. The folder, the model and the plan are replaced.

    /// Claude Code 2.1.358. The words on the input line are a suggestion that nobody has typed.
    const CLAUDE_EMPTY: &[&str] = &[
        " ▐▛███▛█   Claude Code v2.1.358",
        "▝▜██████▀  Model with medium effort · Plan",
        " ▝▝   ▝▝   /tmp/demo",
        "",
        "",
        RULE,
        "❯ Try \"write a test for main.rs\"",
        RULE,
        "  ⏵⏵ auto mode on (shift+tab to cycle) · ← for agents",
    ];
    const CLAUDE_TYPED: &[&str] = &[
        " ▐▛███▛█   Claude Code v2.1.358",
        "▝▜██████▀  Model with medium effort · Plan",
        " ▝▝   ▝▝   /tmp/demo",
        "",
        "",
        RULE,
        "❯ hello there",
        RULE,
        "  ⏵⏵ auto mode on (shift+tab to cycle)",
    ];
    /// The first choice is No.
    const CLAUDE_TRUST: &[&str] = &[
        "",
        RULE,
        " Trust this folder?",
        "",
        " /tmp/demo",
        "",
        " Files here can run code without asking. Learn more: https://code.claude.com/docs/en/permissions",
        "",
        " ❯ No, exit",
        "   Yes, I trust this folder",
        "",
        " enter to confirm · esc to cancel",
    ];
    /// Codex 0.177.3: a suggestion, and dots that move also over the input line.
    const CODEX_EMPTY: &[&str] = &[
        "╭─────────────────────────────────────────────────╮",
        "│ ✨ Update available! 0.177.3 -> 0.180.0         │",
        "│ Run npm install -g @openai/codex to update.     │",
        "│                                                 │",
        "│ See full release notes:                         │",
        "│ https://github.com/openai/codex/releases/latest │",
        "╰─────────────────────────────────────────────────╯",
        "",
        "",
        "  >_ OpenAI Codex (v0.177.3)",
        "     /tmp/demo",
        "",
        "  To get started, describe a task or try one of these commands:",
        "",
        "  /init - create an AGENTS.md file with instructions for Codex",
        "  /status - show current session configuration",
        "  /permissions - choose what Codex is allowed to do",
        "  /model - choose what model and reasoning effort to use",
        "  /review - review any changes and find issues",
        "",
        "",
        "",
        "",
        "",
        "",
        "                                  ⢀     ⠁                 ⠂             ⠄          ⠄",
        "» Ask Codex to do anything⡀                                  ⠈                      ⠁   ⠈       ⠁",
        "      ⠠⢀         ⠄  ⠠     ⠄         ⠠        ⢀ ⢀     ⡀                                         ⠠",
        "  model effort · /tmp/demo",
        "  ← for agents · ? for shortcuts                                          ⚠ 2 warnings · f2 to view",
    ];
    const CODEX_TYPED: &[&str] = &[
        "╭─────────────────────────────────────────────────╮",
        "│ ✨ Update available! 0.177.3 -> 0.180.0         │",
        "│ Run npm install -g @openai/codex to update.     │",
        "│                                                 │",
        "│ See full release notes:                         │",
        "│ https://github.com/openai/codex/releases/latest │",
        "╰─────────────────────────────────────────────────╯",
        "",
        "",
        "  >_ OpenAI Codex (v0.177.3)",
        "     /tmp/demo",
        "",
        "  To get started, describe a task or try one of these commands:",
        "",
        "  /init - create an AGENTS.md file with instructions for Codex",
        "  /status - show current session configuration",
        "  /permissions - choose what Codex is allowed to do",
        "  /model - choose what model and reasoning effort to use",
        "  /review - review any changes and find issues",
        "",
        "",
        "",
        "",
        "",
        "",
        "",
        "» hello there",
        "",
        "  model effort · /tmp/demo",
        "                                                                          ⚠ 2 warnings · f2 to view",
    ];
    /// Enter would install the newer version.
    const CODEX_NEWER: &[&str] = &[
        "",
        "  Update available · 0.177.3 → 0.180.0",
        "  Release notes: https://github.com/openai/codex/releases/latest",
        "",
        "› 1. Update now (runs `npm install -g @openai/codex`)",
        "  2. Skip",
        "  3. Skip until next version",
        "",
        "  enter continue · esc skip",
    ];
    const CODEX_TRUST: &[&str] = &[
        "",
        "  Folder access",
        "  /tmp/demo/sub",
        "",
        "  Note: You’re in a subdirectory of a Git project. Trusting will apply to the repository root:",
        "  /tmp/demo",
        "",
        "  Trust this folder? Codex can read, edit, and run files here, subject to your permission",
        "  settings. Folder settings can run code automatically, even without a model request. Continue",
        "  only if you trust these files. Your trust decision will be saved.",
        "",
        "› 1. Trust and continue",
        "  2. Back to Agent Command Center",
        "",
        "  enter continue · esc back · ⌃c quit",
    ];
    /// Antigravity. The first choice is Yes.
    const ANTIGRAVITY_TRUST: &[&str] = &[
        "Accessing workspace:",
        "",
        "/tmp/demo",
        "",
        "Do you trust the contents of this project?",
        "",
        "Antigravity CLI requires permission to read, edit, and execute files here.",
        "",
        "> Yes, I trust this folder",
        "  No, exit",
        "",
        "  ↑/↓ Navigate · enter Confirm",
        "                                                                           auto · Model · high",
    ];

    /// The whole screen of 30 rows.
    fn screen(shown: &[&str]) -> Vec<String> {
        (0..30).map(|row| shown.get(row).copied().unwrap_or_default().to_string()).collect()
    }

    #[test]
    fn cleaning() {
        assert_eq!(clean("a\r\nb\rc\x1b[201~\x07\td  \n"), "a\nb\nc[201~\td");
        assert_eq!(clean("\u{9b}201~a\x7fb\0\n \t\r\n"), "201~ab");
        assert_eq!(clean(" 你好，\n\n  é👩‍💻 "), " 你好，\n\n  é👩‍💻");
        assert_eq!(keys("hi", true).unwrap(), b"\x1b[200~hi\x1b[201~");
        assert_eq!(keys("a\nb", true).unwrap(), b"\x1b[200~a\nb\x1b[201~");
        assert_eq!(keys("hi", false).unwrap(), b"hi");
        assert_eq!(keys("a\nb", false), Err("oneLine"));
    }

    #[test]
    fn alone_on_the_input_line() {
        let boxed = ["╭────────╮", "│ > hello there │", "╰────────╯", "  ? for shortcuts"].map(String::from);
        assert!(typed_alone(&boxed, "hello  there"));
        assert!(!typed_alone(&boxed, "hello"), "more is typed than was sent");
        let wrapped = ["│ > fix the tests in │", "│   the core please  │", "╰──╯"].map(String::from);
        assert!(typed_alone(&wrapped, "fix the tests in the core please"));
        let dialog = ["Do you want to proceed?", "❯ 1. Yes", "  2. No, and tell Claude what to do differently"].map(String::from);
        assert!(!typed_alone(&dialog, "yes"));
        assert!(!typed_alone(&dialog, "1"));
        let pasted = ["> [Pasted text #1 +3 lines]"].map(String::from);
        assert!(typed_alone(&pasted, "a\nb\nc\nd"));
        assert!(!typed_alone(&pasted, "short"));
        assert!(typed_alone(&pasted, &"long ".repeat(41)));
    }

    #[test]
    fn a_paste_note_stands_alone_too() {
        let long = "a\nb\nc\nd";
        let is = |rows: &[&str]| typed_alone(&screen(rows), long);
        assert!(is(&["› [Pasted Content 1234 chars]", "", "  model"]));
        assert!(is(&["│ > [Pasted text #1 │", "│   +3 lines] │"]), "a narrow terminal breaks the note");
        assert!(!is(&["> [Pasted text #1 +3 lines] and more"]));
        assert!(!is(&["> [Pasted text #1 +3 lines][Pasted text #2 +3 lines]"]));
        assert!(!is(&["> see [Pasted text #1 +3 lines]"]));
    }

    #[test]
    fn everything_in_the_box_counts() {
        let is = |rows: &[&str], text| typed_alone(&screen(rows), text);
        let ruled = ["────", "❯ first part", "", "  second part", "────", "  hints"];
        let sides = ["╭─────────────╮", "│ > first part │", "│              │", "│   second part │", "╰─────────────╯", "  hints"];
        for boxed in [ruled, sides] {
            assert!(!is(&boxed, "first part"), "more stands in the box than was sent: {boxed:#?}");
            assert!(!is(&boxed, "second part") && !is(&boxed, "first part\n\nsecond"));
            assert!(is(&boxed, "first part\n\nsecond part"), "{boxed:#?}");
        }
        assert!(!is(&["────", "❯ sent now", "", "", "  a draft from before", "────"], "sent now"));
    }

    #[test]
    fn without_a_box_the_text_says_how_many_empty_rows_it_has() {
        let is = |rows: &[&str], text| typed_alone(&screen(rows), text);
        let two = ["» first part", "", "  second part", "", "  model · /tmp/demo"];
        assert!(is(&two, "first part\n\nsecond part"));
        assert!(!is(&two, "first part\n\nsecond"));
        assert!(is(&two, "first part\n \t\nsecond part"), "nobody can see what stands in an empty row");
        let three = ["» a", "", "", "  b", "", "  c", "", "  model · /tmp/demo"];
        assert!(is(&three, "a\n\n\nb\n\nc"));
        assert!(!is(&three, "a\n\nb\n\nc"), "it ends after b, at a row that the text does not have");
        let fewer = ["» a", "", "  b", "", "  c", "", "  model · /tmp/demo"];
        assert!(!is(&fewer, "a\n\n\nb\n\nc"), "one row less than the text has, so what is below the input is read too");
        assert!(is(&["› [Pasted Content 1234 chars]", "", "  model"], "a\n\nb"), "a note has no empty rows, whatever the text has");
    }

    #[test]
    fn the_lowest_input_line_decides() {
        let is = |rows: &[&str], text| typed_alone(&screen(rows), text);
        assert!(!is(&["> hello", "", "❯ 1. Yes", "  2. No"], "hello"), "what was sent before is above the question");
        assert!(is(&["> hello", "", "● Hi.", "", "> bye"], "bye"));
        assert!(!is(&["> hello", "", "● Hi.", "", ">"], "hello"), "it was sent already");
        assert!(!is(&["hello"], "hello") && !is(&[], "hello"), "there is no input line");
        assert!(!is(&["❯hello"], "hello") && is(&["❯\u{a0}hello"], "hello"), "a space follows the mark");
        let far: Vec<&str> = std::iter::once("> hello").chain(["", "x"].into_iter().cycle().take(14)).collect();
        assert!(!is(&far, "hello") && is(&far[..13], "hello"), "the input line is near the end");
    }

    #[test]
    fn what_the_real_tools_show() {
        for typed in [CLAUDE_TYPED, CODEX_TYPED] {
            assert!(typed_alone(&screen(typed), "hello there"), "{typed:#?}");
            assert!(!typed_alone(&screen(typed), "hello") && !typed_alone(&screen(typed), "hello there you"));
            assert!(!offers_choice(&screen(typed)));
        }
        for empty in [CLAUDE_EMPTY, CODEX_EMPTY] {
            assert!(!typed_alone(&screen(empty), "hello there"), "{empty:#?}");
            assert!(!offers_choice(&screen(empty)));
        }
        for question in [CLAUDE_TRUST, CODEX_NEWER, CODEX_TRUST, ANTIGRAVITY_TRUST] {
            for text in ["hello there", "hello", "1", "y", "yes", "No", "a\nb"] {
                assert!(!typed_alone(&screen(question), text), "{text}: {question:#?}");
            }
        }
    }

    #[test]
    fn a_list_to_choose_from() {
        assert!(offers_choice(&screen(CODEX_NEWER)) && offers_choice(&screen(CODEX_TRUST)));
        let is = |rows: &[&str]| offers_choice(&screen(rows));
        assert!(is(&["│ ❯ 12. Something │"]));
        let long: Vec<&str> = std::iter::once("› 1. First").chain(std::iter::repeat_n("  9. More", 20)).collect();
        assert!(is(&long), "a list can be longer than the end of the screen that is looked at for a text");
        assert!(!is(&["> 1. Before", "", "> now"]), "the lowest one decides");
        assert!(!is(&["> 3 tests"]) && !is(&["> 1.5 times"]) && !is(&["  1. No mark"]) && !is(&[">"]) && !is(&[]));
    }

    #[test]
    fn the_rows_of_a_screen() {
        let drawn = "old\r\nold\x1b[2J\x1b[3;3H\x1b[1;31m❯\x1b[0m\u{a0}hi   \x1b[1;1H\x1b[2Knew\x1b[4;1H一二三四五六";
        assert_eq!(rows(drawn.as_bytes(), 10, 5), ["new", "", "  ❯\u{a0}hi", "一二三四五", "六"]);
        assert_eq!(rows(b"1\r\n2\r\n3\r\n4", 10, 3), ["2", "3", "4"], "the last rows, not the first");
        assert_eq!(rows(b"first\x1b[?1049h\x1b[Hsecond", 10, 2), ["second", ""]);
        assert_eq!(rows(b"first\x1b[?1049hsecond\x1b[?1049l", 10, 2), ["first", ""]);
        assert_eq!(rows(b"ab", 0, 0).len(), 1, "a terminal that has no size yet");
    }

    /// A program can write anything, and a terminal can be very small.
    #[test]
    fn nothing_that_is_written_can_stop_it() {
        const PARTS: &[&str] = &[
            "a", "一", "👩‍💻", "e\u{301}", "\u{301}", "\r", "\n", "\t", "\x08", "\x1b7", "\x1b8", "\x1bM", "\x1bc", "\x1b[H", "\x1b[99;99H", "\x1b[0;0H", "\x1b[2;3r", "\x1b[r", "\x1b[3L",
            "\x1b[3M", "\x1b[4P", "\x1b[4@", "\x1b[5X", "\x1b[J", "\x1b[1J", "\x1b[2J", "\x1b[3J", "\x1b[K", "\x1b[1K", "\x1b[9S", "\x1b[9T", "\x1b[A", "\x1b[9B", "\x1b[9C", "\x1b[D", "\x1b[0G", "\x1b[0d", "\x1b[7b",
            "\x1b[?1049h", "\x1b[?1049l", "\x1b[?6h", "\x1b[?6l", "\x1b[65535;65535H", "\x1b[65535C", "\x1b[38;5m", "\x1b]0;x\x07", "\u{9b}", "\u{fe0f}",
        ];
        let mut number: u32 = 1;
        for (cols, height) in [(1, 1), (1, 5), (2, 2), (3, 1), (7, 4), (80, 24)] {
            for _ in 0..300 {
                let written: String = (0..60)
                    .map(|_| {
                        number = number.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                        PARTS[(number >> 16) as usize % PARTS.len()]
                    })
                    .collect();
                assert_eq!(rows(written.as_bytes(), cols, height).len(), usize::from(height), "{written:?}");
            }
        }
    }
}
