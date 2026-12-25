#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use bellboard_core::claude::{asks_now, ClaudeAdapter, SESSION_SETTINGS};
use bellboard_core::cli::{login_shell_path, run_claude_agents, CliSource, NOT_INSTALLED};
use bellboard_core::control::{background, end, place_of, Background};
use bellboard_core::launch::open_in_terminal;
use bellboard_core::monitor::{Monitor, Terminal};
use bellboard_core::others::{stamp, OtherTools, Stamp};
use bellboard_core::procs::{running, AgentScanner};
use bellboard_core::pty::{Pty, Start};
use bellboard_core::settings::SettingsStore;
use bellboard_core::talk::{read_talk, Turn};
use bellboard_core::tools::{by_id, Programs, ANTIGRAVITY, CLAUDE, CODEX, TOOLS};
use bellboard_core::types::{AskKind, Beat, Session, Settings, Snapshot, ToolInfo};
use serde::Deserialize;
use serde_json::Value;
use std::collections::HashMap;
use std::env;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tauri::ipc::{Channel, InvokeResponseBody};
use tauri::{App, AppHandle, Builder, Emitter, Manager, Runtime, State, UserAttentionType, WindowEvent};

/// `claude agents`, and which tools are installed.
const SLOW_REFRESH: Duration = Duration::from_secs(30);
/// A question that is still there this long after an answer did not get it, and may be answered again.
const ANSWER_AGAIN: Duration = Duration::from_secs(3);

struct Hub {
    settings: Mutex<SettingsStore>,
    latest: Mutex<(Option<Snapshot>, Option<Beat>)>,
    programs: Arc<Mutex<Programs>>,
    tools: Mutex<Vec<ToolInfo>>,
    /// For the small scripts that open a terminal window.
    scratch: PathBuf,
    home: PathBuf,
    claude_dir: PathBuf,
    cli: Arc<CliSource>,
    /// The terminals inside this window, by their number.
    terminals: Mutex<(u32, HashMap<u32, (Pty, Terminal)>)>,
    /// Questions that were answered from here, and when: a second click must not answer the next.
    answered: Mutex<HashMap<String, Instant>>,
    /// Ends the wait between two refreshes early.
    wake: Mutex<Sender<()>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

impl Hub {
    fn refresh_now(&self) {
        let _ = lock(&self.wake).send(());
    }

    /// The page names a session by its key; everything else about it is looked up here.
    fn session(&self, key: &str) -> Option<Session> {
        let latest = lock(&self.latest);
        latest.0.iter().flat_map(|s| &s.groups).flat_map(|g| &g.sessions).find(|s| s.key == key).cloned()
    }

    fn program(&self, tool: &str) -> Option<PathBuf> {
        let ours = env_path("BELLBOARD_CLAUDE").filter(|_| tool == CLAUDE);
        ours.or_else(|| lock(&self.programs).find(by_id(tool)?.program))
    }

    /// Without this file an agent still runs; its questions are then answered in its terminal.
    fn claude_settings(&self) -> Option<PathBuf> {
        let file = self.scratch.with_file_name("claude-session.json");
        let there = || std::fs::read_to_string(&file).is_ok_and(|text| text == SESSION_SETTINGS);
        if !there() {
            std::fs::create_dir_all(file.parent()?).ok()?;
            std::fs::write(&file, SESSION_SETTINGS).ok()?;
        }
        Some(file)
    }

    /// What the user typed as a folder. `~` is their home.
    fn folder(&self, typed: &str) -> Result<PathBuf, &'static str> {
        let typed = typed.trim();
        let folder = match typed.strip_prefix('~') {
            Some(rest) if rest.is_empty() || rest.starts_with(['/', '\\']) => self.home.join(rest.trim_start_matches(['/', '\\'])),
            _ => PathBuf::from(typed),
        };
        if folder.is_absolute() && folder.is_dir() { Ok(folder) } else { Err("noFolder") }
    }
}

/// For a window that has just loaded: everything it missed.
#[tauri::command]
fn get_state(hub: State<Hub>) -> (Option<Snapshot>, Option<Beat>) {
    lock(&hub.latest).clone()
}

