//! What the user attaches to a message: the commands that the page calls for it. What they read of a file, and what
//! they never read, is in `bellboard_core::attach`.

use crate::{system, Hub};
use bellboard_core::attach::{self, Attached, Inside};
use std::path::PathBuf;
use std::time::SystemTime;
use tauri::ipc::{InvokeBody, Request, Response};
use tauri::State;

/// So many names of a folder are shown.
const NAMES: usize = 200;

/// The files and folders at these paths, as they were dropped on the window. What is not there is left out.
#[tauri::command(async)]
pub fn attached(paths: Vec<PathBuf>) -> Vec<Attached> {
    paths.iter().filter_map(|path| attach::describe(path)).collect()
}

/// The files and folders that the user has copied in the Finder or the Explorer, for a paste into the message box.
/// Not `async`: the system wants to be asked on the thread of the window.
#[tauri::command]
pub fn copied() -> Vec<Attached> {
    system::copied_paths().iter().filter_map(|path| attach::describe(path)).collect()
}

/// Keeps what was pasted and is no file, as a picture of the screen, in the app's own folder. The body of the request
/// is what was pasted, and its header `name` is what the page calls it.
#[tauri::command(async)]
pub fn keep_pasted(hub: State<Hub>, request: Request) -> Result<Attached, &'static str> {
    let InvokeBody::Raw(bytes) = request.body() else { return Err("unkept") };
    let name = request.headers().get("name").and_then(|name| name.to_str().ok()).unwrap_or_default();
    let file = attach::keep(&hub.pasted, name, bytes, SystemTime::now())?;
    attach::describe(&file).ok_or("unkept")
}

/// A picture that is attached, for the page to draw it.
#[tauri::command(async)]
pub fn picture(path: PathBuf) -> Result<Response, &'static str> {
    attach::picture(&path).map(Response::new)
}

/// The names in a folder that is attached.
#[tauri::command(async)]
pub fn inside(path: PathBuf) -> Option<Inside> {
    attach::inside(&path, NAMES)
}
