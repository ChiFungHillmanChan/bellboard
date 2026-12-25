//! Prints what the board would show, as JSON: `cargo run -p bellboard-core --example snapshot`
use bellboard_core::{accounts::Accounts, claude::ClaudeAccounts, cli::*, monitor::Monitor, others::OtherTools, procs::*, tools::*, types::*, usage::Usage};
use std::{env, path::{Path, PathBuf}, sync::{Arc, Mutex}, time::*};

fn main() {
    let home = PathBuf::from(env::var_os("HOME").or(env::var_os("USERPROFILE")).expect("a home folder"));
    let from_env = |name: &str, default: PathBuf| env::var_os(name).map_or(default, PathBuf::from);
    let folder = from_env("CLAUDE_CONFIG_DIR", home.join(".claude"));
    let programs = Programs::new(&home, login_shell_path());
    let claude = env::var_os("BELLBOARD_CLAUDE").map(PathBuf::from).or_else(|| programs.find("claude"));
    let tools: Vec<ToolInfo> = TOOLS.iter().map(|t| ToolInfo { id: t.id, name: t.name, installed: programs.find(t.program).is_some() }).collect();
    let accounts = Accounts::open(PathBuf::new(), &home, &folder, &from_env("CODEX_HOME", home.join(".codex"))).list();
    let clis = Arc::new(Clis::new({
        let (home, claude, programs) = (home.clone(), claude.map(Arc::<Path>::from), Arc::new(programs));
        move |account| {
            let (home, claude, programs, account) = (home.clone(), claude.clone(), programs.clone(), account.clone());
            Box::new(move || run_claude_agents(claude.as_deref().ok_or(NOT_INSTALLED)?, &programs, &home, &account))
        }
    }));
    accounts.iter().filter(|a| a.tool == CLAUDE).for_each(|a| clis.of(a).refresh());
    let info = accounts.iter().map(|a| AccountInfo { id: a.id(), tool: a.tool, name: a.name.clone(), chosen: a.name.is_empty(), usage: Usage::default() }).collect::<Vec<_>>();
    let accounts = Arc::new(Mutex::new(accounts));
    let mut scanner = AgentScanner::default();
    let others = OtherTools::new(Box::new(move || scanner.scan()), accounts.clone(), &home.join(".gemini/antigravity-cli"));
    let mut monitor = Monitor::new(vec![Box::new(ClaudeAccounts::new(accounts, clis, running)), Box::new(others)], home, &folder);
    let now = || SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis() as i64;
    let snapshot = monitor.refresh(now(), Settings::default(), &tools, info.clone(), &[]);
    for _ in 0..3 {
        let started = Instant::now();
        monitor.refresh(now(), Settings::default(), &tools, info.clone(), &[]);
        eprintln!("refresh: {:.1} ms", started.elapsed().as_secs_f64() * 1000.0);
    }
    println!("{}", serde_json::to_string(&snapshot).unwrap());
}
