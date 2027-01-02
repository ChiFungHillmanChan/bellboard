//! What an account that was added has in common with the usual one: the user's settings, instructions, skills and plugins,
//! and of Claude Code the conversations too. Its folder gets links to them, so there is one of each, and a change made with
//! one account counts for the other. What is there already is never replaced, and a sign-in is never among them.

use crate::accounts::{real, Account};
use crate::tools::{CLAUDE, CODEX};
use serde::de::IgnoredAny;
use serde::Deserialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
#[cfg(windows)]
use std::process::Stdio;
use std::{fs, io};

/// For each tool what is linked, by its name in the folder. Never what the tool keeps for one account or for one program
/// that runs. The plugins go with the settings: these switch them on, and without the folder they are not there.
const SHARED: &[(&str, &[&str])] = &[
    (CLAUDE, &["settings.json", "keybindings.json", "CLAUDE.md", "skills", "commands", "agents", "rules", "plugins", "projects", "history.jsonl"]),
    (CODEX, &["config.toml", "AGENTS.md", "rules", "skills", "hooks", "hooks.json", "keybindings.json", "plugins"]),
    ("grok", &["config.toml", "AGENTS.md", "skills", "plugins"]),
    // The other settings of these two say how the user has signed in.
    ("kimi", &["tui.toml", "mcp.json", "AGENTS.md", "skills"]),
    ("qwen", &["QWEN.md", "skills", "commands"]),
];

/// Whether an account of this tool can have the setup of the usual one.
pub fn can_share(tool: &str) -> bool {
    SHARED.iter().any(|(id, _)| *id == tool)
}

/// Links what the usual account has and this one has not, and says what both have, each for itself: that stays so. Done
/// again before every start, as the user can have made more since. What cannot be linked now is tried again then.
pub fn share(usual: &Account, account: &Account) -> Vec<&'static str> {
    let names = SHARED.iter().find(|(id, _)| *id == account.tool).map_or(&[][..], |(_, names)| names);
    if usual.tool != account.tool || account.of_cswap() || real(&usual.folder) == real(&account.folder) {
        return vec![];
    }
    let has_its_own = |name: &&str| {
        let (its, own) = (usual.folder.join(name), account.folder.join(name));
        if !its.exists() {
            return false;
        }
        if fs::symlink_metadata(&own).is_err_and(|e| e.kind() == io::ErrorKind::NotFound) {
            let _ = link(&its, &own);
        }
        own.exists() && real(&own) != real(&its)
    };
    names.iter().copied().filter(has_its_own).collect()
}

#[cfg(unix)]
fn link(its: &Path, own: &Path) -> io::Result<()> {
    std::os::unix::fs::symlink(its, own)
}

/// Not every user of Windows may make links. Everyone may make this other kind for a folder. Of a file there is a copy
/// then, and it is made once: what is changed later in the one is not in the other. A copy of the history would be half of it.
#[cfg(windows)]
fn link(its: &Path, own: &Path) -> io::Result<()> {
    use std::os::windows::fs::{symlink_dir, symlink_file};
    if its.is_dir() {
        return symlink_dir(its, own).or_else(|_| junction(its, own));
    }
    symlink_file(its, own).or_else(|why| if its.extension().is_some_and(|e| e == "jsonl") { Err(why) } else { fs::copy(its, own).map(|_| ()) })
}

/// By the command that Windows has for it. In a path it would take `%` for the name of a variable.
#[cfg(windows)]
fn junction(its: &Path, own: &Path) -> io::Result<()> {
    use std::os::windows::process::CommandExt;
    let (its, own) = (its.to_string_lossy(), own.to_string_lossy());
    if its.contains('%') || own.contains('%') {
        return Err(io::Error::other("a path with %"));
    }
    let mut command = std::process::Command::new("cmd.exe");
    command.raw_arg(format!("/D /S /C \"mklink /J \"{own}\" \"{its}\"\"")).creation_flags(crate::cli::CREATE_NO_WINDOW);
    let made = command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status()?;
    if made.success() { Ok(()) } else { Err(io::Error::other("no junction was made")) }
}

