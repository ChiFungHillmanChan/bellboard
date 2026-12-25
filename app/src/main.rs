#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use agent_hub_core::claude::ClaudeAdapter;
use agent_hub_core::cli::{login_shell_path, run_claude_agents, CliSource, NOT_INSTALLED};
use agent_hub_core::launch::open_in_terminal;
use agent_hub_core::monitor::Monitor;
use agent_hub_core::others::OtherTools;
use agent_hub_core::procs::{running, AgentScanner};
use agent_hub_core::settings::SettingsStore;
use agent_hub_core::tools::{by_id, Programs, TOOLS};
use agent_hub_core::types::{Beat, Settings, Snapshot, ToolInfo};
use serde_json::Value;
use std::env;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter, Manager, State, WindowEvent};

/// `claude agents`, and which tools are installed.
const SLOW_REFRESH: Duration = Duration::from_secs(30);

struct Hub {
    settings: Mutex<SettingsStore>,
    latest: Mutex<(Option<Snapshot>, Option<Beat>)>,
    programs: Arc<Mutex<Programs>>,
    tools: Mutex<Vec<ToolInfo>>,
    /// For the small scripts that open a terminal window.
    scratch: PathBuf,
    home: PathBuf,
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

/// Opens a tool in the user's own terminal. The page can only name a tool from the list and a
/// folder; it cannot run a command. Errors are codes, and the page has the words for them.
#[tauri::command(async)]
fn launch(hub: State<Hub>, tool: &str, folder: &str) -> Result<(), &'static str> {
    let tool = by_id(tool).ok_or("notInstalled")?;
    let folder = match folder.trim().strip_prefix('~') {
        Some(rest) if rest.is_empty() || rest.starts_with(['/', '\\']) => hub.home.join(rest.trim_start_matches(['/', '\\'])),
        _ => PathBuf::from(folder.trim()),
    };
    if !folder.is_absolute() || !folder.is_dir() {
        return Err("noFolder");
    }
    let programs = lock(&hub.programs).clone();
    let program = programs.find(tool.program).ok_or("notInstalled")?;
    open_in_terminal(&program, &programs, &folder, &hub.scratch).map_err(|_| "failed")?;
    hub.refresh_now();
    Ok(())
}

fn installed(programs: &Programs) -> Vec<ToolInfo> {
    TOOLS.iter().map(|t| ToolInfo { id: t.id, name: t.name, installed: programs.find(t.program).is_some() }).collect()
}

/// The slow, supported sources, away from the once-a-second refresh.
fn look_around(app: AppHandle, cli: Arc<CliSource>) {
    let hub = app.state::<Hub>();
    let look = || {
        let programs = lock(&hub.programs).clone();
        *lock(&hub.tools) = installed(&programs);
        cli.refresh();
        hub.refresh_now();
    };
    look();
    if let Some(path) = login_shell_path() {
        *lock(&hub.programs) = Programs::new(&hub.home, Some(path));
        look();
    }
    loop {
        std::thread::sleep(SLOW_REFRESH);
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

fn watch(app: AppHandle, mut monitor: Monitor, woken: Receiver<()>) {
    let hub = app.state::<Hub>();
    loop {
        let started = Instant::now();
        let settings = lock(&hub.settings).get();
        let changed = {
            let tools = lock(&hub.tools).clone();
            monitor.refresh(now_ms(), settings, &tools)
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
            let _ = app.emit("state", snapshot);
        }
        let _ = app.emit("beat", beat);
        let _ = woken.recv_timeout(Duration::from_millis(beat.every_ms));
        while woken.try_recv().is_ok() {}
    }
}

fn main() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![get_state, set_settings, launch])
        .setup(|app| {
            let home = app.path().home_dir()?;
            // The same variable Claude Code itself uses for a different settings folder.
            let claude_dir = env_path("CLAUDE_CONFIG_DIR").unwrap_or_else(|| home.join(".claude"));
            let data_dir = env_path("AGENT_HUB_DATA_DIR").map_or_else(|| app.path().app_data_dir(), Ok)?;

            let programs = Arc::new(Mutex::new(Programs::new(&home, None)));
            let cli = {
                let (home, programs) = (home.clone(), programs.clone());
                Arc::new(CliSource::new(Box::new(move || {
                    let programs = lock(&programs).clone();
                    let claude = env_path("AGENT_HUB_CLAUDE").or_else(|| programs.find("claude")).ok_or(NOT_INSTALLED)?;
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
                wake: Mutex::new(wake),
            });

            let handle = app.handle().clone();
            std::thread::spawn(move || look_around(handle, cli));
            let handle = app.handle().clone();
            std::thread::spawn(move || watch(handle, Monitor::new(vec![Box::new(claude), Box::new(others)], home, &claude_dir), woken));
            Ok(())
        })
        .on_window_event(|window, event| {
            // Coming back to the window must not show data from up to ten seconds ago.
            if let WindowEvent::Focused(true) = event {
                window.state::<Hub>().refresh_now();
            }
        })
        .run(tauri::generate_context!())
        .expect("Agent Hub could not start");
}
