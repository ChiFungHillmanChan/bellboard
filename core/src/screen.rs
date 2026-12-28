//! What a terminal of this app shows now, and whether a text that was typed into it stands alone on
//! the tool's input line. Only then may Enter be pressed: on anything else it could answer a question
//! or send words that the user did not write.

use std::borrow::Cow;
use std::num::NonZeroU16;
use std::panic::{catch_unwind, AssertUnwindSafe};

/// More characters than anyone types. A longer text belongs in a file.
pub const LONGEST: usize = 20_000;
/// So many rows stand below the input at most, down to the last one that is not empty.
const NEAR: usize = 8;
/// A tool may show a longer text than this, or one of several lines, as a short note.
const FOLDED: usize = 200;
/// What the tools draw before the place to type.
const MARKS: [char; 5] = ['>', '❯', '›', '»', '▌'];
/// The sides of a box around it, and what the borders of a box with sides begin with: always the top, and then its bottom.
const SIDES: [char; 4] = ['│', '┃', '║', '|'];
const CORNERS: [char; 8] = ['╭', '╰', '┌', '└', '┏', '┗', '╔', '╚'];
/// How the tools begin the note that stands for a longer text.
const NOTE: &str = "[Pasted ";
/// After an emoji it makes a narrow one wide.
const WIDE: char = '\u{fe0f}';
const WIDE_BYTES: [u8; 3] = [0xef, 0xb8, 0x8f];

/// The text without anything that a terminal would take for a key or a command.
pub fn clean(text: &str) -> String {
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let mut text: String = text.chars().filter(|c| matches!(c, '\n' | '\t') || !matches!(c, '\0'..='\x1f' | '\x7f' | '\u{9b}')).collect();
    text.truncate(text.trim_end().len());
    text
}

/// What to write so that the tool has the text on its input line. Never with Enter at the end.
/// `pastes`: see `Listener::pastes`. Without it every character is a key, and Tab would choose something.
/// The space at the end is no part of the text: while the last word begins with `/` or `@`, the tools open a
/// list, and Enter would take a row of it.
pub fn keys(text: &str, pastes: bool) -> Result<Vec<u8>, &'static str> {
    match pastes {
        true => Ok(format!("\x1b[200~{text} \x1b[201~").into_bytes()),
        false if text.contains('\n') => Err("oneLine"),
        false => Ok((text.replace('\t', " ") + " ").into()),
    }
}

/// What a terminal shows now. It has to get everything that the terminal writes, from the start: a tool
/// draws only what changes, so its input line can be older than anything that a `Scroll` still keeps.
pub struct Screen {
    terminal: vt100::Parser,
    /// `vt100` can panic at rare output. The terminal goes on, and nobody may take what is left here for
    /// its screen.
    lost: bool,
    /// There is a picture. See `none`.
    kept: bool,
    /// How many bytes of `WIDE` stood at the end of the last piece.
    held: usize,
}

impl Screen {
    pub fn new(cols: u16, rows: u16) -> Self {
        Screen { terminal: vt100::Parser::new(size(rows), size(cols), 0), lost: false, kept: true, held: 0 }
    }

    /// For a plain terminal: no picture at any time. Nothing is ever typed there by the app, so nobody reads
    /// its rows. A user can show any file in it, and a few bytes can take a picture so long that the window
    /// stands still.
    pub fn none(cols: u16, rows: u16) -> Self {
        let mut screen = Screen { kept: false, ..Screen::new(cols, rows) };
        screen.lose();
        screen.guess_cursor();
        screen
    }

    /// Without a picture nobody knows where the cursor is, but a program may ask. That of a shell in use is
    /// mostly in the last row.
    fn guess_cursor(&mut self) {
        let (rows, _) = self.terminal.screen().size();
        self.terminal.process(format!("\x1b[{rows};1H").as_bytes());
    }

    pub fn feed(&mut self, bytes: &[u8]) {
        if !self.kept {
            return;
        }
        // An emoji that becomes wide in the last column, and is written over later, is all that is known
        // to stop `vt100`.
        let bytes = self.without_wide(bytes);
        self.change(|terminal| terminal.process(&bytes));
    }

