//! `claude agents --json`: the supported source. It is slower than the status files, but it
//! also knows background sessions and still works if the file format changes.

use crate::accounts::Account;
use crate::sessions::session_from;
use crate::tools::Programs;
use crate::types::{Session, Source};
use serde_json::Value;
use std::io::Read;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const TIMEOUT: Duration = Duration::from_secs(10);
/// Three missed refreshes: from then on the last answer is too old to show.
const TRUST: Duration = Duration::from_secs(90);

pub fn parse_agents_json(text: &str) -> Result<Vec<Session>, String> {
    let rows: Vec<Value> = serde_json::from_str(text)
        .map_err(|_| "`claude agents --json` did not print the expected list".to_string())?;
    Ok(rows
        .iter()
        .filter(|v| v.is_object())
        .map(|v| session_from(v, v["status"].as_str().or(v["state"].as_str()).unwrap_or(""), Source::Cli))
        .collect())
}

pub const NOT_INSTALLED: &str = "Claude Code was not found on this computer";

pub fn run_claude_agents(claude: &Path, programs: &Programs, home: &Path, account: &Account) -> Result<String, String> {
    let mut command = Command::new(claude);
    command.args(["agents", "--json"]).current_dir(home).env("PATH", programs.path_for(claude));
    command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    if let Some((name, folder)) = account.variable() {
        command.env(name, folder);
    }
    hide_console(&mut command);
    match answer_within(command, TIMEOUT)? {
        (true, text) => Ok(text),
        (false, _) => Err("`claude agents --json` failed".into()),
    }
}

/// The PATH the user has in a terminal. macOS gives apps a much shorter one.
#[cfg(unix)]
pub fn login_shell_path() -> Option<String> {
    let shell = std::env::var_os("SHELL").unwrap_or_else(|| "/bin/zsh".into());
    let mut command = Command::new(shell);
    command.args(["-ilc", "printf '\\n@PATH@%s\\n' \"$PATH\""]);
    path_from(command, TIMEOUT)
}

/// Start-up files may print things of their own, and may leave a program running that keeps
/// the output open: the answer is complete with its own line.
#[cfg(unix)]
fn path_from(mut command: Command, timeout: Duration) -> Option<String> {
    use std::io::{BufRead, BufReader};
    let mut child = command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
    let lines = BufReader::new(child.stdout.take()?).lines();
    let (send, receive) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let path = lines.map_while(Result::ok).find_map(|line| line.strip_prefix("@PATH@").map(str::to_string));
        let _ = send.send(path);
    });
    let path = receive.recv_timeout(timeout).ok().flatten();
    stop(&mut child);
    path
}
#[cfg(not(unix))]
pub fn login_shell_path() -> Option<String> {
    None
}

/// Without this a black console window would flash up on Windows every 30 seconds.
#[cfg(windows)]
pub(crate) fn hide_console(command: &mut Command) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    command.creation_flags(CREATE_NO_WINDOW);
}
#[cfg(not(windows))]
pub(crate) fn hide_console(_: &mut Command) {}

pub(crate) fn stop(child: &mut Child) {
    // An npm install on Windows is cmd.exe running node: end both, not only cmd.exe.
    #[cfg(windows)]
    {
        let mut kill = Command::new("taskkill");
        kill.args(["/T", "/F", "/PID", &child.id().to_string()]);
        kill.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        hide_console(&mut kill);
        let _ = kill.status();
    }
    let _ = child.kill();
    let _ = child.wait();
}

/// What a program printed, and whether it ended well.
pub(crate) fn answer_within(mut command: Command, timeout: Duration) -> Result<(bool, String), String> {
    let name = crate::tools::stem(&command.get_program().to_string_lossy()).to_string();
    let mut child = command.spawn().map_err(|e| format!("could not start {name}: {e}"))?;
    let mut stdout = child.stdout.take().ok_or("it has no output")?;
    let (send, receive) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut text = String::new();
        let _ = send.send(stdout.read_to_string(&mut text).map(|_| text));
    });
    let deadline = Instant::now() + timeout;
    let text = receive.recv_timeout(timeout);
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(10)),
            _ => {
                stop(&mut child);
                return Err(format!("{name} did not answer within {} s", timeout.as_secs()));
            }
        }
    };
    let text = text.map_err(|e| e.to_string())?.map_err(|e| e.to_string())?;
    Ok((status.success(), text))
}