#[tauri::command]
fn set_settings(hub: State<Hub>, patch: Value) -> Result<Settings, String> {
    let settings = lock(&hub.settings).set(&patch)?;
    hub.refresh_now();
    Ok(settings)
}

// Every command below takes only a tool from the list, a folder, or the key of a session on the
// board. The page cannot run a command of its own. Errors are codes, and the page has the words
// for them; anything else is the tool's own message.

/// Opens a tool in the user's own terminal app.
#[tauri::command(async)]
fn launch(hub: State<Hub>, tool: &str, folder: &str) -> Result<(), &'static str> {
    let folder = hub.folder(folder)?;
    let program = hub.program(tool).ok_or("notInstalled")?;
    let programs = lock(&hub.programs).clone();
    open_in_terminal(&program, &programs, &folder, &hub.scratch).map_err(|_| "failed")?;
    hub.refresh_now();
    Ok(())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
enum What {
    New { tool: String, folder: String },
    /// Go on with a session here, in the tool's own way. If it is open somewhere else it is
    /// ended there first: two programs must not write one conversation.
    Continue { key: String },
}

/// Opens a terminal inside the window and returns its number.
#[tauri::command(async)]
fn open_here<R: Runtime>(app: AppHandle<R>, hub: State<Hub>, what: What, cols: u16, rows: u16, output: Channel<InvokeResponseBody>) -> Result<u32, &'static str> {
    let find = |tool: &str| hub.program(tool).ok_or("notInstalled");
    // `ours`: this app starts Claude Code itself, so its questions can come up here.
    let (program, folder, args, key, ours) = match what {
        What::New { tool, folder } => (find(&tool)?, hub.folder(&folder)?, vec![], None, tool == CLAUDE),
        What::Continue { key } => {
            let s = hub.session(&key).ok_or("gone")?;
            // Everything that can be missing comes first: after that the other one is ended.
            let (program, folder) = (find(s.tool)?, hub.folder(&s.cwd)?);
            let words = match (s.tool, s.job, s.session_id) {
                (CLAUDE, Some(job), _) => ["attach".to_string(), job],
                (tool, None, Some(id)) if s.record.is_some() => {
                    let word = [(CLAUDE, "--resume"), (CODEX, "resume"), (ANTIGRAVITY, "--conversation")].into_iter().find(|(t, _)| *t == tool);
                    let word = word.ok_or("cannotContinue")?.1;
                    if s.pid.is_some_and(|pid| !end(pid, s.started_at, false)) {
                        return Err("stillRunning");
                    }
                    [word.to_string(), id]
                }
                _ => return Err("cannotContinue"),
            };
            let ours = words[0] == "--resume";
            (program, folder, words.to_vec(), Some(key), ours)
        }
    };
    let programs = lock(&hub.programs).clone();
    // Held until the terminal is on the list, so its end cannot come first.
    let mut terminals = lock(&hub.terminals);
    let id = terminals.0 + 1;
    let file = ours.then(|| hub.claude_settings()).flatten();
    let start = Start { program: &program, file: file.as_deref().map(|f| ("--settings", f)), args: &args, folder: &folder, cols, rows };
    let on_output = Box::new(move |bytes: &[u8]| drop(output.send(InvokeResponseBody::Raw(bytes.to_vec()))));
    let handle = app.clone();
    let on_end = Box::new(move || {
        let hub = handle.state::<Hub>();
        lock(&hub.terminals).1.remove(&id);
        let _ = handle.emit("terminal-ended", id);
        hub.refresh_now();
    });
    let pty = Pty::open(&start, &programs, on_output, on_end).map_err(|_| "failed")?;
    let terminal = Terminal { id, pid: pty.pid, key };
    terminals.0 = id;
    terminals.1.insert(id, (pty, terminal));
    drop(terminals);
    hub.refresh_now();
    Ok(id)
}

#[tauri::command]
fn terminal_type(hub: State<Hub>, id: u32, text: &str) {
    if let Some((pty, _)) = lock(&hub.terminals).1.get(&id) {
        let _ = pty.write(text.as_bytes());
    }
}