    /// The bytes without `WIDE`, also where a piece ends in the middle of it.
    fn without_wide<'a>(&mut self, bytes: &'a [u8]) -> Cow<'a, [u8]> {
        if self.held == 0 && !bytes.contains(&WIDE_BYTES[0]) {
            return bytes.into();
        }
        let mut rest = Vec::with_capacity(bytes.len() + WIDE_BYTES.len());
        for &byte in bytes {
            if byte == WIDE_BYTES[self.held] {
                self.held = (self.held + 1) % WIDE_BYTES.len();
                continue;
            }
            match byte {
                // Another character that begins like it.
                0x80..=0xbf => rest.extend(&WIDE_BYTES[..self.held]),
                // Half a character. As it is, it could become a whole one with what comes later.
                _ if self.held > 0 => rest.extend("\u{fffd}".as_bytes()),
                _ => {}
            }
            self.held = usize::from(byte == WIDE_BYTES[0]);
            if self.held == 0 {
                rest.push(byte);
            }
        }
        rest.into()
    }

    pub fn resize(&mut self, cols: u16, rows: u16) {
        let old = self.terminal.screen().size();
        let new = (size(rows), size(cols));
        if old == new {
            return;
        }
        if !self.kept {
            self.terminal = vt100::Parser::new(new.0, new.1, 0);
            self.guess_cursor();
        } else if self.lost {
            // It begins again when the number of columns changes: then the tool draws everything again.
            // Of a change of rows only that is not known.
            let (row, col) = self.cursor();
            (self.terminal, self.lost) = (vt100::Parser::new(new.0, new.1, 0), old.1 == new.1);
            // A tool may ask where its cursor is before it draws.
            self.terminal.process(format!("\x1b[{row};{col}H").as_bytes());
        } else {
            self.change(|terminal| terminal.set_size(new.0, new.1));
        }
    }

    fn change(&mut self, change: impl FnOnce(&mut vt100::Parser)) {
        if !self.lost && catch_unwind(AssertUnwindSafe(|| change(&mut self.terminal))).is_err() {
            self.lose();
        }
    }

    /// Gives the picture up: nobody knows what the terminal shows.
    pub fn lose(&mut self) {
        self.lost = true;
    }

    pub fn is_lost(&self) -> bool {
        self.lost
    }

    /// Its rows from top to bottom, without the spaces at their ends. All of them are empty when the
    /// picture is lost.
    pub fn rows(&self) -> Vec<String> {
        let screen = self.terminal.screen();
        screen.rows(0, screen.size().1.get()).map(|row| if self.lost { String::new() } else { row.trim_end().to_string() }).collect()
    }

    /// Where the cursor is: its row and its column, both counted from 1. After a character in the last
    /// column it stays there. When the picture is lost it is where it was known last.
    pub fn cursor(&self) -> (u16, u16) {
        let screen = self.terminal.screen();
        let ((row, col), (rows, cols)) = (screen.cursor_position(), screen.size());
        ((row + 1).min(rows.get()), (col + 1).min(cols.get()))
    }

    /// Whether the place to type is certain, for a tool that does not say when it asks something. While it asks, the lowest
    /// row with a mark can be a message that was sent before. So only a box counts, or the row in which the cursor is seen.
    pub fn has_certain_line(&self) -> bool {
        let seen = !self.lost && !self.terminal.screen().hide_cursor();
        is_certain(&self.rows(), seen.then(|| usize::from(self.cursor().0 - 1)))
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
    input(rows).is_some_and(|input| input.is(text) || input.is_note_of(text))
}

/// Whether Enter would send exactly this text. It has to stand alone on the input line, and typing it may
/// have brought nothing new onto the screen outside of the input: that could be a list that the tool has
/// opened by itself, and Enter would take a row of it. `before`: the rows just before it was typed.
pub fn enter_sends(before: &[String], rows: &[String], text: &str) -> bool {
    let Some(input) = input(rows) else { return false };
    let below = match input.is(text) {
        true => input.end(empty_lines(text)),
        // The tool may say something else below a note, like how to see all of it.
        false if input.is_note_of(text) => rows.len(),
        false => return false,
    };
    let above = if input.boxed { input.start.saturating_sub(1) } else { input.start };
    let before: Vec<String> = before.iter().map(|row| plain(row)).collect();
    let outside = rows[..above].iter().chain(rows.iter().skip(below)).map(|row| plain(row));
    // Tools take a hint away when something is typed, and the rest of its row stays.
    outside.filter(|row| !row.is_empty()).all(|row| before.iter().any(|old| old.starts_with(&row) || old.ends_with(&row)))
}

