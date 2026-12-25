//! The app's own commands, called the way the page calls them, with a stand-in for `claude`.

use super::*;
use serde_json::json;
use std::fs;
use tauri::test::{get_ipc_response, mock_builder, mock_context, noop_assets, MockRuntime, INVOKE_KEY};
use tauri::webview::InvokeRequest;
use tauri::WebviewWindow;

/// Behaves like a session that asks one question: it writes the same two files, and waits for
/// one key. `claude agents` and `claude rm` answer like the real ones.
const CLAUDE_STAND_IN: &str = r#"#!/bin/sh
case "$1" in
agents) echo '[{"id":"ab12cd34","sessionId":"old","kind":"background","state":"blocked","cwd":"/w/old","name":"old one"}]'; exit ;;
rm) echo "$2" > "$CLAUDE_CONFIG_DIR/removed"; exit ;;
esac
mkdir -p "$CLAUDE_CONFIG_DIR/projects/any"
echo '{"type":"assistant","message":{"content":[{"type":"tool_use","id":"t1","name":"AskUserQuestion","input":{"questions":[{"question":"Which colour?","options":[{"label":"Red"},{"label":"Green"}]}]}}]}}' > "$CLAUDE_CONFIG_DIR/projects/any/s1.jsonl"
echo "{\"pid\":$$,\"sessionId\":\"s1\",\"cwd\":\"$PWD\",\"status\":\"waiting\",\"waitingFor\":\"input needed\"}" > "$CLAUDE_CONFIG_DIR/sessions/$$.json"
stty -icanon
echo "$*" > "$CLAUDE_CONFIG_DIR/args"
dd bs=1 count=1 2>/dev/null > "$CLAUDE_CONFIG_DIR/key"
sleep 60
"#;

fn call(window: &WebviewWindow<MockRuntime>, command: &str, body: Value) -> Result<Value, Value> {
    let url = if cfg!(windows) { "http://tauri.localhost" } else { "tauri://localhost" };
    let request = InvokeRequest {
        cmd: command.into(),
        callback: tauri::ipc::CallbackFn(0),
        error: tauri::ipc::CallbackFn(1),
        url: url.parse().unwrap(),
        body: body.into(),
        headers: Default::default(),
        invoke_key: INVOKE_KEY.into(),
    };
    get_ipc_response(window, request).map(|body| body.deserialize().unwrap())
}

fn until<T>(what: &str, mut look: impl FnMut() -> Option<T>) -> T {
    for _ in 0..200 {
        if let Some(found) = look() {
            return found;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    panic!("never happened: {what}");
}

#[test]
fn open_answer_and_stop() {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().canonicalize().unwrap();
    let (config, work, claude) = (base.join("config"), base.join("my work"), base.join("claude"));
    fs::create_dir_all(config.join("sessions")).unwrap();
    fs::create_dir_all(&work).unwrap();
    fs::write(&claude, CLAUDE_STAND_IN).unwrap();
    std::process::Command::new("chmod").arg("+x").arg(&claude).status().unwrap();
    // The only test in this program, so nothing else reads these at the same time.
    for (name, value) in [("CLAUDE_CONFIG_DIR", &config), ("AGENT_HUB_CLAUDE", &claude), ("AGENT_HUB_DATA_DIR", &base.join("data")), ("CODEX_HOME", &base.join("codex"))] {
        std::env::set_var(name, value);
    }
    let mut app = with_hub(mock_builder()).build(mock_context(noop_assets())).unwrap();
    start(&mut app).unwrap();
    let window = tauri::WebviewWindowBuilder::new(&app, "main", Default::default()).build().unwrap();
    let find = |key: &str| {
        let state = call(&window, "get_state", json!({})).unwrap();
        let groups = state[0]["groups"].as_array().cloned().unwrap_or_default();
        groups.iter().flat_map(|g| g["sessions"].as_array().unwrap().clone()).find(|s| s["key"] == key)
    };

    let open = |what: Value| call(&window, "open_here", json!({ "what": what, "cols": 90, "rows": 30, "output": "__CHANNEL__:7" }));
    assert_eq!(open(json!({ "new": { "tool": "claude", "folder": "/nope" } })), Err(json!("noFolder")));
    assert_eq!(open(json!({ "new": { "tool": "/bin/sh", "folder": work } })), Err(json!("notInstalled")), "only tools from the list");
    let id = open(json!({ "new": { "tool": "claude", "folder": work } })).unwrap();

    let s = until("the question is on the board", || find("claude:s1").filter(|s| s["ask"]["id"] == "t1" && s["terminal"] == id));
    assert_eq!(s["ask"]["questions"][0]["choices"][1]["label"], "Green");
    assert_eq!(s["cwd"], json!(work), "it runs in the chosen folder");
    let answer = |ask: &str, choice: u8| call(&window, "answer", json!({ "key": "claude:s1", "ask": ask, "choice": choice }));
    until("it reads its keys", || config.join("args").exists().then_some(()));
    assert_eq!(answer("another", 2), Err(json!("gone")));
    assert_eq!(answer("t1", 3), Err(json!("gone")), "there are two choices");
    assert_eq!(answer("t1", 2), Ok(Value::Null));
    assert_eq!(until("the key arrives", || fs::read_to_string(config.join("key")).ok().filter(|k| !k.is_empty())), "2");
    assert_eq!(answer("t1", 1), Err(json!("gone")), "a second click must not answer the next question");
    assert_eq!(fs::read_to_string(config.join("args")).unwrap(), "\n", "nothing is added to the command");

    assert!(!may_quit(app.handle()), "an agent is running in this window");
    call(&window, "stop", json!({ "key": "claude:s1", "force": false, "window": false })).unwrap();
    until("the terminal is gone", || may_quit(app.handle()).then_some(()));
    until("the session is off the board", || find("claude:s1").is_none().then_some(()));

    until("the stalled one is on the board", || find("claude:old"));
    call(&window, "stop", json!({ "key": "claude:old", "force": false, "window": false })).unwrap();
    assert_eq!(fs::read_to_string(config.join("removed")).unwrap().trim(), "ab12cd34");
}
