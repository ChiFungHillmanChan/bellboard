//! What a terminal of this app shows now, and whether a text that was typed into it stands alone on
//! the tool's input line. Only then may Enter be pressed: on anything else it could answer a question
//! or send words that the user did not write.

use std::num::NonZeroU16;
use std::panic::{catch_unwind, AssertUnwindSafe};

/// More characters than anyone types. A longer text belongs in a file.
pub const LONGEST: usize = 20_000;
/// The input line is this near to the last row that is not empty.
const NEAR: usize = 14;
/// A tool may show a longer text than this, or one of several lines, as a short note.
const FOLDED: usize = 200;
/// What the tools draw before the place to type.
const MARKS: [char; 5] = ['>', '❯', '›', '»', '▌'];
/// The sides of a box around it, and what the borders of a box with sides begin with.
const SIDES: [char; 4] = ['│', '┃', '║', '|'];
const CORNERS: [char; 8] = ['╭', '╰', '┌', '└', '┏', '┗', '╔', '╚'];
/// How the tools begin the note that stands for a longer text.
const NOTE: &str = "[Pasted ";

/// The text without anything that a terminal would take for a key or a command.
pub fn clean(text: &str) -> String {
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let mut text: String = text.chars().filter(|c| matches!(c, '\n' | '\t') || !matches!(c, '\0'..='\x1f' | '\x7f' | '\u{9b}')).collect();
    text.truncate(text.trim_end().len());
    text
}

/// What to write so that the tool has the text on its input line. Never with Enter at the end.
/// `pastes`: see `Listener::pastes`. Without it every character is a key, and Tab would choose something.
pub fn keys(text: &str, pastes: bool) -> Result<Vec<u8>, &'static str> {
    match pastes {
        true => Ok(format!("\x1b[200~{text}\x1b[201~").into_bytes()),
        false if text.contains('\n') => Err("oneLine"),
        false => Ok(text.replace('\t', " ").into()),
    }
}

/// What a terminal shows now. It has to get everything that the terminal writes, from the start: a tool
/// draws only what changes, so its input line can be older than anything that a `Scroll` still keeps.
pub struct Screen {
    terminal: vt100::Parser,
    /// `vt100` panics at some rare output, like an emoji that becomes wide in the last column and is
    /// written over later. The terminal goes on, and nobody may take what is left here for its screen.
    lost: bool,
}

impl Screen {
    pub fn new(cols: u16, rows: u16) -> Self {
        Screen { terminal: vt100::Parser::new(size(rows), size(cols), 0), lost: false }
    }

    pub fn feed(&mut self, bytes: &[u8]) {
        self.change(|terminal| terminal.process(bytes));
    }

    pub fn resize(&mut self, cols: u16, rows: u16) {
        if self.terminal.screen().size() == (size(rows), size(cols)) {
            return;
        }
        // The tool draws everything again now, so a lost picture can begin again.
        match self.lost {
            true => *self = Screen::new(cols, rows),
            false => self.change(|terminal| terminal.set_size(size(rows), size(cols))),
        }
    }

    fn change(&mut self, change: impl FnOnce(&mut vt100::Parser)) {
        self.lost = self.lost || catch_unwind(AssertUnwindSafe(|| change(&mut self.terminal))).is_err();
    }

    /// Its rows from top to bottom, without the spaces at their ends. All of them are empty when the
    /// picture is lost.
    pub fn rows(&self) -> Vec<String> {
        let screen = self.terminal.screen();
        screen.rows(0, screen.size().1.get()).map(|row| if self.lost { String::new() } else { row.trim_end().to_string() }).collect()
    }

    /// Where the next character goes: its row and its column, both counted from 1.
    pub fn cursor(&self) -> (u16, u16) {
        let (row, col) = self.terminal.screen().cursor_position();
        (row + 1, col + 1)
    }
}

/// No smaller than a terminal gets from `Pty::resize`. In a single column a wide character stops `vt100`.
fn size(n: u16) -> NonZeroU16 {
    NonZeroU16::MIN.saturating_add(n.max(2) - 1)
}

/// What a terminal of this size shows after these bytes, when they are all that it ever got.
pub fn rows(bytes: &[u8], cols: u16, rows: u16) -> Vec<String> {
    let mut screen = Screen::new(cols, rows);
    screen.feed(bytes);
    screen.rows()
}

/// Whether exactly this text stands on the tool's input line, and nothing else. For a longer text the
/// tool's note of it is enough, so this is only for a text that was just typed.
pub fn typed_alone(rows: &[String], text: &str) -> bool {
    let long = text.contains('\n') || text.chars().count() > FOLDED;
    input(rows).is_some_and(|input| input.is(text) || (long && input.is_note()))
}