#[tauri::command]
fn terminal_size(hub: State<Hub>, id: u32, cols: u16, rows: u16) {
    if let Some((pty, _)) = lock(&hub.terminals).1.get(&id) {
        pty.resize(cols, rows);
    }
}

#[tauri::command]
fn terminal_close(hub: State<Hub>, id: u32) {
    if let Some((pty, _)) = lock(&hub.terminals).1.get(&id) {
        pty.close();
    }
}

/// Ends a session, or takes one that ended long ago off Claude's list: `remove`, which is what
/// the user agreed to. `window`: close the terminal window that it leaves empty as well.
#[tauri::command(async)]
fn stop(hub: State<Hub>, key: &str, remove: bool, force: bool, window: bool) -> Result<(), String> {
    let Some(s) = hub.session(key) else { return Ok(()) };
    if remove && (s.job.is_none() || s.pid.is_some()) {
        return Err("changed".into());
    }
    if let Some(job) = &s.job {
        let claude = hub.program(CLAUDE).ok_or("notInstalled")?;
        let programs = lock(&hub.programs).clone();
        background(if remove { Background::Remove } else { Background::Stop }, &claude, &programs, &hub.home, job)?;
        hub.cli.refresh();
    } else if let Some(id) = s.terminal {
        terminal_close(hub.clone(), id);
    } else if let Some(pid) = s.pid {
        let place = place_of(pid).filter(|_| window);
        if !end(pid, s.started_at, force) {
            return Err("stillRunning".into());
        }
        if let Some(place) = place {
            std::thread::sleep(Duration::from_millis(400)); // the shell needs a moment to be idle
            place.close();
        }
    }
    hub.refresh_now();
    Ok(())
}

/// Brings the terminal window of a session to the front.
#[tauri::command(async)]
fn show(hub: State<Hub>, key: &str) -> Result<(), &'static str> {
    let place = hub.session(key).and_then(|s| s.pid).and_then(place_of);
    if place.is_some_and(|p| p.show()) { Ok(()) } else { Err("noWindow") }
}

/// The conversation, or nothing when it is still as it was at `seen`.
#[tauri::command(async)]
fn talk(hub: State<Hub>, key: &str, seen: Option<Stamp>) -> Option<(Stamp, Vec<Turn>)> {
    let s = hub.session(key)?;
    let path = s.record?;
    let now = stamp(&path).filter(|now| Some(*now) != seen)?;
    Some((now, read_talk(s.tool, &path)))
}

/// Answers with the one key that the agent's own menu takes: a number, or Esc for "no". Only in
/// a terminal of this window, and only while the agent still asks the same thing.
#[tauri::command(async)]
fn answer(hub: State<Hub>, key: &str, ask: &str, choice: u8) -> Result<(), &'static str> {
    let s = hub.session(key).ok_or("gone")?;
    let now = asks_now(&hub.claude_dir, &s).filter(|now| s.ask.as_ref() == Some(now) && now.id == ask && now.simple).ok_or("gone")?;
    let keys = match (now.kind, choice) {
        (AskKind::Permission, 0) => "\x1b".to_string(),
        (AskKind::Permission, 1) => "1".to_string(),
        (AskKind::Question, 1..) if now.questions.first().is_some_and(|q| usize::from(choice) <= q.choices.len()) => choice.to_string(),
        _ => return Err("gone"),
    };
    let terminals = lock(&hub.terminals);
    let (pty, _) = s.terminal.and_then(|id| terminals.1.get(&id)).ok_or("gone")?;
    let mut answered = lock(&hub.answered);
    answered.retain(|_, at| at.elapsed() < ANSWER_AGAIN);
    if answered.insert(ask.to_string(), Instant::now()).is_some() {
        return Err("gone");
    }
    drop(answered);
    pty.write(keys.as_bytes()).map_err(|_| "failed")?;
    hub.refresh_now();
    Ok(())
}

