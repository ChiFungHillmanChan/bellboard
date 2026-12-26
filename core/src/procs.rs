//! Which processes are alive, which of them are agents, and what this app itself costs.

use crate::tools::{by_program, is_runtime, which_tool, Tool, CLAUDE};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use sysinfo::{CpuRefreshKind, Pid, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

/// Looking at every process on the computer is the most expensive thing this app does.
const SCAN_EVERY: Duration = Duration::from_secs(3);
/// So after this many scans in a row that found the same, only every third one is made.
const SAME_SCANS: u32 = 3;

/// Start time (ms since 1970) of each of these pids that is alive.
pub fn running(pids: &[u32]) -> HashMap<u32, i64> {
    let wanted: Vec<Pid> = pids.iter().map(|p| Pid::from_u32(*p)).collect();
    // A new table each time: a kept one would hold on to every process that ever ended.
    let mut system = System::new();
    system.refresh_processes_specifics(ProcessesToUpdate::Some(&wanted), true, ProcessRefreshKind::nothing());
    let start = |pid: &Pid| Some((pid.as_u32(), system.process(*pid)?.start_time() as i64 * 1000));
    wanted.iter().filter_map(start).collect()
}

#[derive(Clone, Debug, PartialEq)]
pub struct AgentProcess {
    pub tool: &'static Tool,
    pub pid: u32,
    pub cwd: String,
    pub started_at: i64,
    /// This process, and those of the same tool below it: an npm install is node running the
    /// real program, and that is one agent, not two.
    pub pids: Vec<u32>,
    /// It was asked to go on with an earlier session.
    pub resumed: bool,
}

const RESUME: &[&str] = &["resume", "--resume", "-r", "--continue", "-c", "--conversation"];

/// Windows gives a folder as `C:\shop\`, and everything else calls it `C:\shop`.
fn tidy(folder: &str) -> String {
    let short = folder.trim_end_matches(['/', '\\']);
    if short.is_empty() || short.ends_with(':') { folder.to_string() } else { short.to_string() }
}

/// This folder as a program that is started in it reports it, so that both are in one project: without `..`,
/// without a slash at the end and, except on Windows, without links.
pub fn as_reported(folder: &Path) -> PathBuf {
    // `canonicalize` gives a form on Windows that many programs do not take.
    let found = if cfg!(windows) { std::path::absolute(folder) } else { folder.canonicalize() };
    found.map_or_else(|_| folder.into(), |found| tidy(&found.to_string_lossy()).into())
}

/// Finds the agents of every tool except Claude Code, which reports its own sessions.
#[derive(Default)]
pub struct AgentScanner {
    last: Option<(Instant, Vec<AgentProcess>)>,
    /// How many scans in a row have found the same.
    same: u32,
}

impl AgentScanner {
    /// The agents that are open now. A new one can take `SCAN_EVERY` to appear, and three times
    /// that while nothing happens; one that has ended is gone at once. `stirred`: something has
    /// happened since the last call, so a new one may be on its way.
    pub fn scan(&mut self, stirred: bool) -> Vec<AgentProcess> {
        self.scan_at(Instant::now(), stirred, Self::look)
    }

    fn scan_at(&mut self, now: Instant, stirred: bool, look: impl FnOnce() -> Vec<AgentProcess>) -> Vec<AgentProcess> {
        if stirred {
            self.same = 0;
        }
        let every = if self.same < SAME_SCANS { SCAN_EVERY } else { SCAN_EVERY * 3 };
        if let Some((_, found)) = self.last.as_mut().filter(|(at, _)| now.duration_since(*at) < every) {
            let alive = running(&found.iter().map(|p| p.pid).collect::<Vec<_>>());
            found.retain(|p| alive.contains_key(&p.pid));
            return found.clone();
        }
        let found = look();
        self.same = if self.last.as_ref().is_some_and(|(_, before)| *before == found) { self.same + 1 } else { 1 };
        self.last = Some((now, found.clone()));
        found
    }

    fn look() -> Vec<AgentProcess> {
        // Names of everything first, then the details of the few that could be an agent.
        // A new table each time: a kept one never notices that a shell has become an agent.
        let mut system = System::new();
        system.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::nothing());
        let name = |p: &sysinfo::Process| p.name().to_string_lossy().into_owned();
        let maybe: Vec<Pid> = system
            .processes()
            .iter()
            .filter(|(_, p)| by_program(&name(p)).is_some() || is_runtime(&name(p)))
            .map(|(pid, _)| *pid)
            .collect();
        let once = UpdateKind::OnlyIfNotSet;
        let details = ProcessRefreshKind::nothing().with_cmd(once).with_cwd(once).with_exe(once);
        system.refresh_processes_specifics(ProcessesToUpdate::Some(&maybe), false, details);

        let args_of = |p: &sysinfo::Process| -> Vec<String> { p.cmd().iter().map(|a| a.to_string_lossy().into_owned()).collect() };
        let tool_of = |pid: Pid| {
            let p = system.process(pid)?;
            // Python itself is inside an app folder on macOS.
            let desktop_app = |exe: &str| exe.contains(".app/Contents/") && !exe.contains("/Python.app/");
            let desktop_app = p.exe().is_some_and(|exe| desktop_app(&exe.to_string_lossy()));
            which_tool(&name(p), &args_of(p)).filter(|t| t.id != CLAUDE && !desktop_app)
        };
        let tools: HashMap<Pid, &'static Tool> = maybe.iter().filter_map(|pid| Some((*pid, tool_of(*pid)?))).collect();
        let mut found: Vec<AgentProcess> = vec![];
        let mut below: Vec<(u32, u32)> = vec![];
        for (pid, tool) in &tools {
            let parents = std::iter::successors(Some(*pid), |p| system.process(*p)?.parent()).skip(1).take(8);
            if let Some(top) = parents.into_iter().filter(|p| tools.get(p) == Some(tool)).last() {
                below.push((top.as_u32(), pid.as_u32()));
                continue;
            }
            let Some(p) = system.process(*pid) else { continue };
            let cwd = p.cwd().map(|d| tidy(&d.to_string_lossy())).unwrap_or_default();
            let resumed = args_of(p).iter().any(|a| RESUME.contains(&a.as_str()));
            found.push(AgentProcess { tool, pid: pid.as_u32(), cwd, started_at: p.start_time() as i64 * 1000, pids: vec![pid.as_u32()], resumed });
        }
        for (top, pid) in below {
            if let Some(agent) = found.iter_mut().find(|p| p.pid == top) {
                agent.pids.push(pid);
            }
        }
        found.sort_by_key(|p| (p.started_at, p.pid));
        found
    }
}

