//! Claude Code tells how much of a plan is used only to a status line. So the sessions that this
//! app opens get one: this app's own program. It writes the limits down, and then runs the status
//! line that the user has, so the screen stays as they made it.
//!
//! A project can bring a status line too. That one is left alone, and then there are no numbers:
//! this app does not run a command of a project in Claude Code's place.

use crate::usage::{claude_limits, Limit};
use serde_json::{json, Value};
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// The first argument with which this app is a status line instead of a window.
pub const WORD: &str = "status-line";
/// Far more than Claude Code sends.
const MOST: u64 = 4_000_000;

fn read_json(path: &Path) -> Option<Value> {
    serde_json::from_slice(&fs::read(path).ok()?).ok()
}

/// The status line for the `--settings` of one session, or nothing when it is better without.
/// `own`: Claude Code's settings file of this account. `notes`: where the limits go.
pub fn setting(program: &Path, notes: &Path, own: &Path, folder: &Path) -> Option<Value> {
    let brings = |name: &str| read_json(&folder.join(".claude").join(name)).is_some_and(|v| !v["statusLine"].is_null());
    if brings("settings.json") || brings("settings.local.json") {
        return None;
    }
    let users = read_json(own).map(|v| v["statusLine"].clone()).filter(Value::is_object);
    // On Windows it is not certain which shell would run the user's own line.
    if cfg!(windows) && users.is_some() {
        return None;
    }
    let words: Option<Vec<String>> = [program, notes, own].iter().map(|path| quoted(path.to_str()?)).collect();
    let words = words?;
    let mut line = users.unwrap_or_else(|| json!({}));
    line["type"] = json!("command");
    line["command"] = json!(format!("{} {WORD} {} {}", words[0], words[1], words[2]));
    Some(line)
}

/// One word for a shell. On Windows that may be Git Bash or PowerShell, and only a plain path
/// with "/" means the same to both.
fn quoted(path: &str) -> Option<String> {
    if cfg!(windows) {
        let path = path.replace('\\', "/");
        let plain = |c: char| c.is_ascii_alphanumeric() || "/:._-~".contains(c);
        return path.chars().all(plain).then_some(path);
    }
    Some(format!("'{}'", path.replace('\'', r"'\''")))
}

/// What the limits were, and when, in milliseconds.
pub fn read(notes: &Path) -> Option<(i64, Vec<Limit>)> {
    let v = read_json(notes)?;
    Some((v["at"].as_i64()?, claude_limits(&v["limits"])))
}

/// The whole program when it runs as a status line. `args`: what comes after `WORD`.
pub fn run(args: impl Iterator<Item = std::ffi::OsString>, now: i64) -> i32 {
    let paths: Vec<PathBuf> = args.map(PathBuf::from).collect();
    let [notes, own] = paths.as_slice() else { return 2 };
    let mut said = vec![];
    let _ = std::io::stdin().take(MOST).read_to_end(&mut said);
    write_down(&said, notes, now);
    let line = read_json(own).and_then(|v| v["statusLine"]["command"].as_str().map(str::to_string));
    line.map_or(0, |line| show(&line, &said))
}

fn write_down(said: &[u8], notes: &Path, now: i64) -> Option<()> {
    let v: Value = serde_json::from_slice(said).ok()?;
    let limits = v.get("rate_limits").filter(|l| !claude_limits(l).is_empty())?;
    fs::create_dir_all(notes.parent()?).ok()?;
    // Two sessions can do this at the same moment.
    let draft = notes.with_extension(format!("{}.new", std::process::id()));
    fs::write(&draft, json!({ "at": now, "limits": limits }).to_string()).ok()?;
    fs::rename(&draft, notes).ok()
}

/// The user's own status line, with the same input, straight to the same output.
fn show(line: &str, said: &[u8]) -> i32 {
    let child = Command::new("/bin/sh").arg("-c").arg(line).stdin(Stdio::piped()).spawn();
    let Ok(mut child) = child else { return 1 };
    if let Some(mut input) = child.stdin.take() {
        let _ = input.write_all(said); // one that does not read it ends early, and that is fine
    }
    child.wait().ok().and_then(|status| status.code()).unwrap_or(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAID: &str = r#"{"session_id":"s","rate_limits":{"five_hour":{"used_percentage":23.5,"resets_at":1800000000}},"cost":{"total_cost_usd":1}}"#;

    #[test]
    fn only_the_limits_are_written_down() {
        let dir = tempfile::tempdir().unwrap();
        let notes = dir.path().join("usage/claude.json");
        write_down(SAID.as_bytes(), &notes, 5).unwrap();
        let text = fs::read_to_string(&notes).unwrap();
        assert!(!text.contains("session_id") && !text.contains("cost"), "{text}");
        let (at, limits) = read(&notes).unwrap();
        assert_eq!((at, limits.len(), limits[0].minutes, limits[0].percent), (5, 1, 300, 23.5));
        // Before the first answer there are none, and the last ones stay.
        for empty in [r#"{"session_id":"s"}"#, r#"{"rate_limits":{}}"#, "", "not json"] {
            assert_eq!(write_down(empty.as_bytes(), &notes, 9), None);
        }
        assert_eq!(read(&notes).unwrap().0, 5);
        assert_eq!(fs::read_dir(notes.parent().unwrap()).unwrap().count(), 1, "no drafts are left");
    }

    #[cfg(unix)]
    #[test]
    fn it_goes_in_front_of_the_users_own_line() {
        let dir = tempfile::tempdir().unwrap();
        let (own, notes, project) = (dir.path().join("settings.json"), dir.path().join("it's/claude.json"), dir.path().join("shop"));
        fs::create_dir_all(project.join(".claude")).unwrap();
        let program = Path::new("/Applications/Bell board.app/b");
        let bare = setting(program, &notes, &own, &project).unwrap();
        let expected = format!("'/Applications/Bell board.app/b' status-line '{}' '{}'", notes.display().to_string().replace('\'', r"'\''"), own.display());
        assert_eq!(bare, json!({ "type": "command", "command": expected }), "without one of the user's");
        fs::write(&own, r#"{"env":{"X":"secret"},"statusLine":{"type":"command","command":"my line","padding":2}}"#).unwrap();
        assert_eq!(setting(program, &notes, &own, &project).unwrap(), json!({ "type": "command", "command": expected, "padding": 2 }), "their other choices stay, and nothing else is taken over");
        fs::write(project.join(".claude/settings.local.json"), r#"{"statusLine":{"type":"command","command":"theirs"}}"#).unwrap();
        assert_eq!(setting(program, &notes, &own, &project), None, "a project's own line is left alone");
    }

    #[cfg(unix)]
    #[test]
    fn the_users_own_line_gets_the_same_words() {
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("out");
        assert_eq!(show(&format!("cat > '{}'; exit 3", out.display()), SAID.as_bytes()), 3);
        assert_eq!(fs::read_to_string(out).unwrap(), SAID);
        assert_eq!(show("true", &vec![b'x'; 300_000]), 0, "one that reads nothing");
    }
}