/// The file in which the usual account of Claude Code has the servers (MCP) that the user has added for all folders. Given
/// to Claude Code as it is (`--mcp-config`), which reads only the servers in it, so nothing of it is copied. Nothing if it
/// names none: Claude Code does not start with such a file. Those of a tool whose settings have them come with these.
pub fn servers(home: &Path, usual: &Account) -> Option<PathBuf> {
    #[derive(Deserialize)]
    struct File {
        #[serde(rename = "mcpServers")]
        servers: HashMap<String, IgnoredAny>,
    }
    let file = if usual.told { &usual.folder } else { home }.join(".claude.json");
    let has = usual.tool == CLAUDE && serde_json::from_slice::<File>(&fs::read(&file).ok()?).is_ok_and(|there| !there.servers.is_empty());
    has.then_some(file)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Home(tempfile::TempDir, Account, Account);

    /// The usual account of a tool with some of its setup, and another one with an empty folder.
    fn home(tool: &'static str, folder: &str, there: &[&str]) -> Home {
        let dir = tempfile::tempdir().unwrap();
        let account = |name: &str, folder: String| Account { tool, name: name.into(), folder: dir.path().join(folder), told: false };
        let (usual, work) = (account("", folder.into()), account("work", format!("{folder}-work")));
        fs::create_dir(&usual.folder).unwrap();
        fs::create_dir(&work.folder).unwrap();
        for name in there {
            put(&usual.folder.join(name), "the usual one's");
        }
        Home(dir, usual, work)
    }

    /// A name with "/" at its end is a folder.
    fn put(path: &Path, text: &str) {
        if path.to_string_lossy().ends_with('/') {
            return fs::create_dir_all(path).unwrap();
        }
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn names(folder: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(folder).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        names.sort();
        names
    }

    #[test]
    fn an_account_has_the_setup_of_the_usual_one_and_a_change_counts_for_both() {
        let Home(_dir, usual, work) = home(CLAUDE, ".claude", &["settings.json", "skills/review/SKILL.md", "projects/-w-shop/a-1.jsonl", "sessions/1.json", ".credentials.json"]);
        assert_eq!(share(&usual, &work), Vec::<&str>::new());
        assert_eq!(names(&work.folder), ["projects", "settings.json", "skills"], "no sign-in, and nothing of one program that runs");
        assert_eq!(fs::read_to_string(work.folder.join("skills/review/SKILL.md")).unwrap(), "the usual one's");
        fs::write(work.folder.join("projects/-w-shop/b-2.jsonl"), "said with the other account").unwrap();
        assert_eq!(names(&usual.folder.join("projects/-w-shop")), ["a-1.jsonl", "b-2.jsonl"]);
        #[cfg(unix)]
        {
            fs::write(work.folder.join("settings.json"), "changed").unwrap();
            assert_eq!(fs::read_to_string(usual.folder.join("settings.json")).unwrap(), "changed");
        }
    }

    #[test]
    fn what_is_there_already_is_never_replaced() {
        let Home(_dir, usual, work) = home(CLAUDE, ".claude", &["settings.json", "projects/", "CLAUDE.md"]);
        fs::write(work.folder.join("settings.json"), "its own").unwrap();
        fs::create_dir(work.folder.join("projects")).unwrap();
        for _ in 0..2 {
            assert_eq!(share(&usual, &work), ["settings.json", "projects"], "the user is told what stays its own");
            assert_eq!(fs::read_to_string(work.folder.join("settings.json")).unwrap(), "its own");
            assert_eq!(names(&work.folder), ["CLAUDE.md", "projects", "settings.json"]);
        }
    }

    #[test]
    fn what_the_user_adds_later_is_there_at_the_next_start() {
        let Home(_dir, usual, work) = home(CODEX, ".codex", &["config.toml", "auth.json", "sessions/2026/a.jsonl"]);
        share(&usual, &work);
        assert_eq!(names(&work.folder), ["config.toml"], "neither the sign-in nor the conversations of Codex");
        put(&usual.folder.join("skills/x/SKILL.md"), "new");
        assert_eq!(share(&usual, &work), Vec::<&str>::new(), "a link from before is not something of its own");
        assert_eq!(names(&work.folder), ["config.toml", "skills"]);
    }

    /// What is linked would else be a link to itself, and the setup would be gone.
    #[test]
    fn nothing_is_linked_into_the_usual_folder_or_into_one_of_cswap() {
        let Home(dir, usual, work) = home(CLAUDE, ".claude", &["settings.json"]);
        let cswap = Account { folder: dir.path().join(".claude-swap-backup/sessions/1-me_example.com"), ..work.clone() };
        fs::create_dir_all(&cswap.folder).unwrap();
        for account in [&usual, &Account { folder: usual.folder.clone(), ..work.clone() }, &cswap] {
            share(&usual, account);
        }
        assert_eq!((names(&usual.folder), names(&cswap.folder)), (vec!["settings.json".to_string()], vec![]));
        assert_eq!(fs::read_to_string(usual.folder.join("settings.json")).unwrap(), "the usual one's");
    }

    #[cfg(windows)]
    #[test]
    fn a_folder_is_shared_also_by_a_user_who_may_not_make_links() {
        let Home(_dir, usual, work) = home(CLAUDE, ".claude", &["my skills & more/a.md"]);
        let (its, own) = (usual.folder.join("my skills & more"), work.folder.join("my skills & more"));
        junction(&its, &own).unwrap();
        fs::write(own.join("b.md"), "new").unwrap();
        assert_eq!(names(&its), ["a.md", "b.md"]);
        assert_eq!(real(&own), real(&its));
    }

    #[test]
    fn no_sign_in_is_ever_shared() {
        for (tool, names) in SHARED {
            for sign_in in [".claude.json", ".credentials.json", "auth.json", "credentials", "oauth_creds.json", "sessions"] {
                assert!(!names.contains(&sign_in), "{sign_in} of {tool}");
            }
        }
    }

    /// Claude Code does not start with a file that names no server (seen with 2.1.358).
    #[test]
    fn the_servers_are_read_where_the_usual_account_has_them_and_only_if_there_are_some() {
        let Home(dir, usual, _) = home(CLAUDE, ".claude", &[]);
        let (home, file) = (dir.path(), dir.path().join(".claude.json"));
        assert_eq!(servers(home, &usual), None, "no file");
        for none in [r#"{"numStartups":3}"#, r#"{"mcpServers":{}}"#, r#"{"mcpServers":[]}"#, "{"] {
            fs::write(&file, none).unwrap();
            assert_eq!(servers(home, &usual), None, "{none}");
        }
        fs::write(&file, r#"{"mcpServers":{"demo":{"command":"demo"}}}"#).unwrap();
        assert_eq!(servers(home, &usual), Some(file.clone()));
        // Where the user's own settings name a folder, that one has the file too.
        let told = Account { told: true, ..usual.clone() };
        assert_eq!(servers(home, &told), None);
        fs::copy(&file, usual.folder.join(".claude.json")).unwrap();
        assert_eq!(servers(home, &told), Some(usual.folder.join(".claude.json")));
        assert_eq!(servers(home, &Account { tool: CODEX, ..usual }), None, "those of Codex are in its settings");
    }
}
