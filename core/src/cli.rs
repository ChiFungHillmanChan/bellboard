//! `claude agents --json`: the supported source. It is slower than the status files, but it
//! also knows background sessions and still works if the file format changes.

#[cfg(unix)]
use crate::accounts::variables;
use crate::accounts::Account;
use crate::sessions::session_from;
use crate::tools::Programs;
use crate::types::{Session, Source};
use serde_json::Value;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const TIMEOUT: Duration = Duration::from_secs(10);
/// So many refreshes in a row without an answer, and the last one is too old to show. So is one from so long ago, however
/// that came: while the window is closed nobody asks for two minutes.
const MISSES: u32 = 3;
const TRUST: Duration = Duration::from_secs(6 * 60);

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
    account.tell(&mut command);
    behind(&mut command);
    match answer_within(command, TIMEOUT)? {
        (true, text) => Ok(text),
        (false, _) => Err("`claude agents --json` failed".into()),
    }
}

/// What the user has in a terminal, and an app does not.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shell {
    /// macOS gives apps a much shorter one.
    pub path: String,
    /// The folders that their start-up files name, each with its tool: see `accounts::variables`.
    pub folders: Vec<(&'static str, PathBuf)>,
}

#[cfg(unix)]
pub fn login_shell() -> Option<Shell> {
    // Nothing else of their environment comes in here: there can be passwords in it.
    let names = variables().map(|(_, name)| name).collect::<Vec<_>>().join("|");
    let ask = format!(r#"printf '\n@PATH@%s\n' "$PATH"; /usr/bin/env | /usr/bin/grep -E '^({names})='; printf '@END@\n'"#);
    let shell = std::env::var_os("SHELL").unwrap_or_else(|| "/bin/zsh".into());
    let mut command = Command::new(shell);
    command.args(["-ilc", &ask]);
    shell_from(command, TIMEOUT)
}

/// Start-up files may print things of their own, and may leave a program running that keeps
/// the output open: the answer is complete with its last line.
#[cfg(unix)]
fn shell_from(mut command: Command, timeout: Duration) -> Option<Shell> {
    use std::io::{BufRead, BufReader};
    let mut child = command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
    let lines = BufReader::new(child.stdout.take()?).lines();
    let (send, receive) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut shell: Option<Shell> = None;
        for line in lines.map_while(Result::ok) {
            if let Some(path) = line.strip_prefix("@PATH@") {
                shell = Some(Shell { path: path.into(), ..Shell::default() });
            }
            let Some(shell) = &mut shell else { continue };
            let named = line.split_once('=').filter(|(_, folder)| !folder.is_empty());
            if let Some((tool, folder)) = named.and_then(|(name, folder)| Some((variables().find(|(_, variable)| *variable == name)?.0, folder))) {
                if !shell.folders.iter().any(|(one, _)| *one == tool) {
                    shell.folders.push((tool, folder.into()));
                }
            }
            if line == "@END@" {
                break;
            }
        }
        let _ = send.send(shell);
    });
    let shell = receive.recv_timeout(timeout).ok().flatten();
    stop(&mut child);
    shell
}
#[cfg(not(unix))]
pub fn login_shell() -> Option<Shell> {
    None
}

/// For a tool that is only asked something. Without this a black console window would flash up on
/// Windows every 30 seconds. Elsewhere it gets a group of its own, for `stop_all`.
#[cfg(windows)]
pub(crate) fn behind(command: &mut Command) {
    use std::os::windows::process::CommandExt;
    command.creation_flags(CREATE_NO_WINDOW);
}
#[cfg(windows)]
pub(crate) const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// The same, for what nobody waits for: when the processor has much to do, the agents of the user come first.
#[cfg(windows)]
pub(crate) fn behind_all_else(command: &mut Command) {
    use std::os::windows::process::CommandExt;
    const BELOW_NORMAL_PRIORITY_CLASS: u32 = 0x0000_4000;
    command.creation_flags(CREATE_NO_WINDOW | BELOW_NORMAL_PRIORITY_CLASS);
}
#[cfg(not(windows))]
pub(crate) fn behind_all_else(command: &mut Command) {
    use std::os::unix::process::CommandExt;
    behind(command);
    // SAFETY: allowed between fork and exec.
    unsafe {
        command.pre_exec(|| {
            libc::setpriority(libc::PRIO_PROCESS, 0, 10);
            Ok(())
        });
    }
}
#[cfg(not(windows))]
pub(crate) fn behind(command: &mut Command) {
    use std::os::unix::process::CommandExt;
    // SAFETY: allowed between fork and exec.
    unsafe {
        command.pre_exec(|| {
            libc::setsid();
            Ok(())
        });
    }
}

/// Ends a tool that was started `behind`, and what it has started itself: an npm install is node
/// running the real program.
pub(crate) fn stop_all(child: &mut Child) {
    // SAFETY: nobody has waited for the child yet, so the number is still its own.
    #[cfg(unix)]
    unsafe {
        libc::kill(-(child.id() as i32), libc::SIGKILL);
    }
    stop(child);
}