/// Why nothing may be typed on this screen, if so. `unsent`: the text stands there already, from an
/// earlier try.
pub fn refuses(rows: &[String], text: &str) -> Option<&'static str> {
    let input = input(rows);
    if input.as_ref().is_some_and(|input| input.is(text)) {
        return Some("unsent");
    }
    if offers_choice(rows) {
        return Some("asking");
    }
    match input.and_then(|input| input.shown(0)) {
        None => Some("noLine"),
        // Of another text: nobody can see which.
        Some(shown) if shown.contains(NOTE) => Some("taken"),
        Some(_) => None,
    }
}

/// Whether the lowest row with a mark is a choice in a numbered list. In such a list Enter takes the
/// choice that is marked, and a digit takes another one.
fn offers_choice(rows: &[String]) -> bool {
    rows.iter().rev().find_map(|row| marked(inside(row))).is_some_and(|first| {
        let rest = first.trim_start_matches(|c: char| c.is_ascii_digit());
        rest.len() < first.len() && rest.strip_prefix('.').is_some_and(|rest| rest.starts_with(char::is_whitespace))
    })
}

/// The place to type.
struct Input<'a> {
    /// The input line without its mark, and what is below it: in a box down to the border, and else down
    /// to the end of the screen.
    rows: Vec<&'a str>,
    boxed: bool,
}

/// The input line is the first row in the lowest box, or without a box the lowest row with a mark. What
/// was sent before stands above it. A line of the text can have a mark too, but it is indented.
fn input(rows: &[String]) -> Option<Input<'_>> {
    let end = rows.iter().rposition(|row| !row.trim().is_empty())? + 1;
    let at = rows.iter().rposition(|row| marked(inside(row)).is_some())?;
    let bottom = (at..end).find(|&row| is_border(&rows[row]));
    let start = match bottom {
        Some(_) => rows[..at].iter().rposition(|row| is_border(row)).map_or(0, |top| top + 1),
        None => (0..=at).rev().filter(|&row| marked(&rows[row]).is_some()).min_by_key(|&row| indent(&rows[row]))?,
    };
    let sides = bottom.is_some_and(|row| rows[row].starts_with(CORNERS));
    let mut own: Vec<&str> = rows[start..bottom.unwrap_or(end)].iter().map(|row| if sides { without_sides(row) } else { row }).collect();
    // The beginning of a long text can be out of sight. Then the first row is some line of it.
    if bottom.is_some() && indent(own[0]) > 1 {
        return None;
    }
    own[0] = marked(own[0])?;
    (end - start <= NEAR).then_some(Input { rows: own, boxed: bottom.is_some() })
}

impl Input<'_> {
    fn is(&self, text: &str) -> bool {
        // Where a line is broken, and with how many spaces, is the tool's own way to draw it.
        let bare = |text: &str| text.chars().filter(|c| !c.is_whitespace()).collect::<String>();
        let empty = text.lines().filter(|line| line.trim().is_empty()).count();
        self.shown(empty).is_some_and(|shown| bare(&shown) == bare(text))
    }

    /// A note has no empty rows, whatever the text has.
    fn is_note(&self) -> bool {
        self.shown(0).is_some_and(|shown| shown.trim().strip_prefix(NOTE).and_then(|rest| rest.strip_suffix(']')).is_some_and(|rest| !rest.contains(']')))
    }

    /// What stands in the input. In a box that is everything. Without one an empty row ends it, after as
    /// many others as belong to the text. Nothing when there is another mark below: that is a list which
    /// has opened there, and it gets the keys.
    fn shown(&self, mut empty: usize) -> Option<String> {
        let mut shown = String::new();
        let mut rows = self.rows.iter();
        for row in rows.by_ref() {
            if !self.boxed && row.trim().is_empty() {
                if empty == 0 {
                    break;
                }
                empty -= 1;
            }
            shown = shown + " " + row;
        }
        rows.all(|row| marked(inside(row)).is_none()).then_some(shown)
    }
}

/// What stands after the mark, in a row that begins with one.
fn marked(row: &str) -> Option<&str> {
    let rest = row.trim_start().strip_prefix(MARKS)?;
    (rest.is_empty() || rest.starts_with(char::is_whitespace)).then(|| rest.trim_start())
}

fn indent(row: &str) -> usize {
    row.chars().take_while(|c| c.is_whitespace()).count()
}