pub type RunCli = Box<dyn Fn() -> Result<String, String> + Send + Sync>;

#[derive(Clone, Default)]
pub struct CliState {
    pub list: Vec<Session>,
    /// It has answered, recently enough to believe.
    pub worked: bool,
    pub last_error: Option<String>,
}

/// One `CliSource` for each account.
pub struct Clis {
    make: Box<dyn Fn(&Account) -> RunCli + Send + Sync>,
    open: Mutex<HashMap<String, Arc<CliSource>>>,
}

impl Clis {
    pub fn new(make: impl Fn(&Account) -> RunCli + Send + Sync + 'static) -> Self {
        Clis { make: Box::new(make), open: Mutex::default() }
    }

    pub fn of(&self, account: &Account) -> Arc<CliSource> {
        let mut open = self.open.lock().unwrap_or_else(|e| e.into_inner());
        open.entry(account.id()).or_insert_with(|| Arc::new(CliSource::new((self.make)(account)))).clone()
    }
}

/// Keeps the last good answer for a while. `refresh` can take a second, so it runs on its own thread.
pub struct CliSource {
    run: RunCli,
    state: Mutex<(CliState, Option<Instant>)>,
}

impl CliSource {
    pub fn new(run: RunCli) -> Self {
        CliSource { run, state: Mutex::default() }
    }

    pub fn refresh(&self) {
        let answer = (self.run)().and_then(|text| parse_agents_json(&text));
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        match answer {
            Ok(list) => *state = (CliState { list, worked: true, last_error: None }, Some(Instant::now())),
            Err(reason) => state.0.last_error = Some(reason),
        }
    }

    pub fn state(&self) -> CliState {
        self.state_at(Instant::now())
    }

    pub fn state_at(&self, now: Instant) -> CliState {
        let (state, answered) = &*self.state.lock().unwrap_or_else(|e| e.into_inner());
        if answered.is_some_and(|at| now.saturating_duration_since(at) <= TRUST) {
            return state.clone();
        }
        CliState { last_error: state.last_error.clone(), ..CliState::default() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::Status;

    #[test]
    fn maps_state_to_status_and_tolerates_missing_fields() {
        let s = &parse_agents_json(r#"[{"sessionId":"b1","state":"blocked","kind":"background"}]"#).unwrap()[0];
        assert_eq!((s.key.as_str(), s.pid, s.status, s.kind.as_str(), s.source), ("claude:b1", None, Status::Blocked, "background", Source::Cli));
        for bad in ["not json", "{}", ""] {
            assert!(parse_agents_json(bad).is_err(), "{bad}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn reports_failure_slowness_and_a_missing_program() {
        let sh = |script: &str, ms: u64| {
            let mut c = Command::new("/bin/sh");
            c.args(["-c", script]).stdout(Stdio::piped());
            answer_within(c, Duration::from_millis(ms))
        };
        assert_eq!(sh("printf '[]'", 5_000), Ok((true, "[]".into())));
        assert!(login_shell_path().is_some_and(|path| path.contains("/usr/bin")));
        assert_eq!(sh("printf no; exit 3", 5_000), Ok((false, "no".into())));
        assert!(sh("exec sleep 5", 200).unwrap_err().contains("did not answer"));
        // More output than a pipe holds must not hang.
        assert_eq!(sh("head -c 300000 /dev/zero | tr '\\0' x", 5_000).unwrap().1.len(), 300_000);
        assert!(run_claude_agents(Path::new("/nope/claude"), &Programs::default(), Path::new("/"), &crate::testkit::usual(crate::tools::CLAUDE)).unwrap_err().contains("could not start"));
    }

    #[cfg(unix)]
    #[test]
    fn the_shells_path_does_not_wait_for_what_start_up_files_leave_running() {
        let mut shell = Command::new("/bin/sh");
        shell.args(["-c", "echo welcome; sleep 5 & printf '\\n@PATH@/a:/b c\\n'"]);
        let started = Instant::now();
        assert_eq!(path_from(shell, Duration::from_secs(4)).as_deref(), Some("/a:/b c"));
        assert!(started.elapsed() < Duration::from_secs(2));
    }
}