/// This process and the ones above it, with their programs, nearest first.
pub fn ancestors(pid: u32) -> Vec<(u32, std::path::PathBuf)> {
    let mut system = System::new();
    let mut found = vec![];
    let mut next = Some(Pid::from_u32(pid));
    while let Some(pid) = next.filter(|_| found.len() < 16) {
        let details = ProcessRefreshKind::nothing().with_exe(UpdateKind::Always);
        system.refresh_processes_specifics(ProcessesToUpdate::Some(&[pid]), false, details);
        let Some(p) = system.process(pid) else { break };
        found.push((pid.as_u32(), p.exe().map(|e| e.to_path_buf()).unwrap_or_default()));
        next = p.parent().or_else(|| parent_of(pid.as_u32()).map(Pid::from_u32));
    }
    found
}

/// sysinfo does not say this for a program of another user, and macOS puts `login`, which runs
/// as root, between a terminal app and its shell.
#[cfg(target_os = "macos")]
fn parent_of(pid: u32) -> Option<u32> {
    // `struct proc_bsdshortinfo` in <sys/proc_info.h>: 64 bytes, first the pid and its parent.
    const SHORT_INFO: std::ffi::c_int = 13;
    let mut info = [0u32; 16];
    let size = size_of_val(&info) as std::ffi::c_int;
    // SAFETY: the size is that of the buffer.
    let got = unsafe { libc::proc_pidinfo(pid as _, SHORT_INFO, 0, info.as_mut_ptr().cast(), size) };
    (got == size && info[0] == pid && info[1] > 0).then_some(info[1])
}
#[cfg(not(target_os = "macos"))]
fn parent_of(_: u32) -> Option<u32> {
    None
}

/// Files that these processes have open right now. Empty where the system does not say.
#[cfg(target_os = "macos")]
pub fn open_files(pids: &[u32]) -> Vec<std::path::PathBuf> {
    use std::ffi::{c_int, c_void, CStr, OsStr};
    use std::os::unix::ffi::OsStrExt;
    // From <sys/proc_info.h>.
    const LIST_FDS: c_int = 1;
    const VNODE_PATH: c_int = 2;
    const TYPE_VNODE: u32 = 1;
    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct Fd {
        fd: i32,
        kind: u32,
    }
    /// `struct vnode_fdinfowithpath`: what is before the path is not needed.
    #[repr(C, align(8))]
    struct WithPath {
        before: [u8; 176],
        path: [u8; 1024],
    }
    let mut files = vec![];
    for pid in pids {
        let mut fds = vec![Fd::default(); 1024];
        // SAFETY: the sizes are those of the buffers.
        let bytes = unsafe { libc::proc_pidinfo(*pid as c_int, LIST_FDS, 0, fds.as_mut_ptr() as *mut c_void, size_of_val(&fds[..]) as c_int) };
        for fd in fds.iter().take(bytes.max(0) as usize / size_of::<Fd>()).filter(|fd| fd.kind == TYPE_VNODE) {
            let mut info = WithPath { before: [0; 176], path: [0; 1024] };
            let size = size_of::<WithPath>() as c_int;
            // SAFETY: as above.
            let got = unsafe { libc::proc_pidfdinfo(*pid as c_int, fd.fd, VNODE_PATH, &mut info as *mut _ as *mut c_void, size) };
            if let (true, Ok(path)) = (got == size, CStr::from_bytes_until_nul(&info.path)) {
                files.push(OsStr::from_bytes(path.to_bytes()).into());
            }
        }
    }
    files
}
#[cfg(not(target_os = "macos"))]
pub fn open_files(_: &[u32]) -> Vec<std::path::PathBuf> {
    vec![]
}

