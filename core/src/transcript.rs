//! What a session is doing right now, read from the end of its transcript.

use crate::types::Doing;
use serde_json::Value;
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use time::{format_description::well_known::Rfc3339, OffsetDateTime};

/// Screenshots and pasted files can fill the end of a transcript with image data,
/// so look further back when the short read finds nothing.
const SPANS: [u64; 3] = [200_000, 1_500_000, 8_000_000];
/// A longer line is image data, not worth parsing.
const MAX_LINE: usize = 400_000;

/// Folds all white space to single spaces and cuts to `max` characters, never inside one.
pub fn one_line(text: &str, max: usize) -> String {
    // Enough for the cut whatever the spacing, without folding a whole pasted file.
    let folded = text.split_whitespace().take(max + 1).collect::<Vec<_>>().join(" ");
    if folded.chars().count() <= max {
        return folded;
    }
    folded.chars().take(max - 1).chain(['…']).collect()
}

pub fn tool_summary(name: &str, input: &Value) -> String {
    let field = |key: &str| input[key].as_str();
    if name == "Bash" || name == "PowerShell" {
        return one_line(field("command").unwrap_or(""), 200);
    }
    if let Some(path) = field("file_path") {
        return path.to_string();
    }
    if let Some(text) = field("description").or(field("pattern")).or(field("query")) {
        return one_line(text, 120);
    }
    field("url").unwrap_or("").to_string()
}

/// The folder name Claude Code uses for a project: everything but ASCII letters and digits
/// becomes "-", counted in UTF-16 units as JavaScript does.
pub fn project_slug(cwd: &str) -> String {
    let mut slug = String::with_capacity(cwd.len());
    for c in cwd.chars() {
        if c.is_ascii_alphanumeric() {
            slug.push(c);
        } else {
            slug.extend(std::iter::repeat_n('-', c.len_utf16()));
        }
    }
    slug
}

/// The id becomes part of a path, so it must be a plain name.
fn file_name(session_id: &str) -> Option<String> {
    let plain = !session_id.is_empty() && session_id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    plain.then(|| format!("{session_id}.jsonl"))
}

/// Where the transcript should be. Cheap enough for every refresh.
pub fn expected_transcript(claude_dir: &Path, session_id: &str, cwd: &str) -> Option<PathBuf> {
    let path = claude_dir.join("projects").join(project_slug(cwd)).join(file_name(session_id)?);
    path.is_file().then_some(path)
}

