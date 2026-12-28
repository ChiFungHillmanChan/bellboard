//! The commands for the agents that the user adds: see `own` in the core.

use crate::{installed, lock, Hub};
use bellboard_core::own::Own;
use tauri::State;

/// The list has changed: the window hears it now, and not with the next search for the tools. A search that has begun
/// before sees that there is another list, and begins again.
fn told(hub: &Hub) {
    let tools = installed(hub);
    *lock(&hub.tools) = tools;
    hub.refresh_now();
}

/// Adds an agent, by the command that the user types for it.
#[tauri::command(async)]
pub fn own_add(hub: State<Hub>, own: Own) -> Result<(), &'static str> {
    let programs = hub.programs();
    lock(&hub.owns).add(&own, &programs)?;
    told(&hub);
    Ok(())
}

/// Takes one off the list. Not while one is open: it would go on out of the user's sight, and one in a terminal here could
/// not be found any more.
#[tauri::command(async)]
pub fn own_remove(hub: State<Hub>, program: &str) -> Result<(), &'static str> {
    let here = lock(&hub.terminals).open.values().any(|open| open.tool == program);
    let shown = lock(&hub.latest).0.iter().flat_map(|board| &board.groups).flat_map(|group| &group.sessions).any(|s| s.tool == program);
    if here || shown {
        return Err("ownOpen");
    }
    lock(&hub.owns).remove(program)?;
    told(&hub);
    Ok(())
}