fn stop(child: &mut Child) {
    // An npm install on Windows is cmd.exe running node: end both, not only cmd.exe.
    #[cfg(windows)]
    {
        let mut kill = Command::new("taskkill");
        kill.args(["/T", "/F", "/PID", &child.id().to_string()]);
        kill.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        behind(&mut kill);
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
                stop_all(&mut child);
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
    open: Mutex<HashMap<String, (Account, Arc<CliSource>)>>,
}

impl Clis {
    pub fn new(make: impl Fn(&Account) -> RunCli + Send + Sync + 'static) -> Self {
        Clis { make: Box::new(make), open: Mutex::default() }
    }

    pub fn of(&self, account: &Account) -> Arc<CliSource> {
        let mut open = self.open.lock().unwrap_or_else(|e| e.into_inner());
        // Its folder can turn out to be another one.
        open.retain(|_, (of, _)| of.id() != account.id() || of == account);
        let (_, source) = open.entry(account.id()).or_insert_with(|| (account.clone(), Arc::new(CliSource::new((self.make)(account)))));
        source.clone()
    }
}

/// Keeps the last good answer for a while. `refresh` can take a second, so it runs on its own thread.
pub struct CliSource {
    run: RunCli,
    /// With when it has last answered, and how often it has not since.
    state: Mutex<(CliState, Option<Instant>, u32)>,
}

impl CliSource {
    pub fn new(run: RunCli) -> Self {
        CliSource { run, state: Mutex::default() }
    }

    pub fn refresh(&self) {
        let answer = (self.run)().and_then(|text| parse_agents_json(&text));
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        match answer {
            Ok(list) => *state = (CliState { list, worked: true, last_error: None }, Some(Instant::now()), 0),
            Err(reason) => (state.0.last_error, state.2) = (Some(reason), state.2.saturating_add(1)),
        }
    }

    pub fn state(&self) -> CliState {
        self.state_at(Instant::now())
    }

    pub fn state_at(&self, now: Instant) -> CliState {
        let (state, answered, misses) = &*self.state.lock().unwrap_or_else(|e| e.into_inner());
        if *misses < MISSES && answered.is_some_and(|at| now.saturating_duration_since(at) <= TRUST) {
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
        let _home = crate::testkit::empty_home();
        let sh = |script: &str, ms: u64| {
            let mut c = Command::new("/bin/sh");
            c.args(["-c", script]).stdout(Stdio::piped());
            answer_within(c, Duration::from_millis(ms))
        };
        assert_eq!(sh("printf '[]'", 5_000), Ok((true, "[]".into())));
        assert!(login_shell().is_some_and(|shell| shell.path.contains("/usr/bin")));
        assert_eq!(sh("printf no; exit 3", 5_000), Ok((false, "no".into())));
        assert!(sh("exec sleep 5", 200).unwrap_err().contains("did not answer"));
        // One that hangs ends with everything it has started.
        let dir = tempfile::tempdir().unwrap();
        let note = dir.path().join("pid");
        let mut npm = Command::new("/bin/sh");
        npm.arg("-c").arg(format!("sleep 30 & echo $! > '{}'; wait", note.display())).stdout(Stdio::piped());
        behind(&mut npm);
        assert!(answer_within(npm, Duration::from_millis(400)).is_err());
        let below: u32 = std::fs::read_to_string(note).unwrap().trim().parse().unwrap();
        std::thread::sleep(Duration::from_millis(100));
        assert!(!crate::procs::running(&[below]).contains_key(&below), "{below} is still there");
        // More output than a pipe holds must not hang.
        assert_eq!(sh("head -c 300000 /dev/zero | tr '\\0' x", 5_000).unwrap().1.len(), 300_000);
        assert!(run_claude_agents(Path::new("/nope/claude"), &Programs::default(), Path::new("/"), &crate::testkit::usual(crate::tools::CLAUDE)).unwrap_err().contains("could not start"));
    }

    #[cfg(unix)]
    #[test]
    fn the_shells_path_does_not_wait_for_what_start_up_files_leave_running() {
        let mut shell = Command::new("/bin/sh");
        shell.args(["-c", "echo CODEX_HOME=/no; sleep 5 & printf '\\n@PATH@/a:/b c\\nCLAUDE_CONFIG_DIR=/x y\\nCODEX_HOME=\\nGROK_HOME=/g\\nOTHER=/o\\nGROK_HOME=/h\\n@END@\\n'"]);
        let started = Instant::now();
        assert_eq!(shell_from(shell, Duration::from_secs(4)), Some(Shell { path: "/a:/b c".into(), folders: vec![("claude", "/x y".into()), ("grok", "/g".into())] }));
        assert!(started.elapsed() < Duration::from_secs(2));
    }
}