pub struct Vitals {
    system: System,
}

impl Default for Vitals {
    fn default() -> Self {
        let mut system = System::new();
        // On Windows the CPU share of a process is worked out from the number of cores.
        system.refresh_cpu_list(CpuRefreshKind::nothing());
        Vitals { system }
    }
}

impl Vitals {
    /// Memory in MB, and CPU as a percentage of one core since the last call.
    pub fn read(&mut self) -> (u64, f32) {
        let Ok(pid) = sysinfo::get_current_pid() else { return (0, 0.0) };
        let what = ProcessRefreshKind::nothing().with_memory().with_cpu();
        self.system.refresh_processes_specifics(ProcessesToUpdate::Some(&[pid]), true, what);
        self.system.process(pid).map_or((0, 0.0), |p| (p.memory() / 1_048_576, p.cpu_usage()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_this_process_and_not_a_dead_one() {
        let me = std::process::id();
        let alive = running(&[me, 99_999_999]);
        assert_eq!(alive.keys().copied().collect::<Vec<_>>(), [me]);
        let now = crate::subagents::to_ms(std::time::SystemTime::now());
        assert!((now - alive[&me]).abs() < 600_000, "start time is wall-clock milliseconds");
        assert!(Vitals::default().read().0 > 0);
    }

    #[test]
    fn looks_less_often_while_nothing_happens() {
        let agent = |pids: &[u32]| AgentProcess { tool: &crate::tools::TOOLS[1], pid: std::process::id(), cwd: "/w".into(), started_at: 1, pids: pids.into(), resumed: false };
        let (mut scanner, start, mut looks) = (AgentScanner::default(), Instant::now(), vec![]);
        for second in 0..70 {
            // One asks for a refresh after 30 seconds, and after 50 something else is found.
            let there = vec![agent(if second < 50 { &[1] } else { &[1, 2] })];
            let found = scanner.scan_at(start + Duration::from_secs(second), second == 30, || {
                looks.push(second);
                there
            });
            assert_eq!(found.len(), 1, "what was found is known in between");
        }
        assert_eq!(looks, [0, 3, 6, 15, 24, 30, 33, 36, 45, 54, 57, 60, 69]);
    }

    #[test]
    fn folders_have_no_slash_at_the_end() {
        assert_eq!([tidy("C:\\shop\\"), tidy("C:\\"), tidy("/"), tidy("/w/shop"), tidy("")], ["C:\\shop", "C:\\", "/", "/w/shop", ""]);
    }

    #[test]
    fn a_folder_has_one_name_however_it_is_typed() {
        let dir = tempfile::tempdir().unwrap();
        let shop = dir.path().join("shop");
        std::fs::create_dir_all(shop.join("src")).unwrap();
        let name = as_reported(&shop);
        assert!(name.is_absolute() && name.ends_with("shop") && !name.to_string_lossy().starts_with(r"\\?\"), "{}", name.display());
        assert_eq!(as_reported(&shop.join("")).as_os_str(), name.as_os_str(), "with a slash at the end");
        assert_eq!(as_reported(&shop.join("src").join("..")).as_os_str(), name.as_os_str());
        #[cfg(unix)]
        {
            let link = dir.path().join("link");
            std::os::unix::fs::symlink(&shop, &link).unwrap();
            assert_eq!(as_reported(&link), name);
            // What a program says that runs there.
            let said = std::process::Command::new("/bin/pwd").current_dir(&link).env_remove("PWD").output().unwrap();
            assert_eq!(String::from_utf8_lossy(&said.stdout).trim_end(), name.to_string_lossy());
            // Windows puts the drive in front of it.
            assert_eq!(as_reported(Path::new("/not/there")), Path::new("/not/there"), "it is what was typed when nobody can tell");
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn sees_which_files_a_process_has_open() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().canonicalize().unwrap().join("record 項目.jsonl");
        let file = std::fs::File::create(&path).unwrap();
        assert!(open_files(&[std::process::id()]).contains(&path));
        drop(file);
        assert!(!open_files(&[std::process::id(), 99_999_999]).contains(&path));
    }

    /// A real process with an agent's name, in a real folder.
    #[cfg(unix)]
    #[test]
    fn finds_an_agent_with_its_folder_and_start_time() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().canonicalize().unwrap();
        let program = folder.join("crush");
        std::fs::write(&program, "#!/bin/sh\nsleep 20; true\n").unwrap();
        let mut child = std::process::Command::new("/bin/sh").arg(&program).current_dir(&folder).spawn().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(300));
        let mut scanner = AgentScanner::default();
        let found = scanner.scan(false).into_iter().find(|p| p.pid == child.id());
        child.kill().unwrap();
        child.wait().unwrap();
        let found = found.expect("the agent is found");
        assert_eq!((found.tool.id, found.cwd.as_str()), ("crush", folder.to_str().unwrap()));
        assert!(!scanner.scan(false).iter().any(|p| p.pid == child.id()), "and gone once it ended");
    }
}
