//! A real terminal for one agent. The maker's own program runs in it unchanged and cannot tell
//! it from any other terminal; this app only carries keys in and the picture out.

use crate::procs::Started;
use crate::tools::Programs;
use std::io::{self, Write};
use std::path::Path;
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex};

pub struct Start<'a> {
    pub program: &'a Path,
    /// It is the user's own shell, for a plain terminal. It is started as it is, as it makes the PATH and
    /// everything else by itself, and it needs neither `files` nor `variable` nor `without`.
    pub shell: bool,
    /// Files that the tool should read, each after the tool's word for it.
    pub files: &'a [(&'static str, &'a Path)],
    /// Only the tool's own words for "go on with this session", such as `--resume <id>`.
    pub args: &'a [String],
    /// The variable that names the folder of an account; without a folder it is taken away.
    pub variable: Option<(&'static str, Option<&'a Path>)>,
    /// Variables that are taken away: see `Account::without`.
    pub without: &'static [&'static str],
    pub folder: &'a Path,
    pub cols: u16,
    pub rows: u16,
}

/// Gets what the program writes, and with it the way back for what the terminal itself has to answer. The next
/// piece is read only when this returns. Until then the program is held back by its own terminal, as soon as
/// that is full. What is typed still reaches it: that is shown on unix, and not yet on Windows.
pub type OnOutput = Box<dyn FnMut(&[u8], &dyn Fn(Vec<u8>)) + Send>;
type Listen = Box<dyn FnMut(&[u8]) + Send>;
pub type OnEnd = Box<dyn FnOnce() + Send>;

pub struct Pty {
    pub pid: u32,
    keys: Sender<Vec<u8>>,
    system: system::Pty,
    /// What ran under the agent when it was closed. `None` for a plain terminal: what the user has started there is theirs.
    under: Option<Arc<Mutex<Started>>>,
}

/// How long an agent gets to finish by itself after its terminal is closed.
const GRACE: std::time::Duration = std::time::Duration::from_secs(5);

impl Pty {
    /// `on_end` is called once, after the program has ended.
    pub fn open(start: &Start, programs: &Programs, mut on_output: OnOutput, on_end: OnEnd) -> io::Result<Pty> {
        let plain = |a: &String| !a.is_empty() && a.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
        if !start.args.iter().all(plain) {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "not a plain argument"));
        }
        // A program that is busy does not read, and a long paste then has to wait for it. That
        // happens here, in order, and never in the window.
        let (keys, typed) = channel::<Vec<u8>>();
        let back = keys.clone();
        let listen = Box::new(move |bytes: &[u8]| {
            on_output(bytes, &|answer| {
                if !answer.is_empty() {
                    let _ = back.send(answer);
                }
            });
        });
        let under = (!start.shell).then(Arc::<Mutex<Started>>::default);
        let rest = under.clone();
        // Before anybody hears of the end: the app itself may be waiting for that, to end as well.
        let on_end = Box::new(move || {
            if let Some(rest) = rest {
                crate::control::end_rest(std::mem::take(&mut *rest.lock().unwrap_or_else(|e| e.into_inner())));
            }
            on_end();
        });
        let (pid, system, mut input) = system::open(start, programs, listen, on_end)?;
        std::thread::spawn(move || while typed.recv().is_ok_and(|bytes| input.write_all(&bytes).is_ok()) {});
        Ok(Pty { pid, keys, system, under })
    }

    pub fn write(&self, bytes: &[u8]) -> io::Result<()> {
        self.keys.send(bytes.to_vec()).map_err(|_| io::ErrorKind::BrokenPipe.into())
    }

    pub fn resize(&self, cols: u16, rows: u16) {
        self.system.resize(cols.max(2), rows.max(2));
    }

    /// Closes the terminal, as closing its window would, and with an agent all that it still runs. Returns at once.
    pub fn close(&self) {
        // Now, as nobody can tell any more whose they were once the agent is gone. Whoever closes it twice adds nothing.
        if let Some(under) = &self.under {
            under.lock().unwrap_or_else(|e| e.into_inner()).extend(crate::procs::below(self.pid));
        }
        self.system.close(self.pid);
    }
}

#[cfg(unix)]
mod system {
    use super::{Listen, OnEnd, Programs, Start, GRACE};
    use std::fs::File;
    use std::io::{self, Read};
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    use std::os::unix::process::CommandExt;
    use std::path::{Path, PathBuf};
    use std::process::Command;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;

