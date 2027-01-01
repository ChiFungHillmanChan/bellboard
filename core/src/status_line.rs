//! Claude Code tells how much of a plan is used only to a status line. So the sessions that this
//! app opens get one: this app's own program. It writes the limits down, and then runs the status
//! line that the user has, so the screen stays as they made it.
//!
//! A project can bring a status line too. That one is left alone, and then there are no numbers:
//! this app does not run a command of a project in Claude Code's place.

use crate::usage::{claude_limits, Limit};
use serde::Deserialize;
use serde_json::{json, Value};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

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

/// The limits in `notes` belong to whoever is signed in to that account. Once that is someone
/// else, they go. Whose they were is kept only as a number that says nothing by itself.
pub fn signed_in(notes: &Path, email: &str) {
    let who = email.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |sum, byte| (sum ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3));
    let (who, file) = (format!("{who:016x}"), notes.with_extension("who"));
    let before = fs::read_to_string(&file).ok();
    if before.as_ref() == Some(&who) {
        return;
    }
    // Without anyone before, they come from the session in which this person has just signed in.
    if before.is_some() {
        let _ = fs::remove_file(notes);
    }
    let _ = notes.parent().map(fs::create_dir_all);
    let _ = fs::write(file, who);
}

/// What the limits were, and when, in milliseconds.
pub fn read(notes: &Path) -> Option<(i64, Vec<Limit>)> {
    let v = read_json(notes)?;
    let all = v["all"].as_array().map(|all| all.iter().filter_map(|one| Limit::deserialize(one).ok()).collect());
    Some((v["at"].as_i64()?, all.unwrap_or_else(|| claude_limits(&v["limits"]))))
}

/// Writes down what Claude Code has said when it was asked. That has the limits for single models too, and it is still
/// known after a new start of the app.
pub fn keep(notes: &Path, at: i64, limits: &[Limit]) {
    let _ = write(notes, &json!({ "at": at, "all": limits }));
}

/// The whole program when it runs as a status line. `args`: what comes after `WORD`.
pub fn run(args: impl Iterator<Item = std::ffi::OsString>, now: i64) -> i32 {
    let paths: Vec<PathBuf> = args.map(PathBuf::from).collect();
    let [notes, own] = paths.as_slice() else { return 2 };
    let mut said = vec![];
    let _ = std::io::stdin().take(MOST).read_to_end(&mut said);
    write_down(&said, notes, now);
    let line = read_json(own).and_then(|v| v["statusLine"]["command"].as_str().map(str::to_string));
    line.map_or(0, |line| go_on_as(&line, &said))
}

fn write_down(said: &[u8], notes: &Path, now: i64) -> Option<()> {
    let v: Value = serde_json::from_slice(said).ok()?;
    let known = |name: &&str| v["rate_limits"][*name]["used_percentage"].is_number();
    let limit = |name: &str| (name.to_string(), json!({ "used_percentage": v["rate_limits"][name]["used_percentage"], "resets_at": v["rate_limits"][name]["resets_at"].as_i64() }));
    let limits: serde_json::Map<String, Value> = ["five_hour", "seven_day"].iter().filter(|name| known(name)).map(|name| limit(name)).collect();
    if limits.is_empty() {
        return None;
    }
    write(notes, &json!({ "at": now, "limits": limits }))
}

fn write(notes: &Path, said: &Value) -> Option<()> {
    fs::create_dir_all(notes.parent()?).ok()?;
    // Two sessions can do this at the same moment.
    let draft = notes.with_extension(format!("{}.new", std::process::id()));
    fs::write(&draft, said.to_string()).ok()?;
    fs::rename(&draft, notes).ok()
}

/// Becomes the user's own status line, with the same input and the same output. It takes the place
/// of this program, so whatever ends this one ends theirs too.
#[cfg(unix)]
fn go_on_as(line: &str, said: &[u8]) -> i32 {
    use std::os::unix::process::CommandExt;
    if let Ok(mut command) = users_own(line, said) {
        let _failed = command.exec();
    }
    1
}
/// It was not there when the session began: `setting` leaves such a session alone on Windows.
#[cfg(not(unix))]
fn go_on_as(_: &str, _: &[u8]) -> i32 {
    0
}

#[cfg(unix)]
fn users_own(line: &str, said: &[u8]) -> std::io::Result<std::process::Command> {
    use std::io::{Seek, Write};
    use std::os::unix::fs::OpenOptionsExt;
    // From a file without a name: nobody has to stay to pass it on, and nothing is left behind.
    let time = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    let path = std::env::temp_dir().join(format!("bellboard-{}-{time}", std::process::id()));
    let mut input = fs::OpenOptions::new().read(true).write(true).create_new(true).mode(0o600).open(&path)?;
    fs::remove_file(&path)?;
    input.write_all(said)?;
    input.rewind()?;
    let mut command = std::process::Command::new("/bin/sh");
    command.arg("-c").arg(line).stdin(input);
    Ok(command)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAID: &str = r#"{"session_id":"s","rate_limits":{"five_hour":{"used_percentage":23.5,"resets_at":1800000000,"by":"cost"},"seven_day":{},"cost":7},"cost":{"total_cost_usd":1}}"#;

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

    #[test]
    fn what_was_asked_for_is_still_known_later() {
        let dir = tempfile::tempdir().unwrap();
        let notes = dir.path().join("usage/claude-cswap-1.json");
        let limits = [Limit { models: String::new(), minutes: 10_080, percent: 56.0, resets_at: Some(9) }, Limit { models: "Fable".into(), minutes: 10_080, percent: 77.0, resets_at: None }];
        keep(&notes, 5, &limits);
        assert_eq!(read(&notes), Some((5, limits.to_vec())));
        write_down(SAID.as_bytes(), &notes, 9).unwrap();
        assert_eq!(read(&notes).map(|(at, limits)| (at, limits.len())), Some((9, 1)), "a session has said something newer");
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
        let run = |line: &str, said: &[u8]| users_own(line, said).unwrap().status().unwrap().code();
        assert_eq!(run(&format!("cat > '{}'; exit 3", out.display()), SAID.as_bytes()), Some(3));
        assert_eq!(fs::read_to_string(out).unwrap(), SAID);
        assert_eq!(run("true", &vec![b'x'; 300_000]), Some(0), "one that reads nothing");
    }

    #[test]
    fn someone_else_signs_in_to_the_same_account() {
        let dir = tempfile::tempdir().unwrap();
        let notes = dir.path().join("usage/claude-lab.json");
        // A new account: the first answer comes before this app has asked who it is.
        write_down(SAID.as_bytes(), &notes, 5).unwrap();
        signed_in(&notes, "ann@example.com");
        assert_eq!(read(&notes).unwrap().0, 5);
        signed_in(&notes, "ann@example.com");
        assert!(read(&notes).is_some());
        signed_in(&notes, "bob@example.com");
        assert_eq!(read(&notes), None, "these were not Bob's");
        write_down(SAID.as_bytes(), &notes, 9).unwrap();
        signed_in(&notes, "bob@example.com");
        assert_eq!(read(&notes).unwrap().0, 9);
        assert!(!fs::read_to_string(notes.with_extension("who")).unwrap().contains("bob"));
    }
}
