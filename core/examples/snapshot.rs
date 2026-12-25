//! Prints what the board would show, as JSON: `cargo run -p agent-hub-core --example snapshot`
use agent_hub_core::{claude::ClaudeAdapter, cli::*, monitor::Monitor, others::OtherTools, procs::*, tools::*, types::*};
use std::{env, path::PathBuf, sync::Arc, time::*};

fn main() {
    let home = PathBuf::from(env::var_os("HOME").or(env::var_os("USERPROFILE")).expect("a home folder"));
    let from_env = |name: &str, default: PathBuf| env::var_os(name).map_or(default, PathBuf::from);
    let folder = from_env("CLAUDE_CONFIG_DIR", home.join(".claude"));
    let programs = Programs::new(&home, login_shell_path());
    let claude = env::var_os("AGENT_HUB_CLAUDE").map(PathBuf::from).or_else(|| programs.find("claude"));
    let tools: Vec<ToolInfo> = TOOLS.iter().map(|t| ToolInfo { id: t.id, name: t.name, installed: programs.find(t.program).is_some() }).collect();
    let cli = Arc::new(CliSource::new({
        let home = home.clone();
        Box::new(move || run_claude_agents(claude.as_deref().ok_or(NOT_INSTALLED)?, &programs, &home))
    }));
    cli.refresh();
    let mut scanner = AgentScanner::default();
    let others = OtherTools::new(Box::new(move || scanner.scan()), &from_env("CODEX_HOME", home.join(".codex")), &home.join(".gemini/antigravity-cli"));
    let mut monitor = Monitor::new(vec![Box::new(ClaudeAdapter::new(folder.clone(), cli, Box::new(running))), Box::new(others)], home, &folder);
    let now = || SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis() as i64;
    let snapshot = monitor.refresh(now(), Settings::default(), &tools, &[]);
    for _ in 0..3 {
        let started = Instant::now();
        monitor.refresh(now(), Settings::default(), &tools, &[]);
        eprintln!("refresh: {:.1} ms", started.elapsed().as_secs_f64() * 1000.0);
    }
    println!("{}", serde_json::to_string(&snapshot).unwrap());
}