    pub struct Pty {
        master: File,
        ended: Arc<AtomicBool>,
    }

    fn size(cols: u16, rows: u16) -> libc::winsize {
        libc::winsize { ws_row: rows, ws_col: cols, ws_xpixel: 0, ws_ypixel: 0 }
    }

    /// Through the user's own login shell, so the agent gets the same settings as in their
    /// terminal. The shell is replaced by the agent, so its pid is the agent's.
    fn through_shell(start: &Start, programs: &Programs, shell: PathBuf) -> Command {
        const RUN: &str = r#"PATH="$PATH:$0"; export PATH; exec "$@""#;
        let known = shell.file_name().and_then(|n| n.to_str()).is_some_and(|n| ["zsh", "bash"].contains(&n));
        let mut command = Command::new(if known { shell } else { "/bin/sh".into() });
        command.arg(if known { "-ilc" } else { "-c" }).arg(RUN);
        command.arg(start.program.parent().unwrap_or(Path::new("/")));
        if let Some((name, folder)) = start.variable {
            // Last, so that a start-up file of the shell cannot lead to another account.
            command.arg("/usr/bin/env");
            for name in start.without {
                command.arg("-u").arg(name);
            }
            if let Some(folder) = folder {
                let mut set = std::ffi::OsString::from(format!("{name}="));
                set.push(folder);
                command.arg(set);
            } else {
                command.arg("-u").arg(name);
            }
        }
        command.arg(start.program);
        for (word, file) in start.files {
            command.arg(word).arg(file);
        }
        command.env("PATH", programs.path_for(start.program));
        command
    }

    pub fn command(start: &Start, programs: &Programs, shell: PathBuf) -> Command {
        let mut command = if start.shell { Command::new(start.program) } else { through_shell(start, programs, shell) };
        command.args(start.args).current_dir(start.folder);
        command.env("TERM", "xterm-256color").env("COLORTERM", "truecolor");
        // Left over when this app was itself started from another terminal or agent.
        for name in ["TERM_PROGRAM", "TERM_PROGRAM_VERSION", "TERM_SESSION_ID", "CLAUDECODE", "CLAUDE_CODE_ENTRYPOINT", "NO_COLOR"] {
            command.env_remove(name);
        }
        if ["LC_ALL", "LC_CTYPE", "LANG"].iter().all(|name| std::env::var_os(name).is_none()) {
            command.env("LANG", "en_US.UTF-8"); // an app opened from the Dock has none
        }
        command
    }

    pub fn open(start: &Start, programs: &Programs, mut on_output: Listen, on_end: OnEnd) -> io::Result<(u32, Pty, File)> {
        let (mut master, mut slave) = (-1, -1);
        let mut size = size(start.cols, start.rows);
        // SAFETY: plain calls with valid pointers; both descriptors are owned right away.
        let (master, slave) = unsafe {
            if libc::openpty(&mut master, &mut slave, std::ptr::null_mut(), std::ptr::null_mut(), &mut size) != 0 {
                return Err(io::Error::last_os_error());
            }
            libc::fcntl(master, libc::F_SETFD, libc::FD_CLOEXEC);
            libc::fcntl(slave, libc::F_SETFD, libc::FD_CLOEXEC);
            (File::from_raw_fd(master), OwnedFd::from_raw_fd(slave))
        };
        let shell = std::env::var_os("SHELL").map_or_else(|| PathBuf::from("/bin/zsh"), PathBuf::from);
        let mut command = command(start, programs, shell);
        command.stdin(slave.try_clone()?).stdout(slave.try_clone()?).stderr(slave);
        // SAFETY: all of these calls are allowed between fork and exec.
        unsafe {
            command.pre_exec(|| {
                // What this app was told to ignore by whoever started it, a program would ignore too: Ctrl+C, for one.
                for signal in [libc::SIGINT, libc::SIGQUIT, libc::SIGTSTP, libc::SIGHUP] {
                    libc::signal(signal, libc::SIG_DFL);
                }
                if libc::setsid() == -1 || libc::ioctl(0, libc::TIOCSCTTY as _, 0) == -1 {
                    return Err(io::Error::last_os_error());
                }
                Ok(())
            });
        }
        let (mut reader, writer) = (master.try_clone()?, master.try_clone()?);
        let mut child = command.spawn()?;
        drop(command); // It holds our copies of the terminal's other end.
        let pid = child.id();
        std::thread::spawn(move || {
            let mut bytes = [0; 65_536];
            while let Ok(n @ 1..) = reader.read(&mut bytes) {
                on_output(&bytes[..n]);
            }
        });
        let ended = Arc::new(AtomicBool::new(false));
        let flag = ended.clone();
        std::thread::spawn(move || {
            let _ = child.wait();
            flag.store(true, Ordering::SeqCst);
            std::thread::sleep(std::time::Duration::from_millis(100)); // its last words are still on the way
            on_end();
        });
        Ok((pid, Pty { master, ended }, writer))
    }