/// Ends the app, and first the terminals inside it.
#[tauri::command(async)]
fn quit<R: Runtime>(app: AppHandle<R>, hub: State<Hub>) {
    lock(&hub.terminals).1.values().for_each(|(pty, _)| pty.close());
    for _ in 0..30 {
        if lock(&hub.terminals).1.is_empty() {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    app.exit(0);
}

/// `true` when the app may close now. Otherwise the page asks first, because agents that run
/// inside this window end with it.
fn may_quit<R: Runtime>(app: &AppHandle<R>) -> bool {
    let open = lock(&app.state::<Hub>().terminals).1.len();
    if open > 0 {
        let _ = app.emit("quit-asked", open);
    }
    open == 0
}

fn installed(programs: &Programs) -> Vec<ToolInfo> {
    TOOLS.iter().map(|t| ToolInfo { id: t.id, name: t.name, installed: programs.find(t.program).is_some() }).collect()
}

/// The slow, supported sources, away from the once-a-second refresh.
fn look_around<R: Runtime>(app: AppHandle<R>) {
    let hub = app.state::<Hub>();
    let look = || {
        let programs = lock(&hub.programs).clone();
        *lock(&hub.tools) = installed(&programs);
        hub.cli.refresh();
        hub.refresh_now();
    };
    look();
    let mut tries = 0;
    let mut ask_shell = || {
        tries += 1;
        let path = if tries <= 3 { login_shell_path() } else { None };
        let found = path.is_some();
        if found {
            tries = 3;
            *lock(&hub.programs) = Programs::new(&hub.home, path);
        }
        found
    };
    if ask_shell() {
        look();
    }
    loop {
        std::thread::sleep(SLOW_REFRESH);
        ask_shell();
        look();
    }
}

fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

fn env_path(name: &str) -> Option<PathBuf> {
    env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from)
}

fn antigravity_dir(home: &Path) -> PathBuf {
    home.join(".gemini").join("antigravity-cli")
}

fn watch<R: Runtime>(app: AppHandle<R>, mut monitor: Monitor, woken: Receiver<()>) {
    let hub = app.state::<Hub>();
    let mut waiting = 0;
    loop {
        let started = Instant::now();
        let settings = lock(&hub.settings).get();
        let changed = {
            let tools = lock(&hub.tools).clone();
            let mut terminals: Vec<Terminal> = lock(&hub.terminals).1.values().map(|(_, t)| t.clone()).collect();
            terminals.sort_by_key(|t| t.id);
            monitor.refresh(now_ms(), settings, &tools, &terminals)
        };
        let visible = app.get_webview_window("main").is_some_and(|w| w.is_visible().unwrap_or(true) && !w.is_minimized().unwrap_or(false));
        let beat = monitor.beat(now_ms(), started, visible, settings);
        {
            let mut latest = lock(&hub.latest);
            latest.1 = Some(beat);
            if changed.is_some() {
                latest.0.clone_from(&changed);
            }
        }
        if let Some(snapshot) = changed {
            let now = snapshot.counts.waiting;
            if let Some(window) = app.get_webview_window("main").filter(|_| now != waiting) {
                let _ = window.set_badge_count((now > 0).then_some(now as i64));
                if now > waiting && !window.is_focused().unwrap_or(true) {
                    let _ = window.request_user_attention(Some(UserAttentionType::Informational));
                }
            }
            waiting = now;
            let _ = app.emit("state", snapshot);
        }
        let _ = app.emit("beat", beat);
        let _ = woken.recv_timeout(Duration::from_millis(beat.every_ms));
        while woken.try_recv().is_ok() {}
    }
}

/// The usual menu, but with a Quit that asks first when agents run inside the window.
#[cfg(target_os = "macos")]
fn menu<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<tauri::menu::Menu<R>> {
    use tauri::menu::{Menu, MenuItem, PredefinedMenuItem as Item, Submenu};
    let line = || Item::separator(app);
    let quit = MenuItem::with_id(app, "quit", "Quit Bellboard", true, Some("Cmd+Q"))?;
    let own = [&Item::about(app, None, None)? as &dyn tauri::menu::IsMenuItem<_>, &line()?, &Item::hide(app, None)?, &Item::hide_others(app, None)?, &line()?, &quit];
    let edit = [
        &Item::undo(app, None)? as &dyn tauri::menu::IsMenuItem<_>,
        &Item::redo(app, None)?,
        &line()?,
        &Item::cut(app, None)?,
        &Item::copy(app, None)?,
        &Item::paste(app, None)?,
        &Item::select_all(app, None)?,
    ];
    let window = [&Item::minimize(app, None)? as &dyn tauri::menu::IsMenuItem<_>, &Item::maximize(app, None)?, &Item::fullscreen(app, None)?, &Item::close_window(app, None)?];
    Menu::with_items(
        app,
        &[&Submenu::with_items(app, "Bellboard", true, &own)?, &Submenu::with_items(app, "Edit", true, &edit)?, &Submenu::with_items(app, "Window", true, &window)?],
    )
}

/// Finds the folders, and starts the two threads that watch.
fn start<R: Runtime>(app: &mut App<R>) -> Result<(), Box<dyn std::error::Error>> {
    let home = app.path().home_dir()?;
    // The same variable Claude Code itself uses for a different settings folder.
    let claude_dir = env_path("CLAUDE_CONFIG_DIR").unwrap_or_else(|| home.join(".claude"));
    let data_dir = env_path("BELLBOARD_DATA_DIR").map_or_else(|| app.path().app_data_dir(), Ok)?;

    let programs = Arc::new(Mutex::new(Programs::new(&home, None)));
    let cli = {
        let (home, programs) = (home.clone(), programs.clone());
        Arc::new(CliSource::new(Box::new(move || {
            let programs = lock(&programs).clone();
            let claude = env_path("BELLBOARD_CLAUDE").or_else(|| programs.find("claude")).ok_or(NOT_INSTALLED)?;
            run_claude_agents(&claude, &programs, &home)
        })))
    };
    let others = {
        let codex_dir = env_path("CODEX_HOME").unwrap_or_else(|| home.join(".codex"));
        let mut scanner = AgentScanner::default();
        OtherTools::new(Box::new(move || scanner.scan()), &codex_dir, &antigravity_dir(&home))
    };
    let claude = ClaudeAdapter::new(claude_dir.clone(), cli.clone(), Box::new(running));

    let (wake, woken) = channel();
    app.manage(Hub {
        settings: Mutex::new(SettingsStore::open(data_dir.join("settings.json"))),
        latest: Mutex::default(),
        tools: Mutex::new(vec![]),
        programs,
        scratch: data_dir.join("launch"),
        home: home.clone(),
        claude_dir: claude_dir.clone(),
        wake: Mutex::new(wake),
        cli,
        terminals: Mutex::default(),
        answered: Mutex::default(),
    });

    let handle = app.handle().clone();
    std::thread::spawn(move || look_around(handle));
    let handle = app.handle().clone();
    std::thread::spawn(move || watch(handle, Monitor::new(vec![Box::new(claude), Box::new(others)], home, &claude_dir), woken));
    Ok(())
}

fn with_hub<R: Runtime>(builder: Builder<R>) -> Builder<R> {
    builder
        .invoke_handler(tauri::generate_handler![
            get_state,
            set_settings,
            launch,
            open_here,
            terminal_type,
            terminal_size,
            terminal_close,
            stop,
            show,
            talk,
            answer,
            quit
        ])
        .on_menu_event(|app, event| {
            if event.id() == "quit" && may_quit(app) {
                app.exit(0);
            }
        })
        .on_window_event(|window, event| match event {
            // Coming back to the window must not show data from up to ten seconds ago.
            WindowEvent::Focused(true) => window.state::<Hub>().refresh_now(),
            WindowEvent::CloseRequested { api, .. } if !may_quit(window.app_handle()) => api.prevent_close(),
            _ => {}
        })
}

fn main() {
    let builder = with_hub(Builder::default()).setup(|app| start(app));
    #[cfg(target_os = "macos")]
    let builder = builder.menu(menu);
    builder.run(tauri::generate_context!()).expect("Bellboard could not start");
}

#[cfg(all(test, unix))]
mod tests;
