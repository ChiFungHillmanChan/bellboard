//! What the app does by itself and writes down for the user, and what it finds that the user may want to do: agents in
//! its terminals that have been idle for long. It ends none of them. The page has a button for that.

use crate::{lock, now_ms, Hub};
use bellboard_core::activity::{Activity, Kind};
use bellboard_core::procs::Processes;
use bellboard_core::types::{Lamp, Session};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, Runtime, State};

/// For this long an agent has to be idle before it is worth a line, in milliseconds.
pub const IDLE_LONG: i64 = if cfg!(test) { 2_000 } else { 10 * 60_000 };

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Auto {
    /// The one that has been idle the longest is the first.
    pub idle: Vec<IdleNow>,
}

/// An agent in a terminal here that has nothing to do.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IdleNow {
    pub key: String,
    pub since: i64,
    /// The memory of its program and of all that this has started.
    pub mb: u64,
    /// The names of the programs that it has started and that still run. See `Processes::runs`.
    pub runs: Vec<String>,
}

#[tauri::command]
pub fn get_auto(hub: State<Hub>) -> Auto {
    lock(&hub.auto).clone()
}

#[tauri::command(async)]
pub fn activity(hub: State<Hub>) -> Vec<Activity> {
    lock(&hub.activities).list()
}

/// Writes down what the app has done. `why` is a code: the page has the words for it.
pub fn note(hub: &Hub, kind: Kind, name: String, tool: String, folder: String, why: &str) {
    lock(&hub.activities).add(Activity { at: now_ms(), kind, name, tool, folder, why: why.into() });
}

/// Since when an agent in a terminal here has been idle, and its program, if that is long. Only what the tool says of
/// itself counts, and not that its terminal is silent. A plain terminal is never idle: it is the user's own shell.
/// Nor is an agent whose subagents still work.
pub fn idle_long(s: &Session, now: i64) -> Option<(i64, u32)> {
    let since = s.since.filter(|since| now - since >= IDLE_LONG)?;
    (s.terminal.is_some() && s.lamp() == Lamp::Idle && s.subagent_running == 0).then_some((since, s.pid?))
}

/// Looks for them, and tells the page when something has changed. Only on the slow path, as the system has to list
/// every process for it, and it does that once for all of them. When none is idle for long it does nothing.
pub fn look<R: Runtime>(app: &AppHandle<R>) {
    let (hub, now) = (app.state::<Hub>(), now_ms());
    let of = |s: &Session| idle_long(s, now).map(|(since, pid)| (since, s.key.clone(), pid));
    let mut found: Vec<_> = lock(&hub.latest).0.iter().flat_map(|board| &board.groups).flat_map(|group| &group.sessions).filter_map(of).collect();
    found.sort();
    let mut idle = vec![];
    if !found.is_empty() {
        let mut processes = Processes::now();
        idle.extend(found.into_iter().map(|(since, key, pid)| IdleNow { key, since, mb: processes.tree_mb(pid), runs: processes.runs(pid) }));
    }
    let changed = {
        let mut auto = lock(&hub.auto);
        let changed = auto.idle != idle;
        auto.idle = idle;
        changed.then(|| auto.clone())
    };
    if let Some(auto) = changed {
        let _ = app.emit("auto", auto);
    }
}