    impl Pty {
        pub fn resize(&self, cols: u16, rows: u16) {
            // SAFETY: the descriptor is open for as long as `self` is.
            unsafe { libc::ioctl(self.master.as_raw_fd(), libc::TIOCSWINSZ as _, &size(cols, rows)) };
        }

        pub fn close(&self, pid: u32) {
            let ended = self.ended.clone();
            // An agent leads its own group, with everything it started in the foreground. A shell that somebody
            // types in gives each command a group of its own, so these signals reach only the shell. Ordinary
            // programs end with it, as they lose their terminal; one that needs some seconds to save has them,
            // and one that ignores SIGHUP goes on without a terminal, as in other terminal apps.
            let send = move |signal| {
                if !ended.load(Ordering::SeqCst) {
                    // SAFETY: the child has not been waited for yet, so the pid is still its own.
                    unsafe { libc::kill(-(pid as i32), signal) };
                }
            };
            send(libc::SIGHUP);
            send(libc::SIGTERM);
            std::thread::spawn(move || {
                std::thread::sleep(GRACE);
                send(libc::SIGKILL);
            });
        }
    }
}

#[cfg(windows)]
mod system {
    use super::{Listen, OnEnd, Programs, Start, GRACE};
    use std::ffi::{c_void, OsString};
    use std::fs::File;
    use std::io::{self, Read};
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::io::FromRawHandle;
    use std::ptr::{null, null_mut};
    use std::sync::{Arc, Mutex};
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::System::Console::{ClosePseudoConsole, CreatePseudoConsole, ResizePseudoConsole, COORD, HPCON};
    use windows_sys::Win32::System::Pipes::CreatePipe;
    use windows_sys::Win32::System::Threading::{
        CreateProcessW, DeleteProcThreadAttributeList, InitializeProcThreadAttributeList, TerminateProcess, UpdateProcThreadAttribute, WaitForSingleObject,
        CREATE_UNICODE_ENVIRONMENT, EXTENDED_STARTUPINFO_PRESENT, INFINITE, PROCESS_INFORMATION, PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE, STARTF_USESTDHANDLES,
        STARTUPINFOEXW,
    };

    /// Handles as numbers, because a raw pointer may not move between threads.
    struct Shared {
        console: Option<HPCON>,
        process: Option<isize>,
    }

    pub struct Pty {
        shared: Arc<Mutex<Shared>>,
    }

    fn wide(text: impl Into<OsString>) -> Vec<u16> {
        text.into().encode_wide().chain([0]).collect()
    }

    fn is_script(program: &std::path::Path) -> bool {
        program.extension().is_some_and(|e| e.eq_ignore_ascii_case("cmd"))
    }

    fn command_line(start: &Start) -> String {
        let program = start.program.display();
        let files: String = start.files.iter().map(|(word, file)| format!(" {word} \"{}\"", file.display())).collect();
        let args: String = start.args.iter().map(|a| format!(" {a}")).collect();
        let args = files + &args;
        if is_script(start.program) {
            // cmd.exe removes the outer pair of quotes; the inner pair protects the path.
            return format!("cmd.exe /D /S /C \"\"{program}\"{args}\"");
        }
        format!("\"{program}\"{args}")
    }

    fn environment(start: &Start, programs: &Programs) -> Vec<u16> {
        let left = ["CLAUDECODE", "CLAUDE_CODE_ENTRYPOINT", "NO_COLOR"];
        let mut all: Vec<(OsString, OsString)> = std::env::vars_os().filter(|(k, _)| !left.iter().any(|o| k.eq_ignore_ascii_case(o))).collect();
        if !start.shell {
            all.retain(|(k, _)| !k.eq_ignore_ascii_case("PATH"));
            all.push(("PATH".into(), programs.path_for(start.program)));
            // npm's start files call plain `node`: it must not come from the chosen folder.
            all.push(("NoDefaultCurrentDirectoryInExePath".into(), "1".into()));
        }
        all.retain(|(k, _)| !start.without.iter().any(|o| k.eq_ignore_ascii_case(o)));
        if let Some((name, folder)) = start.variable {
            all.retain(|(k, _)| !k.eq_ignore_ascii_case(name));
            all.extend(folder.map(|folder| (name.into(), folder.into())));
        }
        all.sort_by_key(|(k, _)| k.to_ascii_uppercase());
        let mut block: Vec<u16> = vec![];
        for (k, v) in all {
            block.extend(k.encode_wide().chain([b'=' as u16]).chain(v.encode_wide()).chain([0]));
        }
        block.push(0);
        block
    }

