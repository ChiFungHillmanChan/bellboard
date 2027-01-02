//! Opens an agent in the user's own terminal window: the maker's program, in the chosen folder,
//! with the user's own settings. Nothing is added to its command line but the words that open it: see `Tool::opens`.

use crate::accounts::Account;
use crate::tools::Programs;
use std::path::Path;
#[cfg(any(target_os = "macos", windows, test))]
use std::process::Command;

/// A small script that macOS opens in the user's terminal app. It deletes itself first. The
/// agent starts from the user's own shell, so it gets everything their start-up files set.
#[cfg(any(target_os = "macos", test))]
fn script(program: &Path, words: &[&str], path: &str, folder: &Path, account: &Account) -> String {
    let quote = |text: &str| format!("'{}'", text.replace('\'', r"'\''"));
    // Last, so that a start-up file of the shell cannot lead to another account.
    let variable = match account.variable() {
        Some((name, Some(folder))) => {
            let without: String = account.without().iter().map(|name| format!("-u {name} ")).collect();
            format!("/usr/bin/env {without}{name}={} ", quote(&folder.to_string_lossy()))
        }
        Some((name, None)) => format!("/usr/bin/env -u {name} "),
        None => String::new(),
    };
    let program_dir = program.parent().unwrap_or(Path::new("/")).to_string_lossy();
    format!(
        r#"#!/bin/sh
rm -f -- "$0"
cd -- {folder} || exit 1
clear
case "$SHELL" in
*/zsh | */bash) exec "$SHELL" -ilc 'PATH="$PATH:$0"; export PATH; exec "$@"' {program_dir} {variable}{program} ;;
esac
export PATH={path}
exec {variable}{program}
"#,
        folder = quote(&folder.to_string_lossy()),
        program_dir = quote(&program_dir),
        program = quote(&program.to_string_lossy()) + &words.iter().map(|word| format!(" {word}")).collect::<String>(),
        path = quote(path),
    )
}

#[cfg(target_os = "macos")]
pub fn open_in_terminal(program: &Path, words: &[&str], programs: &Programs, folder: &Path, account: &Account, scratch: &Path) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    std::fs::create_dir_all(scratch)?;
    let name = program.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let time = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    let file = scratch.join(format!("{name}-{time}.command"));
    let text = script(program, words, &programs.path_for(program).to_string_lossy(), folder, account);
    std::fs::OpenOptions::new().write(true).create_new(true).mode(0o700).open(&file)?.write_all(text.as_bytes())?;
    let status = Command::new("/usr/bin/open").arg(&file).status()?;
    if status.success() {
        return Ok(());
    }
    let _ = std::fs::remove_file(&file);
    Err(std::io::Error::other("no terminal app opened"))
}

/// cmd.exe cannot work in such a folder, and would open in the Windows folder instead.
#[cfg(windows)]
pub(crate) fn on_network(folder: &Path) -> bool {
    folder.to_string_lossy().replace('/', "\\").starts_with(r"\\")
}

/// The folder is passed as the working folder, never as text for cmd.exe to interpret. The
/// program is a full path: cmd.exe would otherwise prefer a file of that name in the folder.
#[cfg(windows)]
pub fn open_in_terminal(program: &Path, words: &[&str], programs: &Programs, folder: &Path, account: &Account, _scratch: &Path) -> std::io::Result<()> {
    use std::os::windows::process::CommandExt;
    const CREATE_NEW_CONSOLE: u32 = 0x0000_0010;
    if on_network(folder) {
        return Err(std::io::Error::other("network folders are not supported"));
    }
    let mut command = Command::new("cmd.exe");
    // cmd.exe removes the outer pair of quotes; the inner pair protects the path.
    command.raw_arg(format!("/D /K \"\"{}\"{}\"", program.display(), words.iter().map(|word| format!(" {word}")).collect::<String>())).current_dir(folder).env("PATH", programs.path_for(program));
    // npm's start files call plain `node`: it must not come from the folder either.
    command.env("NoDefaultCurrentDirectoryInExePath", "1");
    account.tell(&mut command);
    command.creation_flags(CREATE_NEW_CONSOLE).spawn().map(|_| ())
}