/// See `Screen::has_certain_line`. `cursor`: the row in which it is seen, counted from 0. A box has its own top and
/// bottom, and is the last one on the screen: a question can have a box too. Two rules can also stand around something
/// that was said before, but then an empty row follows it.
fn is_certain(rows: &[String], cursor: Option<usize>) -> bool {
    let Some(input) = input(rows) else { return false };
    let bottom = input.start + input.rows.len();
    let corner = |row: usize| CORNERS.iter().position(|corner| rows[row].starts_with(*corner));
    let is_box = || {
        let whole = match (corner(input.start - 1), corner(bottom)) {
            (None, None) => !input.rows[1..].iter().any(|row| is_empty(row)),
            (Some(top), Some(bottom)) => top % 2 == 0 && bottom == top + 1,
            _ => false,
        };
        whole && !rows[bottom + 1..].iter().any(|row| is_border(row))
    };
    cursor == Some(input.start) || input.boxed && input.start > 0 && is_box()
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
        let first = first.trim_start_matches(is_space);
        let rest = first.trim_start_matches(|c: char| c.is_ascii_digit());
        rest.len() < first.len() && rest.strip_prefix('.').is_some_and(|rest| rest.starts_with(is_space))
    })
}

/// The place to type.
struct Input<'a> {
    /// The input line without its mark, and what is below it: in a box down to the border, and else down
    /// to the end of the screen.
    rows: Vec<&'a str>,
    /// The row of the screen where it begins. The border of its box is not part of it.
    start: usize,
    boxed: bool,
    /// The first row of the screen below everything that it shows.
    last: usize,
}

/// The input line is the first row in the lowest box, or without a box the lowest row with a mark. What
/// was sent before stands above it. A line of the text can have a mark too, but it is indented.
fn input(rows: &[String]) -> Option<Input<'_>> {
    let end = rows.iter().rposition(|row| !is_empty(row))? + 1;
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
    Some(Input { rows: own, start, boxed: bottom.is_some(), last: end })
}

impl Input<'_> {
    fn is(&self, text: &str) -> bool {
        // Where a line is broken, and with how many spaces, is the tool's own way to draw it.
        let bare = |text: &str| text.chars().filter(|&c| !c.is_whitespace() && c != WIDE).collect::<String>();
        self.shown(empty_lines(text)).is_some_and(|shown| bare(&shown) == bare(text))
    }

    /// Whether the tool shows a note in the place of this text. A note has no empty rows, whatever the text
    /// has.
    fn is_note_of(&self, text: &str) -> bool {
        let long = text.contains('\n') || text.chars().count() > FOLDED;
        long && self.shown(0).is_some_and(|shown| shown.trim().strip_prefix(NOTE).and_then(|rest| rest.strip_suffix(']')).is_some_and(|rest| !rest.contains(']')))
    }

    /// How many of its rows are the text. In a box that is all of them. Without one an empty row ends it,
    /// after as many others as belong to the text.
    fn height(&self, empty: usize) -> usize {
        let mut ends = self.rows.iter().enumerate().filter(|(_, row)| !self.boxed && is_empty(row));
        ends.nth(empty).map_or(self.rows.len(), |(at, _)| at)
    }

    /// The first row of the screen below it.
    fn end(&self, empty: usize) -> usize {
        self.start + self.height(empty) + usize::from(self.boxed)
    }

    /// What stands in the input, however high that is. Nothing when there is another mark below: that is a list
    /// which has opened there, and it gets the keys. Nor when it is not near the end of the screen.
    fn shown(&self, empty: usize) -> Option<String> {
        let (own, below) = self.rows.split_at(self.height(empty));
        let near = self.last <= self.end(empty) + NEAR;
        (near && below.iter().all(|row| marked(inside(row)).is_none())).then(|| own.join(" "))
    }
}

/// How many of the rows that show this text are empty.
fn empty_lines(text: &str) -> usize {
    text.lines().filter(|line| is_empty(line)).count()
}

/// Codex moves Braille dots around its empty input, and over it. Wherever a place on the screen is looked
/// for they are spaces, but not in the text itself.
fn is_space(c: char) -> bool {
    c.is_whitespace() || matches!(c, '\u{2800}'..='\u{28ff}')
}

fn is_empty(row: &str) -> bool {
    row.chars().all(is_space)
}

/// A row as it is compared with others: a clock or a counter goes on, and a hint can move.
fn plain(row: &str) -> String {
    let row: String = row.chars().filter(|c| !c.is_ascii_digit()).collect();
    row.split(is_space).filter(|word| !word.is_empty()).collect::<Vec<_>>().join(" ")
}

/// What stands after the mark, in a row that begins with one.
fn marked(row: &str) -> Option<&str> {
    let rest = row.trim_start_matches(is_space).strip_prefix(MARKS)?;
    (rest.is_empty() || rest.starts_with(is_space)).then(|| rest.trim_start())
}

fn indent(row: &str) -> usize {
    row.chars().take_while(|&c| is_space(c)).count()
}