    fn pipe() -> io::Result<(HANDLE, HANDLE)> {
        let (mut read, mut write) = (null_mut(), null_mut());
        // SAFETY: valid pointers to two handles.
        if unsafe { CreatePipe(&mut read, &mut write, null(), 0) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok((read, write))
    }

    fn close_console(shared: &Mutex<Shared>) {
        let console = shared.lock().unwrap_or_else(|e| e.into_inner()).console.take();
        if let Some(console) = console {
            // SAFETY: taken out of the shared state, so it is closed only once.
            unsafe { ClosePseudoConsole(console) };
        }
    }

    pub fn open(start: &Start, programs: &Programs, mut on_output: Listen, on_end: OnEnd) -> io::Result<(u32, Pty, File)> {
        if is_script(start.program) && crate::launch::on_network(start.folder) {
            return Err(io::Error::other("network folders are not supported"));
        }
        let (their_input, input) = pipe()?;
        let (output, their_output) = pipe()?;
        // SAFETY: the two ends we keep are owned by files from here on.
        let (input, mut output) = unsafe { (File::from_raw_handle(input as _), File::from_raw_handle(output as _)) };
        let mut console: HPCON = 0;
        // SAFETY: valid handles; the console keeps its own copies.
        let made = unsafe {
            let size = COORD { X: start.cols as i16, Y: start.rows as i16 };
            let made = CreatePseudoConsole(size, their_input, their_output, 0, &mut console);
            CloseHandle(their_input);
            CloseHandle(their_output);
            made
        };
        if made < 0 {
            return Err(io::Error::from_raw_os_error(made));
        }
        let shared = Arc::new(Mutex::new(Shared { console: Some(console), process: None }));
        let process = match spawn(start, programs, console) {
            Ok(process) => process,
            Err(error) => {
                std::thread::spawn(move || while matches!(output.read(&mut [0; 4096]), Ok(1..)) {});
                close_console(&shared);
                return Err(error);
            }
        };
        std::thread::spawn(move || {
            let mut bytes = [0; 65_536];
            while let Ok(n @ 1..) = output.read(&mut bytes) {
                on_output(&bytes[..n]);
            }
        });
        let handle = process.hProcess as isize;
        shared.lock().unwrap_or_else(|e| e.into_inner()).process = Some(handle);
        let state = shared.clone();
        std::thread::spawn(move || {
            // SAFETY: the handle is closed only here, after it was taken out of the shared state.
            unsafe { WaitForSingleObject(handle as HANDLE, INFINITE) };
            close_console(&state); // Sends the last of the output first.
            state.lock().unwrap_or_else(|e| e.into_inner()).process = None;
            unsafe { CloseHandle(handle as HANDLE) };
            on_end();
        });
        Ok((process.dwProcessId, Pty { shared }, input))
    }

    fn spawn(start: &Start, programs: &Programs, console: HPCON) -> io::Result<PROCESS_INFORMATION> {
        let mut line = wide(command_line(start));
        let folder = wide(start.folder);
        let environment = environment(start, programs);
        // SAFETY: every pointer is to a value that lives until the end of this function.
        unsafe {
            let mut bytes = 0;
            InitializeProcThreadAttributeList(null_mut(), 1, 0, &mut bytes);
            let mut list = vec![0usize; bytes.div_ceil(size_of::<usize>())];
            let list = list.as_mut_ptr() as *mut c_void;
            if InitializeProcThreadAttributeList(list, 1, 0, &mut bytes) == 0 {
                return Err(io::Error::last_os_error());
            }
            let kind = PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE as usize;
            let mut info: STARTUPINFOEXW = std::mem::zeroed();
            info.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
            // Without this the program would write to this app's own output when it has one.
            info.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
            info.lpAttributeList = list;
            let mut process: PROCESS_INFORMATION = std::mem::zeroed();
            let ok = UpdateProcThreadAttribute(list, 0, kind, console as *const c_void, size_of::<HPCON>(), null_mut(), null()) != 0
                && CreateProcessW(
                    null(),
                    line.as_mut_ptr(),
                    null(),
                    null(),
                    0,
                    EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT,
                    environment.as_ptr() as *const c_void,
                    folder.as_ptr(),
                    &info.StartupInfo,
                    &mut process,
                ) != 0;
            let error = io::Error::last_os_error();
            DeleteProcThreadAttributeList(list);
            if !ok {
                return Err(error);
            }
            CloseHandle(process.hThread);
            Ok(process)
        }
    }

    impl Pty {
        pub fn resize(&self, cols: u16, rows: u16) {
            if let Some(console) = self.shared.lock().unwrap_or_else(|e| e.into_inner()).console {
                // SAFETY: the console is open while it is in the shared state.
                unsafe { ResizePseudoConsole(console, COORD { X: cols as i16, Y: rows as i16 }) };
            }
        }

        pub fn close(&self, _pid: u32) {
            let shared = self.shared.clone();
            std::thread::spawn(move || {
                // Every program in the terminal is told that its window was closed.
                close_console(&shared);
                std::thread::sleep(GRACE);
                if let Some(process) = shared.lock().unwrap_or_else(|e| e.into_inner()).process {
                    // SAFETY: the handle is open while it is in the shared state.
                    unsafe { TerminateProcess(process as HANDLE, 1) };
                }
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::sync::mpsc::{channel, Receiver};
    use std::time::{Duration, Instant};

    struct Seen(Receiver<Option<Vec<u8>>>, String);
    impl Seen {
        /// Waits until the terminal has shown this, or has ended.
        fn until(&mut self, text: &str) -> bool {
            let deadline = Instant::now() + Duration::from_secs(20);
            while !self.1.contains(text) {
                match self.0.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
                    Ok(Some(bytes)) => self.1 += &String::from_utf8_lossy(&bytes),
                    _ => return false,
                }
            }
            true
        }
        fn ended(&mut self) -> bool {
            let deadline = Instant::now() + Duration::from_secs(20);
            while let Ok(message) = self.0.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
                if message.is_none() {
                    return true;
                }
            }
            false
        }
    }

    /// A small program that answers what it is told, in a folder with an awkward name.
    fn open(dir: &Path, args: &[String]) -> io::Result<(Pty, Seen, PathBuf)> {
        let (bin, folder) = (dir.join("my tools"), dir.join("my shop & 項目"));
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::create_dir_all(&folder).unwrap();
        let program = bin.join(if cfg!(windows) { "my-agent.cmd" } else { "my-agent" });
        let script = if cfg!(windows) {
            "@echo off\r\necho made>here.txt\r\necho args [%*]\r\necho account [%BELLBOARD_TEST%]\r\necho left [%OS%]\r\necho ready\r\nset /p word=\r\necho got-%word%\r\nset /p word=\r\n"
        } else {
            "#!/bin/sh\necho made > here.txt\necho \"args [$*]\"\necho \"account [$BELLBOARD_TEST]\"\necho \"left [$COLORTERM]\"\nstty size\necho ready\nread word\necho \"got-$word\"\nread word\n"
        };
        std::fs::write(&program, script).unwrap();
        #[cfg(unix)]
        std::process::Command::new("chmod").arg("+x").arg(&program).status().unwrap();
        let (send, receive) = channel();
        let last = send.clone();
        let mut listener = crate::signals::Listener::default();
        let file = dir.join("my & file.json");
        let start = Start { program: &program, shell: false, files: &[("--settings", &file)], args, variable: Some(("BELLBOARD_TEST", Some(dir))), without: if cfg!(windows) { &["OS"] } else { &["COLORTERM"] }, folder: &folder, cols: 90, rows: 25 };
        let pty = Pty::open(&start, &Programs::from_dirs(vec![bin]), Box::new(move |b, answer| {
            drop(send.send(Some(b.to_vec())));
            answer(listener.hear(b, 1));
        }), Box::new(move || drop(last.send(None))))?;
        Ok((pty, Seen(receive, String::new()), folder))
    }

    #[test]
    fn runs_a_program_that_can_be_seen_typed_to_and_closed() {
        #[cfg(unix)]
        let _home = crate::testkit::empty_home();
        let dir = tempfile::tempdir().unwrap();
        let (pty, mut seen, folder) = open(dir.path(), &["--resume".into(), "a-1".into()]).unwrap();
        assert!(seen.until("ready"), "{}", seen.1);
        let whole = seen.1.replace(['\r', '\n', '"'], "");
        assert!(whole.contains(&format!("args [--settings {} --resume a-1]", dir.path().join("my & file.json").display())), "{}", seen.1);
        assert!(whole.contains(&format!("account [{}]", dir.path().display())), "{}", seen.1);
        assert!(whole.contains("left []"), "what would sign in to another account is taken away: {}", seen.1);
        assert!(cfg!(windows) || seen.1.contains("25 90"), "{}", seen.1);
        assert!(folder.join("here.txt").exists(), "it runs in the chosen folder");
        assert!(crate::procs::running(&[pty.pid]).contains_key(&pty.pid));
        pty.resize(120, 40);
        pty.write(b"hello\r").unwrap();
        assert!(seen.until("got-hello"), "{}", seen.1);
        pty.close();
        assert!(seen.ended(), "closing the terminal ends the program");
        assert!(!crate::procs::running(&[pty.pid]).contains_key(&pty.pid));
        pty.close(); // again, after the end: nothing happens
    }

    /// This also shows that the terminal of Windows lets such a report through.
    #[test]
    fn a_program_can_report_its_state() {
        #[cfg(unix)]
        let _home = crate::testkit::empty_home();
        let dir = tempfile::tempdir().unwrap();
        let program = dir.path().join(if cfg!(windows) { "reports.cmd" } else { "reports" });
        let script = if cfg!(windows) {
            "@echo off\r\n%SystemRoot%\\System32\\WindowsPowerShell\\v1.0\\powershell.exe -NoProfile -Command \"[Console]::Write([char]27+']7501;state=blocked:app=x:kind=permission'+[char]27+'\\'); Start-Sleep 60\"\r\n"
        } else {
            "#!/bin/sh\nprintf '\\033]7501;state=blocked:app=x:kind=permission\\033\\\\'\nsleep 60\n"
        };
        std::fs::write(&program, script).unwrap();
        #[cfg(unix)]
        std::process::Command::new("chmod").arg("+x").arg(&program).status().unwrap();
        let (send, said) = channel();
        let mut listener = crate::signals::Listener::default();
        let on_output = Box::new(move |b: &[u8], answer: &dyn Fn(Vec<u8>)| {
            answer(listener.hear(b, 1));
            if let Some(says) = listener.says() {
                let _ = send.send(says);
            }
        });
        let start = Start { program: &program, shell: false, files: &[], args: &[], variable: Some(("BELLBOARD_TEST", None)), without: &[], folder: dir.path(), cols: 90, rows: 25 };
        let pty = Pty::open(&start, &Programs::from_dirs(vec![]), on_output, Box::new(|| {})).unwrap();
        let says = said.recv_timeout(Duration::from_secs(30)).expect("the report arrives");
        pty.close();
        assert_eq!((says.state, says.need), (crate::status::State::Blocked, Some(crate::status::Need::Permission)));
    }

    /// A program with a command that runs on by itself: on unix in a group of its own, and on Windows in a window of its
    /// own. That is how an agent runs the commands that it does not wait for. The numbers of what runs under it.
    fn with_a_command(dir: &Path, shell: bool) -> (Pty, Seen, Vec<u32>) {
        let program = dir.join(if cfg!(windows) { "runs.cmd" } else { "runs" });
        let script = if cfg!(windows) {
            "@echo off\r\nstart \"\" /min ping -n 60 127.0.0.1\r\necho ready\r\nset /p word=\r\n"
        } else {
            "#!/bin/sh\nset -m\nsleep 60 &\necho ready\nread word\n"
        };
        std::fs::write(&program, script).unwrap();
        #[cfg(unix)]
        std::process::Command::new("chmod").arg("+x").arg(&program).status().unwrap();
        let (send, receive) = channel();
        let last = send.clone();
        let start = Start { program: &program, shell, files: &[], args: &[], variable: None, without: &[], folder: dir, cols: 90, rows: 25 };
        let on_output = Box::new(move |b: &[u8], _: &dyn Fn(Vec<u8>)| drop(send.send(Some(b.to_vec()))));
        let pty = Pty::open(&start, &Programs::from_dirs(vec![]), on_output, Box::new(move || drop(last.send(None)))).unwrap();
        let mut seen = Seen(receive, String::new());
        assert!(seen.until("ready"), "{}", seen.1);
        let under: Vec<u32> = crate::procs::below(pty.pid).iter().map(|(pid, _)| *pid).collect();
        assert!(!under.is_empty(), "the command runs");
        (pty, seen, under)
    }

    /// Whoever closes an agent wants its memory and its ports back. Nobody else would ever end such a command.
    #[test]
    fn what_an_agent_still_runs_ends_with_it() {
        #[cfg(unix)]
        let _home = crate::testkit::empty_home();
        let dir = tempfile::tempdir().unwrap();
        let (pty, mut seen, under) = with_a_command(dir.path(), false);
        pty.close();
        assert!(seen.ended());
        let deadline = Instant::now() + Duration::from_secs(10);
        while !crate::procs::running(&under).is_empty() {
            assert!(Instant::now() < deadline, "{under:?} are still there");
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// There the user has started it, and a terminal leaves what does not end with it.
    #[cfg(unix)]
    #[test]
    fn what_the_user_left_running_in_a_plain_terminal_goes_on() {
        let dir = tempfile::tempdir().unwrap();
        let (pty, mut seen, under) = with_a_command(dir.path(), true);
        pty.close();
        assert!(seen.ended());
        std::thread::sleep(Duration::from_millis(500));
        assert_eq!(crate::procs::running(&under).len(), under.len());
        for pid in under {
            // SAFETY: a plain call. It runs, as was just seen, and it is the test's own.
            unsafe { libc::kill(pid as i32, libc::SIGKILL) };
        }
    }

    /// Its start-up files make the PATH, and they run only once.
    #[cfg(unix)]
    #[test]
    fn a_shell_is_started_as_it_is() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().canonicalize().unwrap();
        let program = folder.join("my-shell");
        std::fs::write(&program, "#!/bin/sh\nprintf '%s|%s|%s' \"$*\" \"$PWD\" \"$PATH\" > here.txt\necho ready\nread word\n").unwrap();
        std::process::Command::new("chmod").arg("+x").arg(&program).status().unwrap();
        let (send, receive) = channel();
        let last = send.clone();
        let start = Start { program: &program, shell: true, files: &[], args: &["-il".into()], variable: None, without: &[], folder: &folder, cols: 90, rows: 25 };
        let on_output = Box::new(move |b: &[u8], _: &dyn Fn(Vec<u8>)| drop(send.send(Some(b.to_vec()))));
        let pty = Pty::open(&start, &Programs::from_dirs(vec!["/nowhere".into()]), on_output, Box::new(move || drop(last.send(None)))).unwrap();
        let mut seen = Seen(receive, String::new());
        assert!(seen.until("ready"), "{}", seen.1);
        let path = std::env::var("PATH").unwrap();
        assert_eq!(std::fs::read_to_string(folder.join("here.txt")).unwrap(), format!("-il|{}|{path}", folder.display()));
        pty.close();
        assert!(seen.ended());
    }

    /// Only its output is held back: the answer to a piece, and a key such as Ctrl+C, reach the program.
    #[cfg(unix)]
    #[test]
    fn a_program_writes_no_faster_than_its_output_is_taken() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().canonicalize().unwrap();
        let program = folder.join("floods");
        let script = "#!/bin/sh\nstty -icanon -echo\ntrap 'echo yes > stopped' INT\nprintf ask\ndd bs=1 count=2 of=answer 2>/dev/null\nyes | head -c 300000\necho yes > written\nprintf 'the end'\nread word\n";
        std::fs::write(&program, script).unwrap();
        std::process::Command::new("chmod").arg("+x").arg(&program).status().unwrap();
        let start = Start { program: &program, shell: true, files: &[], args: &[], variable: None, without: &[], folder: &folder, cols: 90, rows: 25 };
        let (send, receive) = channel();
        let last = send.clone();
        let (go, held) = channel::<()>();
        let on_output = Box::new(move |b: &[u8], answer: &dyn Fn(Vec<u8>)| {
            drop(send.send(Some(b.to_vec())));
            answer(b"42".to_vec());
            let _ = held.recv(); // comes back at once when `go` is gone
        });
        let pty = Pty::open(&start, &Programs::from_dirs(vec![]), on_output, Box::new(move || drop(last.send(None)))).unwrap();
        let mut seen = Seen(receive, String::new());
        let has = |name: &str, text: &str| {
            let deadline = Instant::now() + Duration::from_secs(20);
            while std::fs::read_to_string(folder.join(name)).unwrap_or_default() != text {
                assert!(Instant::now() < deadline, "{name}");
                std::thread::sleep(Duration::from_millis(20));
            }
        };
        assert!(seen.until("ask"), "{}", seen.1);
        has("answer", "42");
        std::thread::sleep(Duration::from_millis(300));
        assert!(!folder.join("written").exists(), "nobody has taken more than the first piece");
        pty.write(b"\x03").unwrap();
        has("stopped", "yes\n");
        assert!(seen.0.try_recv().is_err(), "still only the first piece");
        drop(go);
        assert!(seen.until("the end"), "it goes on where it was");
        pty.close();
        assert!(seen.ended());
    }

    /// Whoever has started this app can have let it ignore signals, and a program would go on ignoring them. In a program of
    /// its own, as the signals are the whole program's.
    #[cfg(unix)]
    #[test]
    fn a_program_can_be_stopped_also_when_this_app_ignores_the_signal() {
        const HERE: &str = "BELLBOARD_TEST_IGNORES";
        if std::env::var_os(HERE).is_none() {
            let itself = std::env::current_exe().unwrap();
            let run = std::process::Command::new(itself).args(["--exact", "pty::tests::a_program_can_be_stopped_also_when_this_app_ignores_the_signal"]).env(HERE, "1").output().unwrap();
            assert!(run.status.success(), "{}", String::from_utf8_lossy(&run.stdout));
            return;
        }
        for signal in [libc::SIGINT, libc::SIGQUIT, libc::SIGTSTP, libc::SIGHUP] {
            // SAFETY: a plain call, and nothing in this program waits for one of them.
            unsafe { libc::signal(signal, libc::SIG_IGN) };
        }
        let start = Start { program: Path::new("/bin/sleep"), shell: true, files: &[], args: &["60".into()], variable: None, without: &[], folder: Path::new("/"), cols: 90, rows: 25 };
        type Way = (&'static str, fn(&Pty));
        // Ctrl+C in the terminal, and the word that it is closed.
        let ways: [Way; 2] = [
            ("Ctrl+C", |pty| pty.write(b"\x03").unwrap()),
            // SAFETY: a plain call. The program has not ended, so the pid is still its own.
            ("closed", |pty| assert_eq!(unsafe { libc::kill(pty.pid as i32, libc::SIGHUP) }, 0)),
        ];
        for (way, stop) in ways {
            let (send, ended) = channel();
            let on_end = move || {
                let _ = send.send(());
            };
            let pty = Pty::open(&start, &Programs::from_dirs(vec![]), Box::new(|_, _| {}), Box::new(on_end)).unwrap();
            stop(&pty);
            assert_eq!(ended.recv_timeout(Duration::from_secs(20)), Ok(()), "{way}");
        }
    }

    /// This app can itself have been started from another terminal or by an agent, and a tool that is started in
    /// the shell would take itself for a part of that one.
    #[cfg(unix)]
    #[test]
    fn a_shell_gets_the_environment_of_a_new_terminal() {
        let start = Start { program: Path::new("/bin/zsh"), shell: true, files: &[], args: &["-il".into()], variable: None, without: &[], folder: Path::new("/"), cols: 90, rows: 25 };
        let command = system::command(&start, &Programs::from_dirs(vec!["/nowhere".into()]), "/bin/zsh".into());
        let changes = |name: &str| command.get_envs().find(|(changed, _)| *changed == name).map(|(_, value)| value.and_then(|value| value.to_str()));
        assert_eq!((changes("TERM"), changes("COLORTERM")), (Some(Some("xterm-256color")), Some(Some("truecolor"))));
        for name in ["CLAUDECODE", "CLAUDE_CODE_ENTRYPOINT", "TERM_PROGRAM", "TERM_PROGRAM_VERSION", "TERM_SESSION_ID", "NO_COLOR"] {
            assert_eq!(changes(name), Some(None), "{name} is taken away");
        }
        assert_eq!((changes("PATH"), changes("CLAUDE_CONFIG_DIR"), changes("CODEX_HOME")), (None, None, None), "the user's own");
    }

    #[test]
    fn an_argument_can_never_be_more_than_a_word() {
        let dir = tempfile::tempdir().unwrap();
        for bad in ["", "a b", "\"", "$(x)", "&calc", "../x"] {
            assert!(open(dir.path(), &[bad.to_string()]).is_err(), "{bad}");
        }
    }
}
