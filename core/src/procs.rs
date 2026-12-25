//! Which processes are alive, which of them are agents, and what this app itself costs.

use crate::tools::{by_program, is_runtime, which_tool, Tool, CLAUDE};
use std::collections::HashMap;
use std::time::{Duration, Instant};
use sysinfo::{CpuRefreshKind, Pid, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

/// Looking at every process on the computer is the most expensive thing this app does.
const SCAN_EVERY: Duration = Duration::from_secs(3);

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
}

/// Finds the agents of every tool except Claude Code, which reports its own sessions.
#[derive(Default)]
pub struct AgentScanner {
    system: System,
    last: Option<(Instant, Vec<AgentProcess>)>,
}

impl AgentScanner {
    /// The agents that are open now. A new one can take `SCAN_EVERY` to appear; one that has
    /// ended is gone at once.
    pub fn scan(&mut self) -> Vec<AgentProcess> {
        if let Some((_, found)) = self.last.as_mut().filter(|(at, _)| at.elapsed() < SCAN_EVERY) {
            let alive = running(&found.iter().map(|p| p.pid).collect::<Vec<_>>());
            found.retain(|p| alive.contains_key(&p.pid));
            return found.clone();
        }
        let found = self.look();
        self.last = Some((Instant::now(), found.clone()));
        found
    }

    fn look(&mut self) -> Vec<AgentProcess> {
        // Names of everything first, then the details of the few that could be an agent.
        self.system.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::nothing());
        let name = |p: &sysinfo::Process| p.name().to_string_lossy().into_owned();
        let maybe: Vec<Pid> = self
            .system
            .processes()
            .iter()
            .filter(|(_, p)| by_program(&name(p)).is_some() || is_runtime(&name(p)))
            .map(|(pid, _)| *pid)
            .collect();
        let once = UpdateKind::OnlyIfNotSet;
        let details = ProcessRefreshKind::nothing().with_cmd(once).with_cwd(once).with_exe(once);
        self.system.refresh_processes_specifics(ProcessesToUpdate::Some(&maybe), false, details);

        let tool_of = |pid: Pid| {
            let p = self.system.process(pid)?;
            let args: Vec<String> = p.cmd().iter().map(|a| a.to_string_lossy().into_owned()).collect();
            let desktop_app = p.exe().is_some_and(|exe| exe.to_string_lossy().contains(".app/Contents/"));
            which_tool(&name(p), &args).filter(|t| t.id != CLAUDE && !desktop_app)
        };
        let tools: HashMap<Pid, &'static Tool> = maybe.iter().filter_map(|pid| Some((*pid, tool_of(*pid)?))).collect();
        let mut found: Vec<AgentProcess> = vec![];
        for (pid, tool) in &tools {
            // An npm install is node running the real program: that is one agent, not two.
            let parents = std::iter::successors(Some(*pid), |p| self.system.process(*p)?.parent()).skip(1).take(8);
            if parents.into_iter().any(|p| tools.get(&p) == Some(tool)) {
                continue;
            }
            let Some(p) = self.system.process(*pid) else { continue };
            let cwd = p.cwd().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default();
            found.push(AgentProcess { tool, pid: pid.as_u32(), cwd, started_at: p.start_time() as i64 * 1000 });
        }
        found.sort_by_key(|p| (p.started_at, p.pid));
        found
    }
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
        let found = scanner.scan().into_iter().find(|p| p.pid == child.id());
        child.kill().unwrap();
        child.wait().unwrap();
        let found = found.expect("the agent is found");
        assert_eq!((found.tool.id, found.cwd.as_str()), ("crush", folder.to_str().unwrap()));
        assert!(!scanner.scan().iter().any(|p| p.pid == child.id()), "and gone once it ended");
    }
}
