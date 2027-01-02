//! Ending an agent, and bringing its window to the front.

#[cfg(any(target_os = "macos", test))]
use crate::procs::ancestors;
use crate::procs::{below, running, Started};
use crate::accounts::Account;
use crate::tools::Programs;
use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

/// How long an agent gets to save its work and finish.
const GRACE: Duration = Duration::from_secs(6);

/// Asks a process to end. `true` when it has. `seen_at` is when the board says it started: a
/// process that is newer than that only has the same number and is left alone. What it still ran ends after it.
pub fn end(pid: u32, seen_at: Option<i64>, force: bool) -> bool {
    let same = || running(&[pid]).get(&pid).is_some_and(|started| seen_at.is_none_or(|at| *started <= at + 60_000));
    if pid <= 1 || !same() {
        return true;
    }
    let under = below(pid);
    signal(pid, force);
    let deadline = Instant::now() + GRACE;
    while Instant::now() < deadline {
        if !same() {
            end_rest(under);
            return true;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    false
}

/// Ends what is left of an agent that has ended: `under` is what `below` said while it ran. An agent gives each command
/// a group of its own, so none of them hears that the agent is closed, and one that is ended by force cannot end them
/// itself. What somebody has detached from it was not below it any more, and goes on. Returns at once.
pub fn end_rest(under: Started) {
    let left = move |force| {
        let pids: Vec<u32> = under.iter().map(|(pid, _)| *pid).collect();
        let now = running(&pids);
        let same = under.iter().filter(|(pid, began)| now.get(pid) == Some(&(*began as i64 * 1000)));
        same.map(|(pid, _)| signal(*pid, force)).count()
    };
    if left(false) > 0 {
        std::thread::spawn(move || {
            std::thread::sleep(GRACE);
            left(true);
        });
    }
}

#[cfg(unix)]
fn signal(pid: u32, force: bool) {
    // SAFETY: sends a signal, nothing else.
    unsafe { libc::kill(pid as i32, if force { libc::SIGKILL } else { libc::SIGTERM }) };
}

/// A console program on Windows cannot be asked from outside; it and what it started are ended.
#[cfg(windows)]
fn signal(pid: u32, _force: bool) {
    let mut command = Command::new("taskkill");
    command.args(["/T", "/F", "/PID", &pid.to_string()]);
    crate::cli::behind(&mut command);
    let _ = command.output();
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Background {
    /// `claude stop`: the conversation is kept.
    Stop,
    /// `claude rm`: takes an ended session off Claude's own list. Claude refuses when its
    /// worktree still holds work, and keeps the conversation.
    Remove,
}

/// Claude Code's own commands for its background sessions. The error is its own message.
pub fn background(what: Background, claude: &Path, programs: &Programs, home: &Path, account: &Account, job: &str) -> Result<(), String> {
    if job.is_empty() || !job.chars().all(|c| c.is_ascii_alphanumeric()) {
        return Err("not a session id".into());
    }
    let mut command = Command::new(claude);
    command.args([if what == Background::Stop { "stop" } else { "rm" }, job]).current_dir(home).env("PATH", programs.path_for(claude));
    account.tell(&mut command);
    command.stdin(std::process::Stdio::null());
    crate::cli::behind(&mut command);
    let out = command.output().map_err(|e| e.to_string())?;
    if out.status.success() {
        return Ok(());
    }
    let text = [out.stderr, out.stdout].iter().map(|b| String::from_utf8_lossy(b).trim().to_string()).find(|t| !t.is_empty());
    Err(text.unwrap_or_else(|| out.status.to_string()))
}

/// The terminal window that a process runs in.
#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    pub(crate) app: String,
    pub(crate) tty: String,
}

/// `None` when there is no window, for example inside tmux.
#[cfg(target_os = "macos")]
pub fn place_of(pid: u32) -> Option<Place> {
    let bundle = |exe: &Path| exe.to_str().and_then(|e| e.find(".app/").map(|i| e[..i + 4].to_string()));
    let app = ancestors(pid).iter().skip(1).filter_map(|(_, exe)| bundle(exe)).next_back()?;
    let out = Command::new("/bin/ps").args(["-o", "tty=", "-p", &pid.to_string()]).output().ok()?;
    Some(Place { app, tty: format!("/dev/{}", String::from_utf8_lossy(&out.stdout).trim()) })
}

#[cfg(target_os = "macos")]
impl Place {
    /// Terminal and iTerm2 can be told which tab. The first time, macOS asks the user whether
    /// they agree.
    fn tell(&self, terminal: &str, iterm: &str) -> bool {
        let script = match self.app.rsplit('/').next() {
            Some("Terminal.app") => terminal,
            Some("iTerm.app") => iterm,
            _ => return false,
        };
        let out = Command::new("/usr/bin/osascript").args(["-e", script, &self.tty]).output();
        out.is_ok_and(|o| o.status.success() && o.stdout.starts_with(b"done"))
    }

    pub fn show(&self) -> bool {
        self.tell(TERMINAL, ITERM) || Command::new("/usr/bin/open").arg("-a").arg(&self.app).status().is_ok_and(|s| s.success())
    }

    /// Only a window with nothing else in it: one tab, and no program running.
    pub fn close(&self) -> bool {
        self.tell(TERMINAL_CLOSE, ITERM_CLOSE)
    }
}

#[cfg(target_os = "macos")]
const TERMINAL: &str = r#"on run argv
  tell application "Terminal"
    repeat with w in windows
      repeat with t in tabs of w
        if tty of t is (item 1 of argv) then
          set selected of t to true
          if miniaturized of w then set miniaturized of w to false
          set index of w to 1
          activate
          return "done"
        end if
      end repeat
    end repeat
  end tell
  return "none"
end run"#;

#[cfg(target_os = "macos")]
const ITERM: &str = r#"on run argv
  tell application "iTerm2"
    repeat with w in windows
      repeat with t in tabs of w
        repeat with s in sessions of t
          if tty of s is (item 1 of argv) then
            select w
            select t
            select s
            activate
            return "done"
          end if
        end repeat
      end repeat
    end repeat
  end tell
  return "none"
end run"#;

#[cfg(target_os = "macos")]
const TERMINAL_CLOSE: &str = r#"on run argv
  tell application "Terminal"
    repeat with w in windows
      if (count of tabs of w) is 1 and tty of tab 1 of w is (item 1 of argv) and not busy of tab 1 of w then
        close w
        return "done"
      end if
    end repeat
  end tell
  return "none"
end run"#;

#[cfg(target_os = "macos")]
const ITERM_CLOSE: &str = r#"on run argv
  tell application "iTerm2"
    repeat with w in windows
      if (count of tabs of w) is 1 and (count of sessions of tab 1 of w) is 1 then
        if tty of session 1 of tab 1 of w is (item 1 of argv) and not is processing of session 1 of tab 1 of w then
          close w
          return "done"
        end if
      end if
    end repeat
  end tell
  return "none"
end run"#;

#[cfg(windows)]
pub fn place_of(pid: u32) -> Option<Place> {
    Some(Place { app: String::new(), tty: pid.to_string() })
}

#[cfg(windows)]
impl Place {
    pub fn show(&self) -> bool {
        use windows_sys::Win32::System::Console::{AttachConsole, FreeConsole, GetConsoleWindow};
        use windows_sys::Win32::UI::WindowsAndMessaging::{GetAncestor, IsIconic, SetForegroundWindow, ShowWindow, GA_ROOTOWNER, SW_RESTORE};
        let Ok(pid) = self.tty.parse() else { return false };
        // SAFETY: plain calls. This app has no console of its own, so it borrows the agent's for
        // a moment. In Windows Terminal that window is a hidden one that the real one owns.
        unsafe {
            FreeConsole();
            if AttachConsole(pid) == 0 {
                return false;
            }
            let window = GetAncestor(GetConsoleWindow(), GA_ROOTOWNER);
            FreeConsole();
            if window.is_null() {
                return false;
            }
            if IsIconic(window) != 0 {
                ShowWindow(window, SW_RESTORE);
            }
            SetForegroundWindow(window) != 0
        }
    }

    pub fn close(&self) -> bool {
        false
    }
}

#[cfg(not(any(target_os = "macos", windows)))]
pub fn place_of(_: u32) -> Option<Place> {
    None
}

#[cfg(not(any(target_os = "macos", windows)))]
impl Place {
    pub fn show(&self) -> bool {
        false
    }
    pub fn close(&self) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ends_exactly_the_process_it_was_shown() {
        let mut child = if cfg!(windows) { Command::new("ping") } else { Command::new("sleep") };
        let mut child = child.args(if cfg!(windows) { &["-n", "60", "127.0.0.1"][..] } else { &["60"] }).stdout(std::process::Stdio::null()).spawn().unwrap();
        let pid = child.id();
        let started = running(&[pid])[&pid];
        assert!(ancestors(pid).iter().any(|(p, _)| *p == std::process::id()));
        assert!(end(pid, Some(started - 600_000), false), "that one has already ended");
        assert!(child.try_wait().unwrap().is_none(), "and the newer process with its number was left alone");
        let reaper = std::thread::spawn(move || child.wait());
        assert!(end(pid, Some(started), false));
        reaper.join().unwrap().unwrap();
        assert!(end(pid, Some(started), true) && end(0, None, false) && end(1, None, false));
    }

    /// Also where it runs in the window of another app. On Windows `taskkill` does all of it.
    #[cfg(unix)]
    #[test]
    fn what_an_agent_still_runs_ends_with_it() {
        for force in [false, true] {
            let mut agent = Command::new("/bin/sh").args(["-c", "set -m; sleep 60 & wait"]).spawn().unwrap();
            let pid = agent.id();
            let deadline = Instant::now() + Duration::from_secs(10);
            let under = loop {
                let under: Vec<u32> = below(pid).iter().map(|(pid, _)| *pid).collect();
                if !under.is_empty() {
                    break under;
                }
                assert!(Instant::now() < deadline, "the command runs");
            };
            let reaper = std::thread::spawn(move || agent.wait());
            assert!(end(pid, None, force));
            reaper.join().unwrap().unwrap();
            while !running(&under).is_empty() {
                assert!(Instant::now() < deadline, "{under:?} are still there");
                std::thread::sleep(Duration::from_millis(50));
            }
        }
    }

    #[test]
    fn only_a_plain_id_reaches_claude() {
        for bad in ["", "--all", "a b", "../x"] {
            assert!(background(Background::Remove, Path::new("/nope"), &Programs::default(), Path::new("/"), &crate::testkit::usual("claude"), bad).unwrap_err().contains("not a session id"));
        }
    }

    #[cfg(unix)]
    #[test]
    fn the_reason_is_claudes_own() {
        let dir = tempfile::tempdir().unwrap();
        let claude = dir.path().join("claude");
        std::fs::write(&claude, "#!/bin/sh\n[ \"$1 $2\" = 'stop ab12' ] || { echo 'it still has work' >&2; exit 1; }\n").unwrap();
        Command::new("chmod").arg("+x").arg(&claude).status().unwrap();
        let run = |what| background(what, &claude, &Programs::default(), dir.path(), &crate::testkit::usual("claude"), "ab12");
        assert_eq!((run(Background::Stop), run(Background::Remove)), (Ok(()), Err("it still has work".into())));
    }
}