#[cfg(not(any(target_os = "macos", windows)))]
pub fn open_in_terminal(_: &Path, _: &[&str], _: &Programs, _: &Path, _: &Account, _: &Path) -> std::io::Result<()> {
    Err(std::io::Error::other("not supported on this system"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::usual;

    #[cfg(unix)]
    #[test]
    fn the_script_survives_any_folder_name() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("it's $(touch hacked) \"a\" & `b` 項目");
        std::fs::create_dir_all(&folder).unwrap();
        let program = dir.path().join("my agent");
        std::fs::write(&program, "#!/bin/sh\npwd; echo \"args: $#\"; echo \"$PATH\"; echo \"$CLAUDE_CONFIG_DIR\"; echo \"key: $ANTHROPIC_API_KEY\"\n").unwrap();
        Command::new("chmod").arg("+x").arg(&program).status().unwrap();
        let file = dir.path().join("run.command");
        std::fs::write(&file, script(&program, &[], "/a b:/usr/bin:/bin", &folder, &Account { name: "work".into(), folder: "/it's $HOME".into(), ..usual("claude") })).unwrap();
        let out = Command::new("/bin/sh").arg(&file).env("SHELL", "/bin/fish").env("ANTHROPIC_API_KEY", "x").output().unwrap();
        let text = String::from_utf8_lossy(&out.stdout).into_owned();
        assert!(text.contains(&format!("{}\nargs: 0\n/a b:/usr/bin:/bin\n/it's $HOME\nkey: \n", folder.display())), "{text}");
        assert!(!folder.join("hacked").exists() && !file.exists());
        // The usual account, although the shell names the folder of another one.
        std::fs::write(&file, script(&program, &["chat"], "/usr/bin:/bin", &folder, &usual("claude"))).unwrap();
        let out = Command::new("/bin/sh").arg(&file).env("SHELL", "/bin/fish").env("CLAUDE_CONFIG_DIR", "/wrong").env("ANTHROPIC_API_KEY", "x").output().unwrap();
        let text = String::from_utf8_lossy(&out.stdout);
        assert!(text.ends_with("/usr/bin:/bin\n\nkey: x\n") && text.contains("args: 1\n"), "{out:?}");
    }

    /// Opens a real terminal window, so it runs only when asked for: `cargo test -- --ignored`
    #[cfg(any(target_os = "macos", windows))]
    #[test]
    #[ignore = "opens a terminal window"]
    fn a_terminal_window_runs_the_program_in_the_folder() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("my shop & 項目");
        let bin = dir.path().join("my tools");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::create_dir_all(&bin).unwrap();
        let file = bin.join(if cfg!(windows) { "my-agent.cmd" } else { "my-agent" });
        std::fs::write(&file, if cfg!(windows) { "@echo ran>seen.txt\r\n@exit\r\n" } else { "#!/bin/sh\necho $$ > pid.txt\necho ran > seen.txt\nsleep 4\n" }).unwrap();
        #[cfg(unix)]
        Command::new("chmod").arg("+x").arg(&file).status().unwrap();
        // A file with the same name in the folder must not run instead.
        std::fs::write(folder.join("my-agent.cmd"), "@echo wrong>seen.txt\r\n@exit\r\n").unwrap();
        let programs = Programs::from_dirs(vec![bin]);
        open_in_terminal(&programs.find("my-agent").unwrap(), &[], &programs, &folder, &usual("claude"), &dir.path().join("scratch")).unwrap();
        let seen = (0..150).find_map(|_| {
            std::thread::sleep(std::time::Duration::from_millis(100));
            std::fs::read_to_string(folder.join("seen.txt")).ok().filter(|text| !text.is_empty())
        });
        assert_eq!(seen.as_deref().map(str::trim), Some("ran"));
        #[cfg(target_os = "macos")]
        {
            let pid = std::fs::read_to_string(folder.join("pid.txt")).unwrap().trim().parse().unwrap();
            let place = crate::control::place_of(pid).expect("the window it runs in is found");
            assert!(place.app.ends_with(".app") && place.tty.starts_with("/dev/tty"), "{place:?}");
        }
    }
}