/// Looks in every project folder: a session can move to another folder after it started.
pub fn search_transcript(claude_dir: &Path, session_id: &str) -> Option<PathBuf> {
    let file = file_name(session_id)?;
    let folders = fs::read_dir(claude_dir.join("projects")).ok()?.flatten();
    folders.map(|dir| dir.path().join(&file)).find(|path| path.is_file())
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tail {
    pub doing: Option<Doing>,
    /// The last word was the agent's own, and it was not asking for a tool: its turn is over.
    pub ended: bool,
}

/// `None` when the file cannot be read; a half-written last line is simply skipped.
pub fn read_tail(path: &Path, size: u64) -> Option<Tail> {
    scan_tail(path, size, read_line)
}

/// Reads a JSONL file from its end. `read_line` gives `None` for lines that say nothing
/// about the agent.
pub(crate) fn scan_tail(path: &Path, size: u64, read_line: fn(&Value) -> Option<Tail>) -> Option<Tail> {
    let mut file = File::open(path).ok()?;
    let mut tail = Tail::default();
    for span in SPANS {
        let start = size.saturating_sub(span);
        let mut bytes = Vec::with_capacity((size - start) as usize);
        file.seek(SeekFrom::Start(start)).ok()?;
        file.by_ref().take(size - start).read_to_end(&mut bytes).ok()?;
        let whole: &[u8] = if start == 0 {
            &bytes
        } else {
            // The first line is probably cut in half.
            bytes.iter().position(|b| *b == b'\n').map_or(&[], |i| &bytes[i + 1..])
        };
        let mut lines = whole.rsplit(|b| *b == b'\n').filter_map(|line| parse(line, read_line)).peekable();
        tail.ended = lines.peek().is_some_and(|last| last.ended);
        tail.doing = lines.find_map(|line| line.doing);
        if tail.doing.is_some() || start == 0 {
            break;
        }
    }
    Some(tail)
}

/// The lines in the last `span` bytes, oldest first. Lines full of image data are left out.
pub(crate) fn last_entries(path: &Path, span: u64) -> Vec<Value> {
    let read = || -> std::io::Result<Vec<u8>> {
        let mut file = File::open(path)?;
        let start = file.metadata()?.len().saturating_sub(span);
        file.seek(SeekFrom::Start(start))?;
        let mut bytes = vec![];
        file.take(span).read_to_end(&mut bytes)?;
        if start > 0 {
            bytes.drain(..bytes.iter().position(|b| *b == b'\n').map_or(bytes.len(), |i| i + 1));
        }
        Ok(bytes)
    };
    let bytes = read().unwrap_or_default();
    bytes.split(|b| *b == b'\n').filter(|line| line.len() <= MAX_LINE).filter_map(|line| serde_json::from_slice(line).ok()).collect()
}

/// The lines in the first `span` bytes.
pub(crate) fn first_entries(path: &Path, span: u64) -> Vec<Value> {
    let mut bytes = vec![];
    let read = File::open(path).and_then(|file| file.take(span).read_to_end(&mut bytes));
    let lines = bytes.split(|b| *b == b'\n').filter(|line| read.is_ok() && line.len() <= MAX_LINE);
    lines.filter_map(|line| serde_json::from_slice(line).ok()).collect()
}

fn parse(line: &[u8], read_line: fn(&Value) -> Option<Tail>) -> Option<Tail> {
    if line.len() > MAX_LINE {
        return Some(Tail::default());
    }
    read_line(&serde_json::from_slice(line).ok()?)
}

pub(crate) fn time_ms(value: &Value) -> Option<i64> {
    let time = OffsetDateTime::parse(value.as_str()?, &Rfc3339).ok()?;
    Some((time.unix_timestamp_nanos() / 1_000_000) as i64)
}

/// Something the user or the agent said. `None` for every other kind of line.
fn read_line(entry: &Value) -> Option<Tail> {
    let message = &entry["message"];
    let (text, ended) = match entry["type"].as_str()? {
        "assistant" => {
            let ended = matches!(message["stop_reason"].as_str(), Some("end_turn" | "stop_sequence" | "max_tokens" | "refusal"));
            (said(&message["content"]), ended)
        }
        "user" => (typed(&message["content"]).filter(|_| entry["isMeta"] != true), false),
        _ => return None,
    };
    let at = time_ms(&entry["timestamp"]);
    Some(Tail { doing: text.map(|text| Doing { text, at }), ended })
}

fn said(content: &Value) -> Option<String> {
    content.as_array()?.iter().rev().find_map(|block| match block["type"].as_str()? {
        "tool_use" => {
            let name = block["name"].as_str().unwrap_or("");
            Some(format!("{name}  {}", tool_summary(name, &block["input"])).trim().to_string())
        }
        "text" => Some(one_line(block["text"].as_str()?, 160)).filter(|t| !t.is_empty()),
        _ => None,
    })
}

pub(crate) fn typed(content: &Value) -> Option<String> {
    let text = content.as_str().or_else(|| content.as_array()?.iter().find_map(|b| b["text"].as_str()))?;
    let text = one_line(text, 160);
    // Text in angle brackets was put there by Claude Code, not typed.
    (!text.is_empty() && !text.starts_with('<')).then(|| format!("› {text}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::{append, assistant_text, assistant_tool, user_text, FakeHome};
    use serde_json::json;

    fn read_doing(path: &Path, size: u64) -> Option<Doing> {
        read_tail(path, size)?.doing
    }
    fn doing(lines: &[Value]) -> Option<Doing> {
        let home = FakeHome::new();
        let path = home.transcript("/Users/me/shop", "s-1", lines);
        read_doing(&path, fs::metadata(&path).unwrap().len())
    }
    fn doing_text(lines: &[Value]) -> String {
        doing(lines).unwrap().text
    }

    #[test]
    fn the_last_tool_call_wins() {
        let mut last = assistant_tool("Bash", json!({ "command": "bun test" }));
        last["timestamp"] = json!("2026-12-25T10:00:05.250Z");
        assert_eq!(
            doing(&[user_text("go"), assistant_text("ok"), last]),
            Some(Doing { text: "Bash  bun test".into(), at: Some(1_798_192_805_250) })
        );
    }

    #[test]
    fn assistant_text_and_typed_prompts() {
        assert_eq!(doing_text(&[assistant_text("Looking at\n the failing test")]), "Looking at the failing test");
        assert_eq!(doing_text(&[user_text("fix the login bug")]), "› fix the login bug");
    }

    #[test]
    fn skips_meta_lines_and_tag_wrapped_text() {
        let meta = json!({ "type": "user", "isMeta": true, "message": { "content": "x" } });
        assert_eq!(doing_text(&[assistant_text("real"), meta, user_text("<system-reminder>hi</system-reminder>")]), "real");
    }

    #[test]
    fn a_half_written_last_line_is_ignored() {
        let home = FakeHome::new();
        let path = home.transcript("/Users/me/shop", "s-2", &[assistant_text("still good")]);
        append(&path, "{\"type\":\"assistant\",\"message\":{\"content\":[{\"type\":\"te");
        assert_eq!(read_doing(&path, fs::metadata(&path).unwrap().len()).unwrap().text, "still good");
    }

    #[test]
    fn an_image_heavy_tail_falls_back_to_a_longer_look_back() {
        let image = json!({ "type": "user", "message": { "content": [{ "type": "image", "data": "A".repeat(600_000) }] } });
        assert_eq!(doing_text(&[assistant_text("before the screenshot"), image]), "before the screenshot");
    }

    #[test]
    fn nothing_readable_is_none() {
        assert_eq!(doing(&[]), None);
        assert_eq!(read_doing(Path::new("/nope.jsonl"), 10), None);
    }

    #[test]
    fn odd_shapes_do_not_panic() {
        let odd = [
            json!({ "type": "assistant", "message": { "content": [null, { "type": "text", "text": 5 }] } }),
            json!({ "type": "user", "message": { "content": [null] } }),
            json!({ "type": "user", "message": null }),
        ];
        assert_eq!(doing_text(&[&[assistant_text("fine")][..], &odd[..]].concat()), "fine");
    }

    #[test]
    fn one_line_folds_and_cuts_by_character() {
        assert_eq!(one_line("a\n  b\tc", 160), "a b c");
        let long = one_line(&"x".repeat(300), 160);
        assert_eq!((long.chars().count(), long.ends_with('…')), (160, true));
        assert_eq!(one_line(&"😀".repeat(200), 5), "😀😀😀😀…");
        assert_eq!(one_line(&"字".repeat(5), 5), "字字字字字");
    }

    #[test]
    fn tool_summaries() {
        assert_eq!(tool_summary("Bash", &json!({ "command": "ls\n-la" })), "ls -la");
        assert_eq!(tool_summary("Read", &json!({ "file_path": "/a/b.ts" })), "/a/b.ts");
        assert_eq!(tool_summary("Agent", &json!({ "description": "Builder check" })), "Builder check");
        assert_eq!(tool_summary("Grep", &json!({ "pattern": "foo" })), "foo");
        assert_eq!(tool_summary("X", &Value::Null), "");
    }

    #[test]
    fn slugs_match_claude_code_on_both_systems() {
        assert_eq!(project_slug("/Users/me/my shop"), "-Users-me-my-shop");
        assert_eq!(project_slug("C:\\Users\\me\\shop"), "C--Users-me-shop");
        assert_eq!(project_slug("/a/字😀"), "-a----");
    }

    #[test]
    fn finds_a_transcript_even_when_the_slug_is_wrong() {
        let home = FakeHome::new();
        let path = home.transcript("/Users/me/my shop", "s-9", &[assistant_text("hi")]);
        assert_eq!(expected_transcript(&home.claude_dir, "s-9", "/Users/me/my shop"), Some(path.clone()));
        assert_eq!(expected_transcript(&home.claude_dir, "s-9", "/somewhere/else"), None);
        assert_eq!(search_transcript(&home.claude_dir, "s-9"), Some(path));
        assert_eq!(search_transcript(&home.claude_dir, "nope"), None);
        assert_eq!(expected_transcript(&home.claude_dir, "../s-9", "/Users/me/my shop"), None);
    }
}