/// A row without anything that could be a side of a box.
fn inside(row: &str) -> &str {
    row.trim_matches(|c: char| c.is_whitespace() || SIDES.contains(&c))
}

/// A row of a box that has sides, without them. The text in it can begin or end with such a character.
fn without_sides(row: &str) -> &str {
    let row = row.trim();
    let row = row.strip_prefix(SIDES).unwrap_or(row);
    row.strip_suffix(SIDES).unwrap_or(row)
}

/// A rule, or the top or bottom of a box, also with a title in it. It begins in the first column. No line
/// of a text does: the side of the box or the place of the mark is before it.
fn is_border(row: &str) -> bool {
    row.chars().take_while(|c| matches!(c, '\u{2500}'..='\u{257f}') && !SIDES.contains(c)).count() > 1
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

    /// Antigravity 1.6.4. The words on the input line are a hint that nobody has typed.
    const ANTIGRAVITY_EMPTY: &[&str] = &[
        "",
        "      ▄▀▀▄        Antigravity CLI 1.6.4",
        "     ▀▀▀▀▀▀       user@example.com (Plan)",
        "    ▀▀▀▀▀▀▀▀      Model (High)",
        "   ▄▀▀    ▀▀▄     /tmp/demo",
        "  ▄▀▀      ▀▀▄",
        "",
        "",
        " ┃ Introducing a new model",
        " ┃ A line about that model.",
        " ┃ esc to dismiss",
        RULE,
        "> Auto mode: edits & safe commands auto-approved (shift+tab to cycle)",
        RULE,
        "? for shortcuts                                                            auto · Model · high",
    ];
    const ANTIGRAVITY_TYPED: &[&str] = &[
        "",
        "      ▄▀▀▄        Antigravity CLI 1.6.4",
        "     ▀▀▀▀▀▀       user@example.com (Plan)",
        "    ▀▀▀▀▀▀▀▀      Model (High)",
        "   ▄▀▀    ▀▀▄     /tmp/demo",
        "  ▄▀▀      ▀▀▄",
        "",
        "",
        " ┃ Introducing a new model",
        " ┃ A line about that model.",
        " ┃ esc to dismiss",
        RULE,
        "> hello there",
        RULE,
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
        assert_eq!(keys("a\tb", true).unwrap(), b"\x1b[200~a\tb\x1b[201~");
        assert_eq!(keys("a\tb", false).unwrap(), b"a b", "as a key it would complete a word or change the mode");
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
        assert!(is(&["╭─────────────────╮", "│ > [Pasted text #1 │", "│   +3 lines] │", "╰─────────────────╯"]), "a narrow terminal breaks the note");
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
        let first = ["»", "  a", "", "  model · /tmp/demo"];
        assert!(is(&first, "\na") && !is(&first, "\n\na"), "an empty line can stand beside the mark");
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

    /// Each text as it is drawn by a tool with a rule above and below, by one with a whole box, and by one
    /// without any.
    fn drawn(lines: &[&str]) -> [Vec<String>; 3] {
        let with = |mark: &str| lines.iter().enumerate().map(|(at, line)| format!("{}{line}", if at == 0 { mark } else { "  " })).collect::<Vec<_>>();
        let ruled = [vec![RULE.to_string()], with("❯ "), vec![RULE.to_string(), "  hints".to_string()]].concat();
        let sides = with("> ").iter().map(|row| format!("│ {row:<40} │")).collect();
        let boxed = [vec![format!("╭{}╮", "─".repeat(42))], sides, vec![format!("╰{}╯", "─".repeat(42)), "  hints".to_string()]].concat();
        let bare = [with("» "), vec![String::new(), "  model · /tmp/demo".to_string()]].concat();
        [ruled, boxed, bare]
    }

    #[test]
    fn a_line_of_a_draft_is_not_the_input_line() {
        for draft in [&["remove everything", "> hello"][..], &["remove everything", "", "> hello"], &["one", "> two", "> hello"], &["one", "────", "> hello"]] {
            for shown in drawn(draft) {
                assert!(!typed_alone(&shown, "hello"), "a draft with a quote just begun, and then the message: {shown:#?}");
                assert!(typed_alone(&shown, &draft.join("\n")), "{shown:#?}");
            }
        }
    }

    #[test]
    fn a_text_can_look_like_an_input_line_or_a_box() {
        for text in ["see this:\n> quoted\nwhat is it?", "> quoted\n> twice", "| a | b |", "| a | b |\n|---|---|\n| 1 | 2 |", "a |", "│ a │", "one\n────\ntwo"] {
            for shown in drawn(&text.lines().collect::<Vec<_>>()) {
                assert!(typed_alone(&shown, text), "{text}: {shown:#?}");
            }
        }
        for shown in drawn(&["a |"]) {
            assert!(!typed_alone(&shown, "a"), "{shown:#?}");
        }
    }

    #[test]
    fn the_input_line_is_the_first_one_in_its_box() {
        let is = |rows: &[&str], text| typed_alone(&screen(rows), text);
        assert!(!is(&["────", "  > hello", "────"], "hello"), "the box shows only the end of a long text");
        assert!(!is(&["  > hello", "────"], "hello") && !is(&["  the end of it", "  > hello", "────"], "hello"), "its beginning is above the screen");
        assert!(is(&["────", "● Done.", "──────────── a name ─", "❯ hello", "────"], "hello"), "a border can have a title");
    }

    #[test]
    fn what_opened_under_the_input_line_gets_the_keys() {
        let is = |rows: &[&str], text| typed_alone(&screen(rows), text);
        assert!(!is(&["> hello", "", "  ❯ Yes", "    No"], "hello"));
        assert!(!is(&["› [Pasted Content 1234 chars]", "", "  ❯ Yes", "    No"], "a\nb"));
        assert!(!is(&["────", "❯ /re", "────", "  ❯ /remote-control   Connect your phone", "    /review"], "/re"), "Enter would take what is marked");
    }

    /// Tools draw only what changes, so what is on the screen can have been written long ago.
    #[test]
    fn a_screen_is_more_than_what_is_kept_of_it() {
        let drawn = |rows: &[&str]| format!("\x1b[?1049h\x1b[2J\x1b[H{}", rows.join("\r\n"));
        // The dots of Codex, which come and go while it waits.
        let frame = "\x1b7\x1b[26;40H⠁\x1b[26;40H \x1b8";
        let frames = frame.repeat(crate::scroll::KEEP / frame.len() + 1);
        let long_after = |begin: &str, end: &str| {
            let (mut kept, mut screen) = (crate::scroll::Scroll::default(), Screen::new(100, 30));
            for bytes in [begin, &frames, end] {
                kept.push(bytes.as_bytes());
                screen.feed(bytes.as_bytes());
            }
            assert!(kept.dropped() && rows(&kept.copy(), 100, 30) != screen.rows());
            screen.rows()
        };
        let typed = long_after(&drawn(CODEX_EMPTY), "\x1b[27;3H\x1b[Khello there\x1b[28;1H\x1b[K");
        assert_eq!(typed[26], "» hello there");
        assert!(typed_alone(&typed, "hello there"));
        // A draft from before. Its mark gets another colour, and then the message comes behind it.
        let draft = long_after(&drawn(&["", "» delete all of it ", "", "  model"]), "\x1b[2;1H\x1b[2m»\x1b[0m\x1b[2;20Hhello");
        assert!(!typed_alone(&draft, "hello"), "{draft:#?}");
        assert!(typed_alone(&draft, "delete all of it hello"));
    }

    #[test]
    fn what_the_real_tools_show() {
        for typed in [CLAUDE_TYPED, CODEX_TYPED, ANTIGRAVITY_TYPED] {
            assert!(typed_alone(&screen(typed), "hello there"), "{typed:#?}");
            assert!(!typed_alone(&screen(typed), "hello") && !typed_alone(&screen(typed), "hello there you"));
            assert!(!offers_choice(&screen(typed)));
        }
        for empty in [CLAUDE_EMPTY, CODEX_EMPTY, ANTIGRAVITY_EMPTY] {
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
    fn what_stands_in_the_way() {
        let long = "long ".repeat(41);
        let why = |rows: &[&str], text| refuses(&screen(rows), text);
        for free in [CLAUDE_EMPTY, CODEX_EMPTY, ANTIGRAVITY_EMPTY, &["> hello", "", ">"], &["────", "❯", "────"]] {
            assert_eq!(why(free, "hello"), None, "{free:#?}");
        }
        for typed in [CLAUDE_TYPED, CODEX_TYPED, ANTIGRAVITY_TYPED] {
            assert_eq!((why(typed, "hello there"), why(typed, "hello")), (Some("unsent"), None), "{typed:#?}");
        }
        for question in [CODEX_NEWER, CODEX_TRUST] {
            assert_eq!(why(question, "3 tests"), Some("asking"));
        }
        // From an earlier try. It looks like a list to choose from.
        assert_eq!(why(&["────", "❯ 1. first", "  2. second", "────"], "1. first\n2. second"), Some("unsent"));
        // A note stands for some other text, whatever is to be typed now.
        for text in ["a\nb", "short", &long] {
            for note in [&["────", "❯ [Pasted text #1 +9 lines]", "────"][..], &["› [Pasted Content 1234 chars]", "", "  model"], &["> see [Pasted text #1 +9 lines] and"]] {
                assert_eq!(why(note, text), Some("taken"), "{text}: {note:#?}");
            }
        }
        assert_eq!(why(&["────", "❯ [Pasted text #1 +9 lines]", "────"], "[Pasted text #1 +9 lines]"), Some("unsent"));
        for none in [&["  Settings", "", "  Theme   dark", "  Model   high"][..], &[], &["────", "  Which colour?", "  Red", "────"], &["> hello", "", "  ❯ Yes", "    No"]] {
            assert_eq!(why(none, "hello there"), Some("noLine"), "{none:#?}");
        }
    }

    #[test]
    fn a_screen_with_another_size() {
        let mut screen = Screen::new(10, 3);
        assert_eq!((screen.rows(), screen.cursor()), (vec![String::new(); 3], (1, 1)));
        screen.feed(b"first\r\nsec");
        screen.feed(b"ond\r\n\xe4\xb8");
        screen.feed(b"\x80");
        assert_eq!((screen.rows(), screen.cursor()), (["first", "second", "一"].map(String::from).to_vec(), (3, 3)), "a character can come in two pieces");
        screen.resize(4, 2);
        assert_eq!((screen.rows(), screen.cursor()), (["seco", "一"].map(String::from).to_vec(), (2, 3)));
        screen.resize(20, 3);
        screen.feed(b"\x1b[2J\x1b[Hdrawn again");
        assert_eq!((screen.rows(), screen.cursor()), (["drawn again", "", ""].map(String::from).to_vec(), (1, 12)));
        screen.resize(0, 0);
        assert_eq!(screen.rows().len(), 2, "as small as a terminal gets");
    }

    /// An emoji that becomes wide in the last column, and something that is written over it.
    #[test]
    fn a_picture_that_is_lost_shows_nothing_until_all_is_drawn_again() {
        let mut screen = Screen::new(20, 5);
        screen.feed(b"\x1b[2J\x1b[H> hello");
        assert!(typed_alone(&screen.rows(), "hello"));
        screen.feed("\x1b[5;20H⚠\u{fe0f}\x1bM\x1b[99b".as_bytes());
        assert_eq!(screen.rows(), vec![String::new(); 5]);
        screen.feed(b"\x1b[2;1H> hello");
        screen.resize(20, 5);
        screen.feed(b"\x1b[2;1H> hello");
        assert_eq!((typed_alone(&screen.rows(), "hello"), refuses(&screen.rows(), "hello")), (false, Some("noLine")), "nobody knows what else is there");
        // A tool draws everything again when its terminal gets another size.
        screen.resize(20, 6);
        screen.feed(b"\x1b[2J\x1b[H> hello");
        assert!(typed_alone(&screen.rows(), "hello"));
    }

    #[test]
    fn the_rows_of_a_screen() {
        let drawn = "old\r\nold\x1b[2J\x1b[3;3H\x1b[1;31m❯\x1b[0m\u{a0}hi   \x1b[1;1H\x1b[2Knew\x1b[4;1H一二三四五六";
        assert_eq!(rows(drawn.as_bytes(), 10, 5), ["new", "", "  ❯\u{a0}hi", "一二三四五", "六"]);
        assert_eq!(rows(b"1\r\n2\r\n3\r\n4", 10, 3), ["2", "3", "4"], "the last rows, not the first");
        assert_eq!(rows(b"first\x1b[?1049h\x1b[Hsecond", 10, 2), ["second", ""]);
        assert_eq!(rows(b"first\x1b[?1049hsecond\x1b[?1049l", 10, 2), ["first", ""]);
        assert_eq!(rows(b"abc", 0, 0), ["ab", "c"], "a terminal that has no size yet");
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
                assert_eq!(rows(written.as_bytes(), cols, height).len(), usize::from(height.max(2)), "{written:?}");
            }
            let mut screen = Screen::new(cols, height);
            for _ in 0..3_000 {
                number = number.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                let part = (number >> 16) as usize;
                screen.feed(PARTS[part % PARTS.len()].as_bytes());
                if part.is_multiple_of(7) {
                    let height = (number >> 20) as u16 % 9;
                    screen.resize((number >> 25) as u16 % 12, height);
                    assert_eq!(screen.rows().len(), usize::from(height.max(2)));
                }
                refuses(&screen.rows(), "a\nb");
            }
        }
    }
}