/// A row without anything that could be a side of a box.
fn inside(row: &str) -> &str {
    row.trim_matches(|c: char| is_space(c) || SIDES.contains(&c))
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

    /// Claude Code 2.1.358. The words on the input line are a suggestion that nobody has typed. The space
    /// after the mark is one where no line may break.
    const CLAUDE_EMPTY: &[&str] = &[
        " ▐▛███▛█   Claude Code v2.1.358",
        "▝▜██████▀  Model with medium effort · Plan",
        " ▝▝   ▝▝   /tmp/demo",
        "",
        "",
        RULE,
        "❯\u{a0}Try \"write a test for main.rs\"",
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
        "❯\u{a0}hello there",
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
        "│ ✨\u{200a}Update available! 0.177.3 -> 0.180.0         │",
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
        "│ ✨\u{200a}Update available! 0.177.3 -> 0.180.0         │",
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

    // The same tools a little later, each with what was pasted into it. The top of their screens stays.

    const CLAUDE_HINT: &str = "  ⏵⏵ auto mode on (shift+tab to cycle)";
    fn claude(input: &[&str], below: &[&str]) -> Vec<String> {
        screen(&[&CLAUDE_EMPTY[..6], input, &[RULE], below].concat())
    }

    const ANTIGRAVITY_HINT: &str = "                                                                           auto · Model · high";
    fn antigravity(input: &[&str], below: &[&str]) -> Vec<String> {
        screen(&[&ANTIGRAVITY_EMPTY[..12], input, &[RULE], below].concat())
    }

    /// Its input stands at the end of the screen. The dots stand still while a text is there.
    const CODEX_HINTS: [&str; 3] = ["", "  model effort · /tmp/demo", "                                                                          ⚠ 2 warnings · f2 to view"];
    fn codex(input: &[&str], below: &[&str]) -> Vec<String> {
        let gap = vec![""; 30 - 19 - input.len() - below.len()];
        screen(&[&CODEX_EMPTY[..19], &gap, input, below].concat())
    }
    /// Empty, with a dot right after the mark.
    fn codex_before() -> Vec<String> {
        let dots = ["                            ⠈     ⢀     ⠁                 ⠂                        ⠄", "       ⢀            ⠠     ⠄         ⠠          ⢀    ⠠     ⡀                                    ⠠"];
        codex(&[dots[0], "»⠁Ask Codex to do anything         ⠈      ⠁", dots[1]], &CODEX_EMPTY[28..])
    }
    /// Its list of files takes the place of what it says at the start.
    const CODEX_FILES: &[&str] = &[
        "",
        "  Mentions",
        "  Files, directories, plugins, skills and tasks",
        "",
        "   All Results   Filesystem Only   Plugins",
        "",
        "  notes.tx",
        "",
        "› notes.txt  ./                                                                               File",
        "",
        "",
        "",
        "",
        "",
        "",
        "",
        "",
        "  enter/tab insert · esc close · ↑/↓ select · ←/→ filter",
        "",
        "» please look at @notes.tx",
        "",
        "  model effort · /tmp/demo",
    ];
    const ANTIGRAVITY_FILES: &[&str] = &["> notes.txt  File        /tmp/demo/not...", "", "", "", "", "", "", "", "  ↑/↓ Navigate · enter Select · tab Complete", ANTIGRAVITY_HINT];
    const ANTIGRAVITY_COMMANDS: &[&str] = &[
        "> /help                             Show available commands and keybindings",
        "  /theme                            Select or customize the CLI color scheme",
        "  /schedule                         Run an instruction on a recurring schedule or as a one-time t...",
        "  /changelog                        Show release notes and changes",
        "  /some-skill                        A skill of the user",
        "   ↓ 1 more",
        "",
        "  ↑/↓ Navigate · enter Select · tab Complete",
        "esc to cancel                                                              auto · Model · high",
    ];

    #[test]
    fn enter_sends_what_the_real_tools_show_of_a_text() {
        let (claude_before, antigravity_before) = (screen(CLAUDE_EMPTY), screen(ANTIGRAVITY_EMPTY));
        let two = "first part of the message\n\nsecond part, after an empty line";
        let four = "see this:\n> a quoted line\n| a | b |\nwhat is it?";
        let forty = vec!["a line of the text"; 40].join("\n");
        let file = "please look at @notes.tx";
        let two_rows = |mark: &'static str| [mark, "", "  second part, after an empty line"];
        let four_rows = |mark: &'static str| [mark, "  > a quoted line", "  | a | b |", "  what is it?"];
        for (what, before, shown, text) in [
            ("Claude Code, two paragraphs", &claude_before, claude(&two_rows("❯\u{a0}first part of the message"), &[CLAUDE_HINT]), two),
            ("Claude Code, a note of four lines", &claude_before, claude(&["❯\u{a0}[Pasted text #1 +3 lines]"], &["  paste again to expand"]), four),
            ("Claude Code, a file and a space", &claude_before, claude(&["❯\u{a0}please look at @notes.tx"], &[CLAUDE_HINT]), file),
            ("Codex, two paragraphs", &codex_before(), codex(&two_rows("» first part of the message"), &CODEX_HINTS), two),
            ("Codex, four lines", &codex_before(), codex(&four_rows("» see this:"), &CODEX_HINTS), four),
            ("Codex, a note of 40 lines", &codex_before(), codex(&["» [Pasted Content 2599 chars]"], &CODEX_HINTS), &forty),
            ("Codex, a file and a space", &codex_before(), codex(&["» please look at @notes.tx"], &CODEX_HINTS), file),
            ("Codex, a command and a space", &codex_before(), codex(&["» /mod"], &CODEX_HINTS), "/mod"),
            ("Antigravity, two paragraphs", &antigravity_before, antigravity(&two_rows("> first part of the message"), &[ANTIGRAVITY_HINT]), two),
            ("Antigravity, four lines", &antigravity_before, antigravity(&four_rows("> see this:"), &[ANTIGRAVITY_HINT]), four),
            ("Antigravity, a note of 40 lines", &antigravity_before, antigravity(&["> [Pasted text #1 +40 lines]"], &[ANTIGRAVITY_HINT]), &forty),
            ("Antigravity, a file and a space", &antigravity_before, antigravity(&["> please look at @notes.tx"], &[ANTIGRAVITY_HINT]), file),
        ] {
            assert_eq!(refuses(before, text), None, "{what}: it is free");
            assert!(enter_sends(before, &shown, text), "{what}: {shown:#?}");
            assert!(!enter_sends(before, &shown, "hello"), "{what}");
        }
    }

    #[test]
    fn enter_takes_a_row_of_a_list_that_a_tool_opens_by_itself() {
        let file = "please look at @notes.tx";
        let claude_files = ["    + ../../SOME-FILE.txt", "    ◇ server:resource://name            A resource of a connected server", "    ◇ server:resource://name            A resource of a connected server"];
        let claude_commands = [
            "  ❯ /compact                                Free up context by summarizing the conversation so far",
            "    /autocompact                            Set how full the context gets before auto-summarizing",
            "    /computer-use                           Let Claude work in the apps on your Mac",
        ];
        for (what, before, shown, text) in [
            ("Claude Code, files", screen(CLAUDE_EMPTY), claude(&["❯\u{a0}please look at @notes.tx"], &claude_files), file),
            ("Claude Code, commands", screen(CLAUDE_EMPTY), claude(&["❯\u{a0}/compact"], &claude_commands), "/compact"),
            ("Codex, commands", codex_before(), codex(&["› /model  choose what model and reasoning effort to use", "", "» /mod"], &["", CODEX_HINTS[1], ""]), "/mod"),
            ("Codex, files", codex_before(), screen(&[&CODEX_EMPTY[..7], CODEX_FILES].concat()), file),
            ("Antigravity, files", screen(ANTIGRAVITY_EMPTY), antigravity(&["> please look at @notes.tx"], ANTIGRAVITY_FILES), file),
            ("Antigravity, commands", screen(ANTIGRAVITY_EMPTY), antigravity(&["> /he"], ANTIGRAVITY_COMMANDS), "/he"),
        ] {
            assert!(!enter_sends(&before, &shown, text), "{what}: {shown:#?}");
        }
        // No list, but the tool's own words behind the text.
        let hint = claude(&["❯\u{a0}/compact  <optional custom summarization instructions>"], &[CLAUDE_HINT]);
        assert!(!typed_alone(&hint, "/compact") && !enter_sends(&screen(CLAUDE_EMPTY), &hint, "/compact"));
        // A draft that is longer than the screen. The mark is above it.
        let draft: Vec<String> = (17..=40).map(|n| format!("  draft line {n}")).chain(["  message one", "  message two", "  message three", RULE, CLAUDE_HINT].map(String::from)).collect();
        assert_eq!((refuses(&draft, "hello"), typed_alone(&draft, "message one\nmessage two\nmessage three")), (Some("noLine"), false));
    }

    /// What the tool shows around its input, before and after a text was typed there.
    #[test]
    fn typing_brings_nothing_new_onto_the_screen() {
        let text = "a\n\nb";
        let boxed = |above: &[&str], input: &[&str], below: &[&str]| screen(&[above, &["────"], input, &["────"], below].concat());
        let bare = |above: &[&str], input: &[&str], below: &[&str]| screen(&[above, &[""], input, &[""], below].concat());
        for draw in [&boxed as &dyn Fn(&[&str], &[&str], &[&str]) -> Vec<String>, &bare] {
            let before = draw(&["● Done in 12 s", "  tokens: 1.2k"], &["> "], &["  ? for help · 3 files        ⚠ 2 warnings"]);
            let is = |above: &[&str], below: &[&str]| enter_sends(&before, &draw(above, &["> a", "", "  b"], below), text);
            assert!(is(&["● Done in 12 s", "  tokens: 1.2k"], &["  ? for help · 3 files        ⚠ 2 warnings"]), "the same");
            assert!(is(&["● Done in 9 s", "  tokens: 13.4k"], &["  ? for help · files   ⚠ 10 warnings"]), "a digit or a space is not new");
            assert!(is(&["⠋⠙ ● Done in 12 s ⠂", "⠐      ⠈"], &[]), "nor is a dot that moves");
            assert!(is(&["  tokens: 1.2k", "● Done"], &["  ? for help"]), "somewhere else, or the beginning of one");
            assert!(is(&[], &["                              ⚠ 2 warnings"]), "the end of one");
            assert!(!is(&["● Done in 12 s", "  tokens: 1.2k", "  notes.txt"], &[]), "a new one above");
            assert!(!is(&[], &["  notes.txt"]) && !is(&[], &["", "", "  notes.txt"]), "a new one below");
            assert!(!is(&[], &["  for help"]), "the middle of one");
            assert!(!is(&[], &["  ? for help · 3 files        ⚠ 2 warnings · more"]), "one that goes on");
            // A note of the text. The tool may say below it what can be done with a note.
            let note = |above: &[&str], below: &[&str]| enter_sends(&before, &draw(above, &["> [Pasted text #1 +3 lines]"], below), text);
            assert!(note(&["● Done in 12 s"], &["  paste again to expand"]));
            assert!(!note(&["  notes.txt"], &["  paste again to expand"]) && !note(&["  notes.txt"], &[]));
        }
    }

    /// Codex moves them around its empty input. They are not part of any text, unless the user wrote one.
    #[test]
    fn moving_dots_are_spaces() {
        for empty in [codex_before(), screen(&["⠐»⠁⠂Ask anything", "⠈      ⠁", "  model"]), screen(&["» ⠁", "", "  model"]), screen(&["────", "⠁❯⠂", "────"])] {
            assert_eq!((refuses(&empty, "hello"), typed_alone(&empty, "hello")), (None, false), "{empty:#?}");
        }
        assert!(typed_alone(&screen(&["» hello", "  ⠈      ⠁", "  model"]), "hello"), "a row of dots is empty");
        for list in ["›⠁1. Update now", "› 1.⠂Update now"] {
            assert_eq!(refuses(&screen(&[list, "  2. Skip"]), "hello"), Some("asking"), "{list}");
        }
        for shown in drawn(&["⠁⠂ hello ⠃"]) {
            assert!(typed_alone(&shown, "⠁⠂ hello ⠃") && !typed_alone(&shown, "hello"), "{shown:#?}");
        }
    }

    /// The sign that makes a narrow emoji wide. It was the only thing that is known to lose the picture.
    #[test]
    fn a_picture_without_the_sign_for_wide_emoji() {
        for text in ["I ❤\u{fe0f} it ⚠\u{fe0f}", "\u{fe0f}⚠\u{fe0f}\u{fe0f}", "你，好　⚠\u{fe0f}，"] {
            for size in 1..=text.len() {
                let mut screen = Screen::new(40, 5);
                screen.feed("\x1b[H» ".as_bytes());
                text.as_bytes().chunks(size).for_each(|piece| screen.feed(piece));
                assert_eq!(screen.rows()[0], format!("» {}", text.replace('\u{fe0f}', "")), "pieces of {size}");
                assert!(typed_alone(&screen.rows(), text) && typed_alone(&screen.rows(), &text.replace('\u{fe0f}', "")));
            }
        }
        // Halves of it. The rest must not become a whole one.
        for halves in [&[&b"\xef\xb8\xef\xb8\x8f\x8f"[..]][..], &[b"\xef\xb8\xef\xb8", b"\x8f\x8f"], &[b"\xef\xb8", b"\xef\xb8", b"\x8f\x8f"], &[b"\xef", b"x\xb8\x8f"], &[b"\xef\xb8", b"\x1b[C\x8f"]] {
            let mut screen = Screen::new(40, 5);
            screen.feed("⚠".as_bytes());
            halves.iter().for_each(|piece| screen.feed(piece));
            assert!(!screen.rows().concat().contains('\u{fe0f}'), "{halves:x?}");
        }
        // What lost the picture before: an emoji that becomes wide in the last column and is written over.
        for written in ["\x1b[5;20H⚠\u{fe0f}\x1bM\x1b[99b", "\x1b[5;20H❤\u{fe0f}\x1b[5;1Hover it\x1b[99b"] {
            let mut screen = Screen::new(20, 5);
            screen.feed(written.as_bytes());
            screen.feed(b"\x1b[2J\x1b[H> hello");
            assert!(!screen.is_lost() && typed_alone(&screen.rows(), "hello"), "{written:?}");
        }
    }

    #[test]
    fn cleaning() {
        assert_eq!(clean("a\r\nb\rc\x1b[201~\x07\td  \n"), "a\nb\nc[201~\td");
        assert_eq!(clean("\u{9b}201~a\x7fb\0\n \t\r\n"), "201~ab");
        assert_eq!(clean(" 你好，\n\n  é👩‍💻 "), " 你好，\n\n  é👩‍💻");
        // With one space at the end: no tool opens a list of its own then.
        assert_eq!(keys("hi", true).unwrap(), b"\x1b[200~hi \x1b[201~");
        assert_eq!(keys("a\nb", true).unwrap(), b"\x1b[200~a\nb \x1b[201~");
        assert_eq!(keys("hi", false).unwrap(), b"hi ");
        assert_eq!(keys("a\nb", false), Err("oneLine"));
        assert_eq!(keys("a\tb", true).unwrap(), b"\x1b[200~a\tb \x1b[201~");
        assert_eq!(keys("a\tb", false).unwrap(), b"a b ", "as a key it would complete a word or change the mode");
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
        let far: Vec<&str> = std::iter::once("> hello").chain(["", "x"].into_iter().cycle().take(10)).collect();
        assert!(!is(&far, "hello") && is(&far[..9], "hello"), "the input line is near the end");
    }

    /// Up to some length a tool shows a text in full. Only what stands below it says how near to the end the input line is.
    #[test]
    fn a_text_of_many_rows_is_sent_too() {
        for height in [12, 20, 25] {
            for empty in [None, Some(5)] {
                let lines: Vec<String> = (0..height).map(|n| if Some(n) == empty { String::new() } else { format!("- point {n} of the task") }).collect();
                let (lines, text): (Vec<&str>, _) = (lines.iter().map(String::as_str).collect(), lines.join("\n"));
                for (before, shown) in drawn(&[""]).iter().zip(drawn(&lines)) {
                    assert_eq!(refuses(before, &text), None, "{before:#?}");
                    assert!(typed_alone(&shown, &text) && enter_sends(before, &shown, &text), "{height} rows: {shown:#?}");
                    assert_eq!(refuses(&shown, &text), Some("unsent"));
                    // One row less, and one that has come below it.
                    assert!(!typed_alone(&shown, &lines[..height - 1].join("\n")) && !enter_sends(before, &[&shown[..], &["  notes.txt".to_string()]].concat(), &text));
                }
            }
        }
    }

    /// Of most tools the app cannot know whether they ask something now. A message that was sent before has the same mark as
    /// the input line, and is the lowest row with one when the question has none.
    #[test]
    fn an_input_line_is_certain_in_a_box_or_where_the_cursor_is() {
        let certain = |shown: &[&str], cursor| is_certain(&screen(shown), cursor);
        let list = ["> fix it", "", "I will run this:", "  rm -r build", "", "Allow?", "  1. Yes", "  2. No"];
        let below = ["> fix it", "", "Edited a.ts", "", "Run the tests? (y/n)"];
        let boxed = [" > fix it", "", "╭────────────────╮", "│ Allow?         │", "│ ● 1. Yes       │", "│   2. No        │", "╰────────────────╯"];
        let after_a_box = [&["╭───────╮", "│ Hello │", "╰───────╯"][..], &boxed].concat();
        let after_a_rule = [&["────"][..], &below[..4], &["────", "Run the tests? (y/n)"]].concat();
        let own_box = ["╭──────────╮", "│ > fix it │", "╰──────────╯", "╭──────────╮", "│ Allow?   │", "╰──────────╯"];
        for question in [&below[..], &list, &boxed, &after_a_box[..], &after_a_rule[..], &own_box, CLAUDE_TRUST, ANTIGRAVITY_TRUST] {
            assert_ne!(refuses(&screen(question), "hello"), Some("asking"), "nothing on it says that it is a question: {question:#?}");
            for cursor in [None, Some(question.len() - 1), Some(29)] {
                assert!(!certain(question, cursor), "{cursor:?}: {question:#?}");
            }
        }
        for shown in drawn(&["a draft"]).iter().zip([true, true, false]) {
            assert_eq!(is_certain(shown.0, None), shown.1, "a box is enough: {:#?}", shown.0);
        }
        for (shown, at) in [(CODEX_EMPTY, 26), (CODEX_TYPED, 26), (&["> hello", "", "● Hi.", "", ">", "", "  ? for help"], 4)] {
            assert_eq!([None, Some(at), Some(at + 1), Some(0)].map(|cursor| certain(shown, cursor)), [false, true, false, false], "{shown:#?}");
        }
        for shown in [CLAUDE_EMPTY, ANTIGRAVITY_EMPTY, ANTIGRAVITY_TYPED, &["────", ">", "────"]] {
            assert!(certain(shown, None), "{shown:#?}");
        }
        assert!(!certain(&["  Settings", "", "  Theme   dark"], Some(2)) && !certain(&[], Some(0)), "there is no input line");
    }

    #[test]
    fn a_cursor_that_nobody_sees_makes_no_line_certain() {
        let mut screen = Screen::new(40, 6);
        let mut certain_after = |written: &str| {
            screen.feed(written.as_bytes());
            screen.has_certain_line()
        };
        assert!(certain_after("> before\r\n\r\n> "), "it stands in the input line");
        assert!(!certain_after("\x1b[?25l"), "it is hidden");
        assert!(certain_after("\x1b[?25h"));
        assert!(!certain_after("\r\n\r\nRun the tests? "), "it stands somewhere else");
        assert!(certain_after("\x1b[3;3H"));
        screen.lose();
        assert!(!screen.has_certain_line(), "nobody knows what is there");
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

    #[test]
    fn where_the_cursor_is() {
        let mut screen = Screen::new(20, 5);
        screen.feed(b"\x1b[2;1H12345678901234567890");
        assert_eq!(screen.cursor(), (2, 20), "the next character goes to the next row, but there is no column 21");
        screen.feed(b"\x1b[4;7H");
        screen.change(|_| panic!("as the library does at some output"));
        screen.feed(b"\x1b[1;1H");
        assert_eq!(screen.cursor(), (4, 7), "what was known last");
        for (cols, rows, cursor) in [(20, 6, (4, 7)), (20, 3, (3, 7)), (5, 6, (3, 5))] {
            screen.resize(cols, rows);
            assert_eq!(screen.cursor(), cursor, "also in a new picture of {cols} by {rows}");
        }
    }

    #[test]
    fn a_picture_that_is_lost_shows_nothing_until_all_is_drawn_again() {
        let mut screen = Screen::new(20, 5);
        screen.feed(b"\x1b[2J\x1b[H> delete all of it ");
        screen.change(|_| panic!("as the library does at some output"));
        assert_eq!((screen.is_lost(), screen.rows()), (true, vec![String::new(); 5]));
        // Its tool draws only the mark again, and then the message behind a draft that nobody sees. It does
        // no more when only the number of rows changes: the message box grows and gets smaller.
        for rows in [5, 6, 4, 5] {
            screen.resize(20, rows);
            screen.feed(b"\x1b[H>\x1b[1;20Hhello");
            assert_eq!((screen.is_lost(), screen.rows()), (true, vec![String::new(); usize::from(rows)]));
            assert_eq!((typed_alone(&screen.rows(), "hello"), refuses(&screen.rows(), "hello")), (false, Some("noLine")), "nobody knows what else is there");
        }
        // It draws everything again when the number of columns changes.
        screen.resize(19, 5);
        screen.feed(b"\x1b[2J\x1b[H> hello");
        assert!(!screen.is_lost() && typed_alone(&screen.rows(), "hello"));
        screen.resize(20, 5);
        assert!(typed_alone(&screen.rows(), "hello"), "a picture that is not lost stays");
    }

    /// Any file can be shown in a plain terminal, and this sequence repeats a character: a picture would take
    /// minutes for these 100 kB, and the window waits for it.
    #[test]
    fn without_a_picture_no_output_takes_long() {
        let mut screen = Screen::none(20, 5);
        let began = std::time::Instant::now();
        screen.feed("x\x1b[65535b".repeat(10_000).as_bytes());
        assert!(began.elapsed().as_secs() < 5);
        assert_eq!((screen.cursor(), screen.is_lost()), ((5, 1), true), "a shell that is in use has its cursor in the last row");
        screen.resize(30, 8);
        screen.feed(b"\x1b[H> hello");
        assert_eq!((screen.cursor(), screen.rows()), ((8, 1), vec![String::new(); 8]), "also after its columns have changed");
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
            assert!(!screen.is_lost());
        }
    }
}
