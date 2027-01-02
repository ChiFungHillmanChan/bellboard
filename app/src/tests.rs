//! The app's own commands, called the way the page calls them, with a stand-in for `claude`.

use super::*;
use bellboard_core::clock::Local;
use bellboard_core::load::Load;
use bellboard_core::tools::TOOLS;
use bellboard_core::types::{AccountInfo, Status, Subagent};
use bellboard_core::usage::Limit;
use serde_json::json;
use std::fs;
use std::sync::atomic::{AtomicI64, AtomicUsize};
use tauri::test::{get_ipc_response, mock_builder, mock_context, noop_assets, MockRuntime, INVOKE_KEY};
use tauri::webview::InvokeRequest;
use tauri::{Listener as _, WebviewWindow};

/// Behaves like a session that asks one question: it writes the same two files, and waits for
/// one key. `claude agents` and `claude rm` answer like the real ones. Like the real one, it writes
/// a question down before the answer only when a hook wants to hear about it. With `-p` it is asked how much is used, and is
/// no session then: it says nothing, and so does every other stand-in that says who is signed in.
const CLAUDE_STAND_IN: &str = r#"#!/bin/sh
case "$1" in
agents) echo '[{"id":"ab12cd34","sessionId":"old","kind":"background","state":"blocked","cwd":"/w/old","name":"old one"}]'; exit ;;
--version) echo '2.1.317 (Claude Code)'; exit ;;
auth) echo '{"loggedIn":true,"email":"me@example.com","subscriptionType":"max"}'; exit ;;
-p) exit ;;
stop | rm) echo "$2" > "$CLAUDE_CONFIG_DIR/$1"; exit ;;
esac
mkdir -p "$CLAUDE_CONFIG_DIR/projects/any" "$CLAUDE_CONFIG_DIR/sessions"
[ "$1" = --settings ] && grep -q PreToolUse "$2" && echo '{"type":"assistant","message":{"content":[{"type":"tool_use","id":"t1","name":"AskUserQuestion","input":{"questions":[{"question":"Which colour?","options":[{"label":"Red"},{"label":"Green"}]}]}}]}}' > "$CLAUDE_CONFIG_DIR/projects/any/s1.jsonl"
echo "{\"pid\":$$,\"sessionId\":\"s1\",\"cwd\":\"$PWD\",\"status\":\"waiting\",\"waitingFor\":\"input needed\"}" > "$CLAUDE_CONFIG_DIR/sessions/$$.json"
stty -icanon
echo "$*" > "$CLAUDE_CONFIG_DIR/args"
case "$*" in *remote-control*) echo "{\"pid\":$$,\"sessionId\":\"s1\",\"cwd\":\"$PWD\",\"status\":\"idle\"}" > "$CLAUDE_CONFIG_DIR/sessions/$$.json"; dd bs=1 count=16 2>/dev/null > "$CLAUDE_CONFIG_DIR/phone"; sleep 60;; esac
dd bs=1 count=1 2>/dev/null > "$CLAUDE_CONFIG_DIR/key"
sleep 60
"#;

/// Reports its state the way the real one does: it asks, and the first key is the answer.
/// One that goes on with an older conversation only rings the bell, like tools that do not report.
const CODEX_STAND_IN: &str = r#"#!/bin/sh
[ "$1" = app-server ] && exit
echo "$*" > "$CODEX_HOME/args"
stty -icanon -echo
[ "$1" = resume ] && printf '\a' && dd bs=1 count=1 2>/dev/null > "$CODEX_HOME/bell" && sleep 60
printf '\033]7501;state=blocked:app=codex:kind=permission\033\\'
dd bs=1 count=1 2>/dev/null > "$CODEX_HOME/key"
printf '\033]7501;state=working:app=codex\033\\'
sleep 60
"#;

/// Counts to 200 and then says back what is typed. In a folder with the name "flood" it writes more
/// than a terminal keeps, and then its size each time that changes, as a tool draws its screen again.
const COUNTING_STAND_IN: &str = r#"#!/bin/sh
case "$1" in agents) echo '[]'; exit ;; --version) echo '2.1.317 (Claude Code)'; exit ;; auth) echo '{"loggedIn":true}'; exit ;; -p) exit ;; esac
stty -echo
echo "{\"pid\":$$,\"sessionId\":\"s$$\",\"cwd\":\"$PWD\",\"status\":\"busy\"}" > "$CLAUDE_CONFIG_DIR/sessions/$$.json"
case "$PWD" in */flood)
	trap 'echo "size $(stty size)"' WINCH
	dd if=/dev/zero bs=600000 count=1 2>/dev/null | tr '\0' x
	echo flooded
	while :; do sleep 0.05; done ;;
esac
i=0
while [ $i -lt 200 ]; do i=$((i + 1)); echo "<$i>"; sleep 0.01; done
while read -r word; do echo "<$word>"; done
"#;

/// Draws an input line and says back what is typed after its mark, as Claude Code or as Codex: only the
/// first has a box around it, and each says in its own way what it is doing. As Crush it says nothing. The name of its folder
/// decides what else it does. In that folder it keeps every key that it reads, and every line that was
/// sent to it, without a space at its end. While a list of its own is open, Enter sends nothing.
const TYPING_STAND_IN: &str = r#"#!/bin/sh
case "$1" in agents) echo '[]'; exit ;; --version) echo '2.1.317 (Claude Code)'; exit ;; auth) echo '{"loggedIn":true}'; exit ;; -p) exit ;; app-server) exit ;; esac
stty -icanon -echo -icrnl
esc=$(printf '\033') enter=$(printf '\r') back=$(printf '\177') typed= line= above= below= polls= again= output= late= left=
case "$PWD" in */stays/*) trap '' HUP TERM ;; esac # it does not end when it is asked to
says() {
	case "$0" in
	*codex) printf '\033]7501;state=%s:app=codex\033\\' "$1" ;;
	*crush) ;;
	*) case "$1" in working) status=busy ;; blocked) status=waiting ;; *) status=idle ;; esac
		echo "{\"pid\":$$,\"sessionId\":\"s$$\",\"cwd\":\"$PWD\",\"status\":\"$status\"}" > "$CLAUDE_CONFIG_DIR/sessions/$$.json" ;;
	esac
}
draw() {
	printf '\033[2J\033[H> before\r\n\r\n'
	case "$PWD" in
	*/works*) output=${output}x; printf '  edited %s\r\n\r\n' "$output" ;;
	*/whole) # as many rows as fit, and none is like another: the older one is longer
		size=$(stty size) i=$((${size% *} - 10))
		while [ $i -gt 0 ]; do printf '  %.*s\r\n' $i xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx; i=$((i - 1)); done ;;
	esac
	[ -n "$late" ] && printf '  a word from a plugin\r\n\r\n'
	[ -n "$above" ] && printf '  %s\r\n\r\n' "$above"
	case "$0" in
	*codex | *crush) printf '\033[1m> \033[0m%s\r\n\r\n  ? for help' "$line" ;;
	*) printf '────────\r\n\033[1m> \033[0m%s\r\n────────\r\n  ? for help' "$line" ;;
	esac
	[ "$late" = 1 ] && printf '\r\n  a line of its status'
	[ -n "$below" ] && printf '\r\n  %s' "$below"
	case "$PWD" in */cursor) printf '\033[3;%sH' $((3 + ${#line})) ;; esac # it stands behind the text
}
greet() { draw; says idle; sleep 0.3; late=1; draw; } # two rows come by themselves after the first prompt
redraw() { # never in the trap itself: the shell can run that inside of $(...), and then the text has the drawing in it
	case "$PWD" in
	*/pauses) trap '' WINCH; again=; sleep 0.7; printf '\033[2J\033[H> before\r\n'; sleep 0.5 ;;
	*) again=; stty size >> drawn ;;
	esac
	draw
}
ask() { printf '\033[2J\033[HDo you want to proceed?\r\n❯ 1. Yes\r\n  2. No\r\n'; }
list() { printf '\033[2J\033[H  Update available\r\n\r\n› 1. Update now\r\n  2. Skip\r\n'; }
file() { while [ ! -e "$1" ]; do sleep 0.05; done; }
case "$PWD" in
*/newer) list; says idle ;;
*/opens) list; says idle; file go; printf '\033[?2004h'; draw ;;
*/view) printf '\033[2J\033[H  Settings\r\n\r\n  Theme  dark\r\n'; says idle ;;
*/note) printf '\033[?2004h'; line='[Pasted text #1 +9 lines]'; draw; says idle ;;
*/long | */long-draft) # drawn once, and then more than a terminal keeps, all in one place
	case "$PWD" in *draft) line='mine ' ;; esac
	printf '\033[?2004h'; draw
	dd if=/dev/zero bs=600000 count=1 2>/dev/null | tr '\0' '\r'
	case "$0" in *codex) row=3 ;; *) row=4 ;; esac
	[ -n "$line" ] && printf '\033[%s;1H\033[2m>\033[0m' "$row"
	printf '\033[%s;%sH' "$row" $((3 + ${#line})); says idle ;;
*/asks) ask; says blocked ;;
*/question) printf '\033[2J\033[H> before\r\n\r\nRun the tests? (y/n) '; says idle ;;
*/greets) printf '\033[?2004h'; greet ;;
*/trusts) printf '\033[?2004h'; draw; says idle; sleep 0.3; ask; says blocked; file go; greet ;;
*/spins) polls=1; stty min 0 time 1; printf '\033[?2004h'; draw; says idle ;; # it never stops writing: see below
*/fidgets) list; says idle; file go; left=12 polls=1; stty min 0 time 1; printf '\033[?2004h'; draw ;; # writes for a while then
*/plain) draw; says idle ;;
*/redraws | */pauses) # its screen again when the size changes: for that it must not wait for a key. The second
	# does it once and slowly: its first row comes late, and the others later still
	polls=1; stty min 0 time 1; trap again=yes WINCH; printf '\033[?2004h'; draw; says idle ;;
*/works*) # it goes on writing while it reads its keys: each drawing has another row above the input
	polls=1; stty min 0 time 1; printf '\033[?2004h'; draw; says working ;;
*/busy | */later) printf '\033[?2004h'; draw; says working ;;
*/begins) printf '\033[?2004h'; draw; says idle; file go; says working; echo yes > begun ;;
*) printf '\033[?2004h'; draw; says idle ;;
esac
case "$PWD" in */later) file go; printf 'idle now: ' >> keys; says idle ;; esac
while piece=$(dd bs=4096 count=1 2>/dev/null | tee -a keys; echo x) && piece=${piece%x} && [ -n "$piece$polls" ]; do
	[ -n "$again" ] && redraw
	[ -n "$piece" ] || { case "$PWD" in */works*) draw ;; */spins) printf '\033]0;a title\007' ;;
		*/fidgets) case $left in 0) ;; 1) left=0; printf 'still now: ' >> keys ;; *) left=$((left - 1)); printf '\033]0;a title\007' ;; esac ;;
		esac; continue; }
	while case "$piece" in "$esc["[IO]*) ;; *) false ;; esac; do piece=${piece#???}; done # whether it is in front is no key
	[ -n "$piece" ] || continue
	case "$piece" in "$back"*) # each of them takes the last character back
		case "$PWD" in */deaf) continue ;; esac
		while [ "${piece#"$back"}" != "$piece" ]; do piece=${piece#"$back"}; line=${line%?}; done
		typed=$line ;;
	esac
	typed=$typed$piece
	case "$PWD" in */tabs) typed=$(printf '%s' "$typed" | tr '\t' '#' | sed 's/#/    /g') ;; esac # as Claude Code does it with a paste
	case "$typed" in *"$esc[200~"*"$esc[201~"*) ;; *"$esc"*) continue ;; esac
	line=$(printf '%s' "${typed%"$enter"}" | sed "s/$esc\[20[01]~//g")
	case "$typed" in *"$enter") [ -z "$above" ] && printf '%s\n' "${line% }" >> sent; typed= line= above= below=
		case "$PWD" in */queues) says working ;; */lags) continue ;; esac
		draw; continue ;; esac
	above=
	case "$PWD$line" in
	*/queues?*) [ -e sent ] && below='tab to queue message' ;;
	*/files?*) case "${line##* }" in @*) above=notes.txt ;; esac ;;
	*/always?* | */deaf?*) above=notes.txt ;;
	*/adds?* | */tabs?*) late=above ;; # a row of its own, which has nothing to do with the text and stays
	*/lags?*) case "$piece" in /*) continue ;; esac; late=above ;; # the same, and it draws Enter, and what begins with /, only at the next key
	*/joins?*) line="$line mine" ;; # as if the user had typed behind it
	*/begins?*) below='tab to queue message' ;;
	*/whole?*) file go ;;
	*/reports?*) says blocked ;;
	*/swaps?*) ask; continue ;;
	*/long*) printf '%s' "$line"; continue ;;
	*/slow?*) file go; draw; sleep 0.5; continue ;;
	*/turns?*) file go; draw; file ask; list; continue ;;
	esac
	draw
done
"#;

/// Writes what the test puts into the file "ask", in one piece, and keeps all that it reads. In a folder
/// whose name begins with "last" it says something and ends.
const ASKING_STAND_IN: &str = r#"#!/bin/sh
case "$1" in agents) echo '[]'; exit ;; --version) echo '2.1.317 (Claude Code)'; exit ;; auth) echo '{"loggedIn":true}'; exit ;; -p) exit ;; esac
case "$PWD" in */last*) printf 'last words of %s' "${PWD##*/}"; exit ;; esac
stty -icanon -echo min 0 time 1
while :; do
	dd bs=4096 count=1 2>/dev/null >> heard
	[ -e ask ] && mv ask asked && cat asked
done
"#;

/// Says at once what the name of its folder says, "busy" or "asks", or else that it is idle, and stays like that. It
/// waits without another program, except in a folder with the name "command": there it runs one in a shell, and that
/// one holds 64 MB. In one with the name "stays" it does not end when it is asked to, and in "sign-in" it ends at once.
/// It ends too when "end" is typed. Its arguments are in its folder, and so is the folder of its account.
const RESTING_STAND_IN: &str = r#"#!/bin/sh
case "$1" in agents) echo '[]'; exit ;; --version) echo '2.1.317 (Claude Code)'; exit ;; auth) echo '{"loggedIn":true}'; exit ;; -p) exit ;; app-server) exit ;; esac
echo "$*" > args
case "$0" in *codex) echo "$CODEX_HOME" > account ;; *) echo "$CLAUDE_CONFIG_DIR" > account ;; esac
case "$PWD" in */busy) status=busy ;; */asks) status=waiting ;; */sign-in) printf 'not signed in'; exit ;; *) status=idle ;; esac
case "$0" in
*codex) printf '\033]7501;state=%s:app=codex\033\\' "$status" ;;
*) echo "{\"pid\":$$,\"sessionId\":\"s$$\",\"cwd\":\"$PWD\",\"status\":\"$status\"}" > "$CLAUDE_CONFIG_DIR/sessions/$$.json" ;;
esac
case "$PWD" in
*/command) sh -c 'dd if=/dev/zero bs=67108864 count=1 2>/dev/null | sleep 120; true' & ;;
*/stays) trap '' TERM ;;
esac
while read -r word; do [ "$word" = end ] && exit; done
"#;

/// Which programs are started, and in which folders they look, is in the environment. That is one for
/// all tests of this program, so those that start something wait for each other.
static ALONE: Mutex<()> = Mutex::new(());

struct Place {
    base: PathBuf,
    _dir: tempfile::TempDir,
    _alone: MutexGuard<'static, ()>,
}

/// An empty home with stand-ins for the tools. The user's own tools must never start here: Codex is
/// found by its name, as the real one is, and the app asks the login shell for the PATH, so that is a
/// stand-in too.
fn place(claude: &str) -> Place {
    let alone = lock(&ALONE);
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().canonicalize().unwrap();
    for folder in ["config/sessions", "bin", "codex", "home"] {
        fs::create_dir_all(base.join(folder)).unwrap();
    }
    let path = format!("{}:/usr/bin:/bin", base.join("bin").display());
    // Its start-up files name other folders than this app was told. Those must not win. In a plain terminal
    // it runs the lines that are typed.
    let prompt = "while printf '$ ' && read -r line; do eval \"$line\"; done";
    let shell = format!("#!/bin/sh\nexport PATH='{path}' CLAUDE_CONFIG_DIR='{0}' CODEX_HOME='{0}'\n[ \"$*\" = -il ] && {{ {prompt}; exit; }}\nshift\nexec /bin/sh -c \"$@\"\n", base.join("wrong").display());
    for (name, text) in [("claude", claude), ("bin/codex", CODEX_STAND_IN), ("bin/zsh", &shell)] {
        fs::write(base.join(name), text).unwrap();
        std::process::Command::new("/bin/chmod").arg("+x").arg(base.join(name)).status().unwrap();
    }
    std::env::remove_var("BELLBOARD_OPEN");
    std::env::set_var("PATH", &path);
    for (name, value) in [("CLAUDE_CONFIG_DIR", "config"), ("BELLBOARD_CLAUDE", "claude"), ("BELLBOARD_DATA_DIR", "data"), ("CODEX_HOME", "codex"), ("HOME", "home"), ("SHELL", "bin/zsh")] {
        std::env::set_var(name, base.join(value));
    }
    Place { base, _dir: dir, _alone: alone }
}

fn call(window: &WebviewWindow<MockRuntime>, command: &str, body: Value) -> Result<Value, Value> {
    ask(window, command, body.into(), Default::default()).map(|body| body.deserialize().unwrap())
}

/// A call as the page makes it, also one with bytes as its body or as its answer. `headers`: what the page says about
/// such a body.
fn ask(window: &WebviewWindow<MockRuntime>, command: &str, body: tauri::ipc::InvokeBody, headers: tauri::http::HeaderMap) -> Result<InvokeResponseBody, Value> {
    let url = if cfg!(windows) { "http://tauri.localhost" } else { "tauri://localhost" };
    let request = InvokeRequest {
        cmd: command.into(),
        callback: tauri::ipc::CallbackFn(0),
        error: tauri::ipc::CallbackFn(1),
        url: url.parse().unwrap(),
        body,
        headers,
        invoke_key: INVOKE_KEY.into(),
    };
    get_ipc_response(window, request)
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
fn starts_without_its_window_only_when_it_is_told_to() {
    let shown = |word: Option<&str>| {
        let mut context = mock_context::<MockRuntime, _>(noop_assets());
        context.config_mut().app.windows = vec![Default::default()];
        hide_at_start(context.config_mut(), word.map(OsStr::new));
        context.config().app.windows[0].visible
    };
    assert!(!shown(Some("1")));
    for word in [None, Some(""), Some("0"), Some("true")] {
        assert!(shown(word), "{word:?}");
    }
}

/// Nothing is open, and these accounts have used this much of each of their limits.
fn uses(accounts: &[(&'static str, &str, bool, &[f64])]) -> Snapshot {
    let limit = |percent: &f64| Limit { models: String::new(), minutes: 300, percent: *percent, resets_at: None };
    let account = |(tool, name, chosen, limits): &(&'static str, &str, bool, &[f64])| {
        let usage = Usage { limits: limits.iter().map(limit).collect(), ..Usage::default() };
        AccountInfo { id: format!("{tool}@{name}"), tool, name: name.to_string(), chosen: *chosen, usage, ..AccountInfo::default() }
    };
    Snapshot {
        home: String::new(),
        folder: String::new(),
        groups: vec![],
        counts: Default::default(),
        settings: Settings { bar_usage: true, ..Settings::default() },
        tools: vec![],
        accounts: accounts.iter().map(account).collect(),
        rules: vec![],
        accounts_unread: false,
        events: vec![],
        source: bellboard_core::types::Source::Files,
        last_error: None,
    }
}

#[test]
fn the_use_of_every_account_stands_beside_the_icon() {
    let mut snapshot = uses(&[("claude", "", false, &[42.6, 91.0]), ("claude", "work", true, &[20.0]), ("codex", "", true, &[]), ("antigravity", "", true, &[3.0])]);
    assert_eq!(tray::title(2, &snapshot).unwrap(), "2  Claude 91%  Claude · work 20%  Antigravity 3%", "also one that new agents do not use");
    snapshot.settings.bar_usage = false;
    assert_eq!((tray::title(2, &snapshot), tray::title(0, &snapshot)), (Some("2".into()), None));
    let five = uses(&[("claude", "", true, &[5.0]), ("claude", "a", false, &[1.0]), ("claude", "b", false, &[60.0]), ("codex", "", true, &[7.0]), ("codex", "c", false, &[8.0])]);
    assert_eq!(tray::title(0, &five).unwrap(), "Claude 5%  Claude · b 60%  Codex 7%  Codex · c 8%", "room for four: the fullest, each in its usual place");
}

#[test]
fn the_menu_of_the_icon_leads_to_the_settings() {
    let lines = tray::lines(&Words { zh: false }, &[], &uses(&[("codex", "", true, &[7.0])]), None);
    let does = |id: &str, text: &str| tray::Line::Does(id.into(), text.into());
    assert_eq!(lines[lines.len() - 3..], [does("open", "Open Bellboard"), does("settings", "Settings…"), does("quit", "Quit Bellboard")]);
    assert!(lines.contains(&does("accounts", "Codex 5 h 7% used")), "{lines:?}");

    let app = mock_builder().build(mock_context(noop_assets())).unwrap();
    let (send, asked) = channel();
    app.listen_any("settings-asked", move |event| send.send(event.payload().to_string()).unwrap());
    for (id, section) in [("settings", "null"), ("accounts", "\"accounts\"")] {
        menu_chosen(app.handle(), id);
        assert_eq!(asked.recv_timeout(Duration::from_secs(5)).as_deref(), Ok(section), "{id}");
    }
}

#[test]
fn open_answer_and_stop() {
    let place = place(CLAUDE_STAND_IN);
    let base = &place.base;
    let (config, work) = (base.join("config"), base.join("my work"));
    fs::create_dir_all(&work).unwrap();
    let mut app = with_hub(mock_builder()).build(mock_context(noop_assets())).unwrap();
    start(&mut app).unwrap();
    let window = tauri::WebviewWindowBuilder::new(&app, "main", Default::default()).build().unwrap();
    let nothing_runs = || lock(&app.state::<Hub>().terminals).open.is_empty().then_some(());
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
    assert!(!base.join("wrong").exists(), "the usual account is the one that this app shows");
    assert_eq!(s["cwd"], json!(work), "it runs in the chosen folder");
    let answer = |ask: &str, choice: u8| call(&window, "answer", json!({ "key": "claude:s1", "ask": ask, "choice": choice }));
    until("it reads its keys", || config.join("args").exists().then_some(()));
    assert_eq!(answer("another", 2), Err(json!("gone")));
    assert_eq!(answer("t1", 3), Err(json!("gone")), "there are two choices");
    // The agent goes on and asks something else, and the board has not seen it yet.
    call(&window, "set_settings", json!({ "patch": { "refreshMs": 5000 } })).unwrap();
    std::thread::sleep(Duration::from_millis(400));
    let record = config.join("projects/any/s1.jsonl");
    let before = fs::read_to_string(&record).unwrap();
    let done = json!({ "type": "user", "message": { "content": [{ "type": "tool_result", "tool_use_id": "t1", "content": "ok" }] } });
    fs::write(&record, format!("{before}{done}\n{}", before.replace("t1", "t2"))).unwrap();
    assert_eq!(answer("t1", 2), Err(json!("gone")), "a key must not reach a question that nobody has read");
    assert_eq!(find("claude:s1").unwrap()["ask"]["id"], "t1", "the board was behind");
    fs::write(&record, before).unwrap();
    assert_eq!(answer("t1", 2), Ok(Value::Null));
    assert_eq!(until("the key arrives", || fs::read_to_string(config.join("key")).ok().filter(|k| !k.is_empty())), "2");
    assert_eq!(answer("t1", 1), Err(json!("gone")), "a second click must not answer the next question");
    let args = fs::read_to_string(config.join("args")).unwrap();
    let settings = args.strip_prefix("--settings ").and_then(|a| a.strip_suffix('\n')).expect("nothing else is added to the command");
    let settings: Value = serde_json::from_str(&fs::read_to_string(settings).unwrap()).unwrap();
    assert!(settings["hooks"]["PreToolUse"].is_array() && settings["statusLine"]["command"].as_str().unwrap().contains(" status-line "), "{settings}");

    assert!(may_quit(app.handle()), "without a page nobody can be asked, and the app must not be stuck");
    call(&window, "page_language", json!({ "zh": false })).unwrap();
    assert!(!may_quit(app.handle()), "an agent is running in this window");
    call(&window, "heard", json!({})).unwrap();
    let stop = |key: &str, remove: bool| call(&window, "stop", json!({ "key": key, "remove": remove, "force": false, "window": false }));
    assert_eq!(stop("claude:s1", true), Err(json!("changed")), "the user agreed to something else");
    assert!(nothing_runs().is_none());
    std::thread::sleep(PAGE_ANSWERS + Duration::from_millis(500));
    assert!(lock(&app.state::<Hub>().page).is_some(), "the page has answered, so it is left alone");
    stop("claude:s1", false).unwrap();
    until("the terminal is gone", nothing_runs);
    until("the session is off the board", || find("claude:s1").is_none().then_some(()));

    until("the stalled one is on the board", || find("claude:old"));
    stop("claude:old", false).unwrap();
    assert!(!config.join("rm").exists(), "stopping never removes");
    stop("claude:old", true).unwrap();
    assert_eq!(fs::read_to_string(config.join("rm")).unwrap().trim(), "ab12cd34");

    // Moving a session here ends the other program, so not when there is nothing to go on with.
    let mut outside = std::process::Command::new("/bin/sleep").arg("60").spawn().unwrap();
    let status = json!({ "pid": outside.id(), "sessionId": "s9", "cwd": work, "status": "idle" });
    fs::write(config.join("sessions").join(format!("{}.json", outside.id())), status.to_string()).unwrap();
    call(&window, "set_settings", json!({ "patch": { "refreshMs": 1000 } })).unwrap();
    until("the outside one is on the board", || find("claude:s9"));
    assert_eq!(open(json!({ "continue": { "key": "claude:s9", "shown": "" } })), Err(json!("cannotContinue")));
    assert!(outside.try_wait().unwrap().is_none(), "it is still running");
    outside.kill().unwrap();
    outside.wait().unwrap();

    // A tool that reports its state lights up at once, and a number goes to that question only.
    call(&window, "set_settings", json!({ "patch": { "refreshMs": 5000 } })).unwrap();
    assert_eq!(app.state::<Hub>().program("codex"), Some(base.join("bin/codex")), "never the real one");
    let id = open(json!({ "new": { "tool": "codex", "folder": work } })).unwrap();
    let codex = || {
        let state = call(&window, "get_state", json!({})).unwrap();
        let groups = state[0]["groups"].as_array().cloned().unwrap_or_default();
        groups.iter().flat_map(|g| g["sessions"].as_array().unwrap().clone()).find(|s| s["terminal"] == id)
    };
    let asks = until("Codex asks", || codex().filter(|s| s["status"] == "waiting"));
    assert_eq!((&asks["says"]["need"], &asks["says"]["state"]), (&json!("permission"), &json!("blocked")));
    let number = asks["says"]["number"].as_u64().unwrap();
    let pick = |number: u64, choice: u8| call(&window, "pick", json!({ "key": asks["key"], "number": number, "choice": choice }));
    assert_eq!(pick(number + 1, 1), Err(json!("gone")));
    assert_eq!(pick(number, 0), Err(json!("gone")));
    assert_eq!(pick(number, 2), Ok(Value::Null));
    assert_eq!(pick(number, 1), Err(json!("gone")), "a second click");
    until("it goes on", || codex().filter(|s| s["status"] == "busy"));
    assert_eq!(fs::read_to_string(base.join("codex/key")).unwrap(), "2");
    call(&window, "terminal_close", json!({ "id": id })).unwrap();
    until("Codex has ended", nothing_runs);

    // A conversation from before, once it is not open any more.
    fs::remove_file(config.join("args")).unwrap();
    let said = json!({ "type": "user", "cwd": work, "entrypoint": "cli", "message": { "content": "please" } });
    fs::write(config.join("projects/any/old-1.jsonl"), said.to_string()).unwrap();
    assert_eq!(open(json!({ "continue": { "key": "past:claude:old-1", "shown": "" } })), Err(json!("gone")), "only what was on the list");
    let past = call(&window, "past", json!({})).unwrap();
    let past = past.as_array().unwrap().iter().find(|p| p["key"] == "past:claude:old-1").expect("it is on the list");
    assert_eq!((&past["name"], &past["cwd"], &past["record"]), (&json!("please"), &json!(work), &Value::Null));
    assert_eq!(call(&window, "talk", json!({ "key": "past:claude:old-1" })).unwrap()[1][0]["text"], "please");
    let id = open(json!({ "continue": { "key": "past:claude:old-1", "shown": "" } })).unwrap();
    let args = until("it starts", || fs::read_to_string(config.join("args")).ok().filter(|a| a.ends_with('\n')));
    assert!(args.ends_with(" --resume old-1\n"), "{args}");
    call(&window, "terminal_close", json!({ "id": id })).unwrap();
    until("it has ended", nothing_runs);

    // Another account has a folder of its own, and this agent only looks there.
    let add = |tool: &str, name: &str| call(&window, "add_account", json!({ "tool": tool, "name": name }));
    assert_eq!(add("claude", "../x"), Err(json!("accountName")));
    assert_eq!(open(json!({ "new": { "tool": "claude", "folder": work, "account": "work" } })), Err(json!("noAccount")));
    assert_eq!(add("claude", "work"), Ok(json!("work")));
    let theirs = base.join("home/.claude-work");
    let id = open(json!({ "new": { "tool": "claude", "folder": work, "account": "work" } })).unwrap();
    let s = until("it is on the board", || find("claude@work:s1").filter(|s| s["terminal"] == id && s["ask"]["id"] == "t1"));
    assert_eq!(s["account"], "work");
    until("it reads its keys", || theirs.join("args").exists().then_some(()));
    assert_eq!(call(&window, "answer", json!({ "key": "claude@work:s1", "ask": "t1", "choice": 1 })), Ok(Value::Null));
    until("the key arrives", || fs::read_to_string(theirs.join("key")).ok().filter(|k| k == "1"));
    call(&window, "terminal_close", json!({ "id": id })).unwrap();
    until("it has ended", nothing_runs);
    let accounts = |id: &str| {
        let state = call(&window, "get_state", json!({})).unwrap();
        state[0]["accounts"].as_array().unwrap().iter().find(|a| a["id"] == id).cloned()
    };
    let one = until("the account is shown", || accounts("claude@work").filter(|a| a["signedIn"] == true));
    assert_eq!((&one["chosen"], &one["email"], &one["plan"]), (&json!(false), &json!("me@example.com"), &json!("max")));
    call(&window, "choose_account", json!({ "tool": "claude", "name": "work" })).unwrap();
    until("it is chosen", || accounts("claude@work").filter(|a| a["chosen"] == true));
    assert_eq!(accounts("claude").unwrap()["chosen"], false);

    // A conversation goes on with another account from the file where it began, and only by hand.
    fs::remove_file(theirs.join("args")).unwrap();
    let id = open(json!({ "continue": { "key": "past:claude:old-1", "account": "work", "shown": "" } })).unwrap();
    let args = until("it starts", || fs::read_to_string(theirs.join("args")).ok().filter(|a| a.ends_with('\n')));
    assert!(args.ends_with(&format!(" --resume {}\n", config.join("projects/any/old-1.jsonl").display())), "{args}");
    assert_eq!(open(json!({ "continue": { "key": "past:claude:old-1", "shown": "" } })), Err(json!("isOpen")), "two programs must not write one file");
    call(&window, "terminal_close", json!({ "id": id })).unwrap();
    until("it has ended", nothing_runs);
    call(&window, "choose_account", json!({ "tool": "claude", "name": "" })).unwrap();
    // It stays with that account until the user says something else.
    let old = || call(&window, "past", json!({})).unwrap().as_array().unwrap().iter().find(|p| p["key"] == "past:claude:old-1").unwrap()["account"].clone();
    assert_eq!(old(), "work");
    fs::remove_file(theirs.join("args")).unwrap();
    let id = until("it opens again", || open(json!({ "continue": { "key": "past:claude:old-1", "shown": "work" } })).map_err(|e| assert_eq!(e, json!("isOpen"))).ok());
    until("it starts with the same account", || fs::read_to_string(theirs.join("args")).ok().filter(|a| a.ends_with('\n')));
    call(&window, "terminal_close", json!({ "id": id })).unwrap();
    until("it has ended", nothing_runs);
    let id = until("it opens again", || open(json!({ "continue": { "key": "past:claude:old-1", "account": "", "shown": "work" } })).map_err(|e| assert_eq!(e, json!("isOpen"))).ok());
    call(&window, "terminal_close", json!({ "id": id })).unwrap();
    until("it has ended", nothing_runs);
    assert_eq!(old(), Value::Null, "it is back with the usual one");
    let hub = app.state::<Hub>();
    assert!(lock(&hub.usages).contains_key("claude@work"));
    fs::remove_dir_all(&theirs).unwrap();
    hub.find_accounts();
    let known = |id: &str| lock(&hub.usages).contains_key(id);
    assert_eq!((known("claude"), known("claude@work")), (true, false), "what was said about a folder goes with it");

    // The same one twice: the board does not know its id yet, and two programs must not write it.
    let day = base.join("codex/sessions/2026/12/20");
    fs::create_dir_all(&day).unwrap();
    let meta = json!({ "timestamp": "2026-12-20T10:00:00Z", "type": "session_meta", "payload": { "id": "old-2", "session_id": "old-2", "timestamp": "2026-12-20T10:00:00Z", "cwd": work, "source": "cli" } });
    let said = json!({ "type": "event_msg", "payload": { "type": "item_completed", "item": { "type": "UserMessage", "content": [{ "text": "hello" }] } } });
    fs::write(day.join("rollout-old-2.jsonl"), format!("{meta}\n{said}\n")).unwrap();
    call(&window, "past", json!({})).unwrap();
    let again = json!({ "continue": { "key": "past:codex:old-2", "shown": "" } });
    assert_eq!(open(json!({ "continue": { "key": "past:codex:old-2", "account": "work", "shown": "" } })), Err(json!("cannotContinue")), "only Claude Code has a way for that");
    let id = open(again.clone()).unwrap();
    assert_eq!(open(again.clone()), Err(json!("isOpen")));
    // It rings its bell only, so an answer from here has to end the call.
    let codex = || {
        let state = call(&window, "get_state", json!({})).unwrap();
        let groups = state[0]["groups"].as_array().cloned().unwrap_or_default();
        groups.iter().flat_map(|g| g["sessions"].as_array().unwrap().clone()).find(|s| s["terminal"] == id)
    };
    let rings = until("it rings", || codex().filter(|s| s["status"] == "waiting"));
    call(&window, "pick", json!({ "key": rings["key"], "number": rings["says"]["number"], "choice": 1 })).unwrap();
    until("the key arrives", || fs::read_to_string(base.join("codex/bell")).ok().filter(|k| k == "1"));
    until("it does not wait any more", || codex().filter(|s| s["status"] != "waiting"));
    call(&window, "terminal_close", json!({ "id": id })).unwrap();
    until("it has ended", nothing_runs);
    // The board needs a moment to see that it has ended, and says no until then.
    let id = until("it opens again", || open(again.clone()).map_err(|e| assert_eq!(e, json!("isOpen"))).ok());
    call(&window, "terminal_close", json!({ "id": id })).unwrap();
    until("it has ended", nothing_runs);

    // The phone: a word for the tool itself at the start, and its own command later.
    call(&window, "set_settings", json!({ "patch": { "refreshMs": 1000 } })).unwrap();
    fs::remove_file(config.join("args")).unwrap();
    open(json!({ "new": { "tool": "claude", "folder": work, "phone": true } })).unwrap();
    let args = until("it starts", || fs::read_to_string(config.join("args")).ok().filter(|a| a.ends_with('\n')));
    assert!(args.ends_with(" --remote-control\n"), "{args}");
    until("it is idle", || find("claude:s1").filter(|s| s["status"] == "idle" && s["terminal"].is_number()));
    let phone = |step: &str| call(&window, "to_phone", json!({ "key": "claude:s1", "step": step }));
    phone("type").unwrap();
    phone("enter").unwrap();
    assert_eq!(until("it is typed", || fs::read_to_string(config.join("phone")).ok().filter(|p| p.len() == 16)), "/remote-control\n");

    // A newer version is in the page and in the menu, and never ends agents that nobody was asked about.
    let newer = update::Newer { version: "9.9.9".into(), notes: "news".into(), percent: None };
    assert_eq!(call(&window, "get_newer", json!({})), Ok(Value::Null));
    assert_eq!(call(&window, "get_version", json!({})), Ok(json!(env!("CARGO_PKG_VERSION"))));
    *lock(&app.state::<Hub>().newer) = Some(newer);
    assert_eq!(call(&window, "get_newer", json!({})), Ok(json!({ "version": "9.9.9", "notes": "news", "percent": null })));
    assert_eq!(call(&window, "update_now", json!({ "end": false })), Err(json!("agentsRun")));
    assert!(nothing_runs().is_none());
    let others = update::Agreed { terminals: vec![99], line: 0 };
    assert_eq!(update::leave(app.handle(), &others), Err("agentsRun"), "this one was started after the user had agreed");
    assert_eq!(update::leave(app.handle(), &update::Agreed::to_all(&app.state::<Hub>())), Ok(()));
    assert_eq!(open(json!({ "new": { "tool": "claude", "folder": work } })), Err(json!("updating")), "it would end at once");
    update::stay(&hub);
    lock(&app.state::<Hub>().newer).as_mut().unwrap().percent = Some(40);
    assert_eq!(call(&window, "update_now", json!({ "end": true })), Ok(Value::Null), "a second click changes nothing");
    assert_eq!(call(&window, "get_newer", json!({})).unwrap()["percent"], 40);
    assert!(nothing_runs().is_none());

    // A page that has died hears nothing. It is loaded again, and until then nothing waits for it.
    assert!(!may_quit(app.handle()));
    until("the page is given up", || lock(&app.state::<Hub>().page).is_none().then_some(()));
    assert!(may_quit(app.handle()));
    until("nothing is sent to the page that is gone", || lock(&hub.terminals).open.values().all(|open| lock(&open.written).page.is_none()).then_some(()));

    // Closing the window. Without a page nobody could be asked, so it just closes.
    lock(&hub.terminals).open.values().for_each(|open| open.pty.close());
    until("all have ended", nothing_runs);
    assert!(close_asked(app.handle()));
    call(&window, "page_language", json!({ "zh": true })).unwrap();
    assert!(!close_asked(app.handle()), "the page asks first");
    call(&window, "set_settings", json!({ "patch": { "onClose": "quit" } })).unwrap();
    assert!(close_asked(app.handle()));
}

#[test]
fn terminals_are_the_apps_and_a_page_that_looks_sees_everything_once() {
    let place = place(COUNTING_STAND_IN);
    let new = |name: &str| {
        let folder = place.base.join(name);
        fs::create_dir_all(&folder).unwrap();
        json!({ "new": { "tool": "claude", "folder": folder } })
    };
    let view = |id: u32, name: &str| json!({ "id": id, "key": null, "tool": "claude", "folder": place.base.join(name), "cols": 100, "rows": 30 });
    let list = place.base.join("open.json");
    fs::write(&list, json!([{ "what": new("one") }, { "what": new("two"), "show": true }]).to_string()).unwrap();
    std::env::set_var("BELLBOARD_OPEN", &list);
    let mut app = with_hub(mock_builder()).build(mock_context(noop_assets())).unwrap();
    let heard = |event: &str| {
        let (send, heard) = channel();
        app.listen_any(event, move |event| drop(send.send(serde_json::from_str::<Value>(event.payload()).unwrap())));
        move || heard.recv_timeout(Duration::from_secs(20)).ok()
    };
    let (opened, went) = (heard("terminal-opened"), heard("go-to"));
    // The end of a terminal waits for this lock before it is told.
    let (send, held) = channel();
    let handle = app.handle().clone();
    app.listen_any("terminal-opened", move |_| send.send(handle.state::<Hub>().terminals.try_lock().is_err()).unwrap());
    start(&mut app).unwrap();
    let window = tauri::WebviewWindowBuilder::new(&app, "main", Default::default()).build().unwrap();
    let hub = app.state::<Hub>();
    let nothing_runs = || lock(&hub.terminals).open.is_empty().then_some(());

    // Asked for from outside: opened after the first look around, and one of them shown.
    assert_eq!((opened(), opened()), (Some(view(1, "one")), Some(view(2, "two"))));
    assert_eq!(call(&window, "terminals", json!({})), Ok(json!([view(1, "one"), view(2, "two")])));
    call(&window, "page_language", json!({ "zh": false })).unwrap();
    let shown = went().expect("the page is told to show it");
    let latest = lock(&hub.latest).0.clone().unwrap();
    let on_board = latest.groups.iter().flat_map(|g| &g.sessions).find(|s| shown == json!(s.key)).expect("it is on the board");
    assert_eq!(on_board.terminal, Some(2));

    // Opened by the app: nobody looks, and everything is kept.
    let written = |id: u32| lock(&lock(&hub.terminals).open[&id].written).scroll.copy();
    let open_one = |name: &str| open(app.handle(), serde_json::from_value(new(name)).unwrap(), 100, 30, None, By::User, &|_| Ok(()));
    let id = open_one("three").unwrap();
    assert_eq!(opened(), Some(view(id, "three")));
    let text = |seen: &Mutex<Vec<Vec<u8>>>| String::from_utf8(lock(seen).concat()).unwrap();
    let attach = |id: u32, output| terminal_attach(app.handle().clone(), app.state(), id, output);
    let say = |id: u32, word: &str| call(&window, "terminal_type", json!({ "id": id, "text": format!("{word}\n") })).unwrap();
    let counted: String = (1..=200).map(|i| format!("<{i}>\r\n")).collect();
    until("it has begun to count", || (written(id).len() > 50).then_some(()));
    let (output, first) = page();
    assert_eq!(attach(id, output), Ok(()));
    let there = lock(&first)[0].len();
    assert!(there > 50 && there < counted.len(), "in the middle of it: {there}");
    until("it has counted to the end", || (text(&first).len() >= counted.len()).then_some(()));
    assert_eq!(text(&first), counted, "nothing twice and nothing lost");

    call(&window, "terminal_detach", json!({ "id": id })).unwrap();
    say(id, "unseen");
    until("it is kept", || written(id).ends_with(b"<unseen>\r\n").then_some(()));
    assert_eq!(text(&first), counted, "nobody looks");
    let (output, second) = page();
    attach(id, output).unwrap();
    assert_eq!(text(&second), format!("{counted}<unseen>\r\n"), "all of it, at once");
    say(id, "seen");
    until("it goes on", || text(&second).ends_with("<seen>\r\n").then_some(()));
    assert_eq!((text(&second), text(&first)), (format!("{counted}<unseen>\r\n<seen>\r\n"), counted));
    assert_eq!(call(&window, "terminal_attach", json!({ "id": 99, "output": "__CHANNEL__:7" })), Err(json!("gone")));

    // More than is kept: the tool is made to draw its screen again, and the size stays what it was.
    let id = open_one("flood").unwrap();
    assert_eq!(opened(), Some(view(id, "flood")));
    until("it has written a lot", || written(id).ends_with(b"flooded\r\n").then_some(()));
    let (output, seen) = page();
    let sized = || lock(&lock(&hub.terminals).open[&id].written).sized.is_some();
    assert!(!sized());
    attach(id, output).unwrap();
    until("it draws again", || text(&seen).ends_with("size 30 100\r\n").then_some(()));
    assert!(sized(), "what a tool draws for that is not compared with what was there");
    call(&window, "terminal_size", json!({ "id": id, "cols": 90, "rows": 20 })).unwrap();
    until("it has its new size", || text(&seen).ends_with("size 20 90\r\n").then_some(()));
    let views = call(&window, "terminals", json!({})).unwrap();
    assert_eq!((&views[3]["cols"], &views[3]["rows"]), (&json!(90), &json!(20)));
    let shows = lock(&hub.terminals).open[&id].shows();
    assert_eq!((shows.len(), shows[18].as_str()), (20, "size 20 90"), "the app's own picture of it has that size too");

    // The page that asks for one gets its output from the start, and needs no news of it.
    call(&window, "open_here", json!({ "what": new("four"), "cols": 90, "rows": 30, "output": "__CHANNEL__:7" })).unwrap();
    assert_eq!(open_one("five"), Ok(6));
    assert_eq!(opened(), Some(view(6, "five")), "not the one before it");
    assert_eq!(held.try_iter().collect::<Vec<_>>(), [true; 5], "its end cannot be told first");
    assert!(lock(&lock(&hub.terminals).open[&5].written).page.is_some());
    lock(&hub.terminals).open.values().for_each(|open| open.pty.close());
    until("all have ended", nothing_runs);
}

/// The app, and its window without a page.
fn started() -> (App<MockRuntime>, WebviewWindow<MockRuntime>) {
    let mut app = with_hub(mock_builder()).build(mock_context(noop_assets())).unwrap();
    start(&mut app).unwrap();
    let window = tauri::WebviewWindowBuilder::new(&app, "main", Default::default()).build().unwrap();
    (app, window)
}

/// The app with two tools that one can type to.
fn typing() -> (Place, App<MockRuntime>, WebviewWindow<MockRuntime>) {
    let place = place(TYPING_STAND_IN);
    fs::write(place.base.join("bin/codex"), TYPING_STAND_IN).unwrap();
    let (app, window) = started();
    (place, app, window)
}

/// The computer that runs this can have any of the other tools, so nothing is said about where those are.
#[test]
fn a_tool_that_is_found_says_where_it_is_and_what_can_be_done_with_it() {
    let place = place(CLAUDE_STAND_IN);
    let (app, _window) = started();
    let hub = app.state::<Hub>();
    let path = |id: &str| installed(&hub).into_iter().find(|t| t.id == id).unwrap().path;
    let file = |name: &str| Some(place.base.join(name).to_str().unwrap().to_string());
    assert!(path(CLAUDE) == file("claude") && path(CODEX) == file("bin/codex"), "the stand-ins");
    let tools = installed(&hub);
    for tool in &tools {
        assert_eq!(tool.path.is_some(), tool.installed && tool.id != SHELL, "{}", tool.id);
    }
    let with = |has: fn(&ToolInfo) -> bool| tools.iter().filter(|t| has(t)).map(|t| t.id).collect::<Vec<_>>();
    assert_eq!((with(|t| t.full), with(|t| t.phone), with(|t| t.accounts)), (vec![CLAUDE, CODEX, ANTIGRAVITY], vec![CLAUDE, ANTIGRAVITY], vec![CLAUDE, CODEX, "grok", "qwen", "kimi", "openclaw"]));
    assert_eq!((with(|t| t.shares), with(|t| t.changes.is_some())), (vec![CLAUDE, CODEX, "grok", "qwen", "kimi"], vec!["copilot", "opencode", "amp"]));
    assert_eq!(with(|t| t.remote.is_some()), [CLAUDE, ANTIGRAVITY, "copilot"]);

    // One that is installed while the app runs is there at the next look.
    fs::write(place.base.join("bin/crush"), "").unwrap();
    assert!(path("crush") == file("bin/crush"));
}

/// The page shows what the first look brings until something else changes. The search for the tools has a
/// long way here, so whoever does not wait for it is first.
#[test]
fn the_first_look_at_the_board_knows_the_tools() {
    let place = place(COUNTING_STAND_IN);
    let nowhere: String = (0..1000).map(|i| format!("{}/nowhere/{i}:", place.base.display())).collect();
    std::env::set_var("PATH", nowhere + &std::env::var("PATH").unwrap());
    let mut app = with_hub(mock_builder()).build(mock_context(noop_assets())).unwrap();
    let (send, looks) = channel();
    app.listen_any("state", move |event| {
        let _ = send.send(serde_json::from_str::<Value>(event.payload()).unwrap());
    });
    start(&mut app).unwrap();
    let first = looks.recv_timeout(Duration::from_secs(60)).unwrap();
    let found: Vec<_> = first["tools"].as_array().unwrap().iter().map(|t| (t["id"].as_str().unwrap(), &t["installed"])).collect();
    assert_eq!(found.len(), TOOLS.len() + 1, "{found:?}");
    assert!(found.contains(&(CLAUDE, &json!(true))) && found.contains(&(CODEX, &json!(true))), "{found:?}");
}

/// A search for the tools that does not end until the sender is dropped, as with a folder in PATH that does not
/// answer. After two minutes it ends by itself, so that whoever waits for it makes the test fail and not hang.
fn held() -> (Sender<()>, impl Fn(&Hub) -> Vec<ToolInfo> + Send + 'static) {
    let (go, held) = channel();
    (go, move |hub: &Hub| {
        let _ = held.recv_timeout(Duration::from_secs(120));
        installed(hub)
    })
}

#[test]
fn the_window_does_not_wait_for_the_search_for_the_tools() {
    let _place = place(COUNTING_STAND_IN);
    let mut app = with_hub(mock_builder()).build(mock_context(noop_assets())).unwrap();
    let (go, search) = held();
    start_with(&mut app, search, Default::default()).unwrap();
    let hub = app.state::<Hub>();
    let found = || lock(&hub.tools).iter().any(|t| t.id == CODEX && t.installed);
    assert!(!found(), "the start is over, and the search goes on");
    drop(go);
    until("they are found", || found().then_some(()));
}

/// Nor does the board wait for ever. A plain terminal needs no search, so that one can be opened meanwhile.
#[test]
fn the_board_goes_on_without_the_tools_when_the_search_does_not_end() {
    let place = place(COUNTING_STAND_IN);
    let mut app = with_hub(mock_builder()).build(mock_context(noop_assets())).unwrap();
    let (send, looks) = channel();
    app.listen_any("state", move |event| {
        let _ = send.send(serde_json::from_str::<Value>(event.payload()).unwrap());
    });
    // What the board shows once this holds: the ids of the tools that it knows, and whether each is installed.
    let shows = |why: &str, holds: &dyn Fn(&Value) -> bool| loop {
        let look = looks.recv_timeout(Duration::from_secs(30)).expect(why);
        if holds(&look) {
            break look["tools"].as_array().unwrap().iter().map(|t| (t["id"].as_str().unwrap().to_string(), t["installed"] == true)).collect::<Vec<_>>();
        }
    };
    let only_a_terminal = [(SHELL.to_string(), true)];
    let (go, search) = held();
    let began = Instant::now();
    start_with(&mut app, search, Default::default()).unwrap();
    assert_eq!(shows("the first look comes, though the search goes on", &|_| true), only_a_terminal);
    assert!(began.elapsed() >= Duration::from_secs(2), "it waits for them first: {:?}", began.elapsed());

    let window = tauri::WebviewWindowBuilder::new(&app, "main", Default::default()).build().unwrap();
    let what = json!({ "shell": { "folder": place.base } });
    assert_eq!(call(&window, "open_here", json!({ "what": what, "cols": 90, "rows": 30, "output": "__CHANNEL__:7" })), Ok(json!(1)));
    // Its own row, and not how many are open: the board shows every agent of the computer that runs this.
    let has_it = |look: &Value| look["groups"].as_array().unwrap().iter().flat_map(|g| g["sessions"].as_array().unwrap()).any(|s| s["key"] == "shell:1");
    assert_eq!(shows("the board looks again", &has_it), only_a_terminal);

    drop(go);
    let found = shows("the page hears of the tools once they are found", &|look| look["tools"].as_array().unwrap().len() > 1);
    assert!([CLAUDE, CODEX, SHELL].iter().all(|id| found.contains(&(id.to_string(), true))), "{found:?}");
    let hub = app.state::<Hub>();
    lock(&hub.terminals).open.values().for_each(|open| open.pty.close());
    until("it has ended", || lock(&hub.terminals).open.is_empty().then_some(()));
}

#[test]
fn a_new_agent_is_on_the_phone_when_the_request_says_so_or_else_the_setting() {
    let place = place(CLAUDE_STAND_IN);
    let base = &place.base;
    let (app, window) = started();
    let nothing_runs = || lock(&app.state::<Hub>().terminals).open.is_empty().then_some(());
    // What the tool was started with. `config` is the folder where it writes that down.
    let args = |tool: &str, config: &str, phone: Option<bool>| {
        let mut new = json!({ "tool": tool, "folder": base });
        if let Some(phone) = phone {
            new["phone"] = json!(phone);
        }
        let file = base.join(config).join("args");
        let _ = fs::remove_file(&file);
        let id = call(&window, "open_here", json!({ "what": { "new": new }, "cols": 90, "rows": 30, "output": "__CHANNEL__:7" })).unwrap();
        let args = until("it starts", || fs::read_to_string(&file).ok().filter(|args| args.ends_with('\n')));
        call(&window, "terminal_close", json!({ "id": id })).unwrap();
        until("it has ended", nothing_runs);
        args
    };
    let claude = || [None, Some(false), Some(true)].map(|phone| args(CLAUDE, "config", phone).contains("--remote-control"));
    let set = |on: bool| call(&window, "set_settings", json!({ "patch": { "phoneNew": on } })).unwrap();
    assert_eq!(claude(), [false, false, true], "off at first");
    assert_eq!(set(true)["phoneNew"], true);
    assert_eq!(claude(), [true, false, true]);
    assert_eq!([None, Some(true)].map(|phone| args(CODEX, "codex", phone)), ["\n", "\n"], "Codex has no such word");
    set(false);
    assert!(!args(CLAUDE, "config", None).contains("--remote-control"));
}

/// The page says only which subagent. Which file that is, and of which session, is looked up here.
#[test]
fn the_conversation_of_a_subagent_is_read_from_its_own_file() {
    let place = place(COUNTING_STAND_IN);
    let (config, work) = (place.base.join("config"), place.base.join("work"));
    let project = config.join("projects/any");
    fs::create_dir_all(project.join("s1/subagents/workflows/run1")).unwrap();
    // As Claude Code writes them: in the file of a subagent every line has this mark.
    let line = |who: &str, text: &str, beside: bool| format!("{}\n", json!({ "type": who, "isSidechain": beside, "message": { "content": [{ "type": "text", "text": text }] } }));
    fs::write(project.join("s1.jsonl"), line("user", "the session's own", false)).unwrap();
    fs::write(project.join("s2.jsonl"), line("user", "another session", false)).unwrap();
    let abc = project.join("s1/subagents/agent-abc.jsonl");
    fs::write(&abc, line("user", "look for it", true) + &line("assistant", "Found it.", true)).unwrap();
    fs::write(project.join("s1/subagents/workflows/run1/agent-w1.jsonl"), line("assistant", "Checked.", true)).unwrap();
    // Any program that runs is enough for a session to be on the board.
    let mut program = std::process::Command::new("/bin/sleep").arg("60").spawn().unwrap();
    let status = json!({ "pid": program.id(), "sessionId": "s1", "cwd": work, "status": "busy" });
    fs::write(config.join("sessions").join(format!("{}.json", program.id())), status.to_string()).unwrap();

    let (app, window) = started();
    let hub = app.state::<Hub>();
    until("it is on the board with its subagents", || hub.session("claude:s1").filter(|s| s.subagent_total == 2));
    let talk = |seen: &Value, sub: Value| call(&window, "talk", json!({ "key": "claude:s1", "seen": seen, "sub": sub })).unwrap();
    let texts = |answer: &Value| answer[1].as_array().unwrap().iter().map(|turn| turn["text"].as_str().unwrap().to_string()).collect::<Vec<_>>();
    let first = talk(&Value::Null, json!("abc"));
    assert_eq!(texts(&first), ["look for it", "Found it."]);
    assert_eq!(talk(&first[0], json!("abc")), Value::Null, "nothing was added");
    let more = fs::read_to_string(&abc).unwrap() + &line("assistant", "And one more.", true);
    fs::write(&abc, more).unwrap();
    assert_eq!(texts(&talk(&first[0], json!("abc"))), ["look for it", "Found it.", "And one more."]);
    assert_eq!(texts(&talk(&Value::Null, json!("run1/w1"))), ["Checked."], "one of a workflow, with its run as on the list");
    assert_eq!(texts(&talk(&Value::Null, Value::Null)), ["the session's own"]);
    for id in ["none", "", "../../s2", "w1", "run2/w1", "run1/../run1/w1"] {
        assert_eq!(talk(&Value::Null, json!(id)), Value::Null, "{id:?}");
    }

    // Codex keeps them among its other records, so there the list knows the file.
    let mut codex = hub.session("claude:s1").unwrap();
    codex.tool = CODEX;
    codex.subagents[0] = Subagent { id: "c1".into(), record: Some("/w/c1.jsonl".into()), ..codex.subagents[0].clone() };
    assert_eq!(record_for(&codex, Some("c1")), Some("/w/c1.jsonl".into()));
    assert_eq!((record_for(&codex, Some("abc")), record_for(&codex, None)), (None, codex.record.clone()));
    program.kill().unwrap();
    program.wait().unwrap();
}

type Pieces = Arc<Mutex<Vec<Vec<u8>>>>;

/// A page that looks at a terminal, and the pieces that it has got.
fn page() -> (Channel<InvokeResponseBody>, Pieces) {
    let seen = Pieces::default();
    let pieces = seen.clone();
    let output = Channel::new(move |body| {
        let InvokeResponseBody::Raw(bytes) = body else { panic!("not bytes") };
        lock(&pieces).push(bytes);
        Ok(())
    });
    (output, seen)
}

/// What a tool asks its terminal is answered by the page while it shows the terminal, and else by the app.
/// Each question gets one answer: the tool would take a second one for keys.
#[test]
fn the_app_answers_a_terminal_while_no_page_looks() {
    let place = place(ASKING_STAND_IN);
    let (app, window) = started();
    let hub = app.state::<Hub>();
    let agent = Agent::new(&window, &place, "claude", "asks", None);
    // One piece after another: the tool takes the next one once the test has seen the last.
    let write = |text: &str| {
        fs::write(agent.folder.join("next"), text).unwrap();
        fs::rename(agent.folder.join("next"), agent.folder.join("ask")).unwrap();
        until("it is written", || lock(&lock(&hub.terminals).open[&agent.id].written).scroll.copy().ends_with(text.as_bytes()).then_some(()));
    };
    let mut heard = String::new();
    let mut hears = |more: &str, why: &str| {
        heard += more;
        until(why, || (agent.file("heard").len() >= heard.len()).then_some(()));
        std::thread::sleep(Duration::from_millis(300)); // for a second answer, if there is one
        assert_eq!(agent.file("heard"), heard, "{why}");
    };
    let attach = |output| terminal_attach(app.handle().clone(), app.state(), agent.id, output);

    write("\x1b[2J\x1b[7;5Hhello\x1b[6n");
    hears("\x1b[7;10R", "the place after the move that came in the same piece");
    write("\x1b[3;3H\x1b[6n\x1b[9;9H一\x1b[6n\x1b[20;20H");
    hears("\x1b[3;3R\x1b[9;11R", "each at the place where the cursor stood then");
    write("\x1b[c\x1b[>c\x1b]10;?\x07\x1b]11;?\x1b\\\x1b[?1004h");
    hears("\x1b[?1;2c\x1b[>0;276;0c\x1b]10;rgb:f2f2/f2f2/f7f7\x1b\\\x1b]11;rgb:1c1c/1c1c/1e1e\x1b\\\x1b[O", "all the others");
    write("\x1b[5;5H\x1b[");
    hears("", "that is only half of a question");
    write("6n");
    hears("\x1b[5;5R", "the rest of it");

    let (output, seen) = page();
    attach(output).unwrap();
    write("\x1b[6n\x1b[c\x1b[?1004h");
    write("\x1b[");
    hears("", "the page answers, and there is none here that does");
    let pieces = lock(&seen).len();
    assert!(lock(&seen)[1..].concat() == b"\x1b[6n\x1b[c\x1b[?1004h\x1b[");
    assert_eq!(call(&window, "terminal_detach", json!({ "id": agent.id })), Ok(json!(pieces)), "how many it has to wait for");
    write("6n");
    hears("\x1b[5;5R", "the page has only half of this one");
    write("\x1b[2;2H\x1b[6n");
    hears("\x1b[2;2R", "the app again");
    assert_eq!(lock(&seen).len(), pieces);

    // The page gets the end of this one, and the whole of it with what was there before.
    write("\x1b[4;4H\x1b[");
    let (output, seen) = page();
    attach(output).unwrap();
    write("6n");
    hears("", "this one is for the page");
    assert!(lock(&seen).concat().ends_with(b"\x1b[4;4H\x1b[6n"));
    assert!(hub.with_terminal(agent.id, |open| open.size) == Ok((100, 30)));
    lock(&hub.terminals).open.values().for_each(|open| open.pty.close());
    until("all have ended", || lock(&hub.terminals).open.is_empty().then_some(()));
}

#[test]
fn the_last_words_of_a_terminal_are_kept() {
    let place = place(ASKING_STAND_IN);
    let (app, window) = started();
    let hub = app.state::<Hub>();
    let end = |name: &str| {
        let agent = Agent::new(&window, &place, "claude", name, None);
        until("it has ended", || (!lock(&hub.terminals).open.contains_key(&agent.id)).then_some(()));
        agent.id
    };
    let words = |id: u32| {
        let (output, seen) = page();
        terminal_attach(app.handle().clone(), app.state(), id, output)?;
        let pieces = lock(&seen).clone();
        assert_eq!(pieces.len(), 1);
        Ok::<_, &str>(String::from_utf8(pieces.concat()).unwrap())
    };
    let first = end("last-0");
    assert_eq!(words(first).as_deref(), Ok("last words of last-0"));
    assert_eq!(words(first).as_deref(), Ok("last words of last-0"), "a page that is loaded again gets them too");
    assert_eq!(call(&window, "terminals", json!({})), Ok(json!([])), "it is no terminal any more");
    assert_eq!(call(&window, "terminal_detach", json!({ "id": first })), Ok(json!(1)), "the page can leave it");
    assert_eq!(call(&window, "terminal_detach", json!({ "id": first })), Ok(json!(0)));
    call(&window, "terminal_close", json!({ "id": first })).unwrap();
    assert_eq!(words(first), Err("gone"), "nobody wants them any more");

    let ids: Vec<u32> = (1..=9).map(|n| end(&format!("last-{n}"))).collect();
    assert_eq!(words(ids[0]), Err("gone"), "the ninth has pushed it out");
    for (n, id) in ids.iter().enumerate().skip(1) {
        assert_eq!(words(*id), Ok(format!("last words of last-{}", n + 1)));
    }
    let kept = lock(&hub.terminals).ended.iter().map(|(id, written)| (*id, lock(written).screen.rows())).collect::<Vec<_>>();
    assert_eq!(kept.iter().map(|(id, _)| *id).collect::<Vec<_>>(), ids[1..]);
    assert_eq!((kept[7].1.len(), kept[7].1[0].as_str()), (30, "last words of last-9"), "its picture too, in the size that it had");
}

/// The user's shell, which writes numbered lines as fast as it can, as many as the name of its folder says. Then
/// it says its last word, a moment later, and ends when it is told to. Its lines stay as they are: a terminal of
/// macOS that is full ends some of them twice.
const FLOODING_SHELL: &str = r#"#!/bin/sh
[ "$*" = -il ] || { shift; exec /bin/sh -c "$@"; }
stty -opost
trap 'echo yes > stopped' INT
awk -v last="${PWD##*/}" 'BEGIN { while (++i <= last) printf "%015d\n", i }'
sleep 0.2
printf 'the last word'
echo yes > written
while [ ! -e end ]; do sleep 0.05; done
"#;
/// 6 MiB of them.
const FLOOD: usize = (6 << 20) / LINE;
const LINE: usize = 16;
/// What the page may have got while the reader waits, as `counted` does: one piece more than `AHEAD_MOST`.
const HELD: std::ops::Range<usize> = AHEAD_MOST + 1..AHEAD_MOST + (256 << 10);
/// Less than `BEHIND_LONGEST` after the last word of the page: a reader that is not told goes on only then.
const AT_ONCE: Duration = Duration::from_secs(2);

/// A plain terminal with that shell, and the page that shows it. The page says how much it has drawn only
/// when the test does.
struct Flood<'a> {
    window: &'a WebviewWindow<MockRuntime>,
    id: u32,
    folder: PathBuf,
    seen: Pieces,
}

impl<'a> Flood<'a> {
    /// `end`: the shell ends by itself after its last word.
    fn new(window: &'a WebviewWindow<MockRuntime>, place: &Place, lines: usize, end: bool) -> Self {
        Flood::with(window, place, FLOODING_SHELL, lines, end)
    }
    fn with(window: &'a WebviewWindow<MockRuntime>, place: &Place, shell: &str, lines: usize, end: bool) -> Self {
        fs::write(place.base.join("bin/zsh"), shell).unwrap();
        let folder = place.base.join("work").join(lines.to_string());
        fs::create_dir_all(&folder).unwrap();
        if end {
            fs::write(folder.join("end"), "").unwrap();
        }
        let (output, seen) = page();
        let what = serde_json::from_value(json!({ "shell": { "folder": folder } })).unwrap();
        let id = open(window.app_handle(), what, 100, 30, Some(output), By::User, &|_| Ok(())).unwrap();
        Flood { window, id, folder, seen }
    }
    fn attach(&self) -> Pieces {
        let (output, seen) = page();
        terminal_attach(self.window.app_handle().clone(), self.window.state(), self.id, output).unwrap();
        seen
    }
    /// Until the reader waits for the page. Returns how much the page has got.
    fn is_held(&self) -> usize {
        self.is_held_after(0)
    }
    /// The same, when the page has drawn so much.
    fn is_held_after(&self, drawn: usize) -> usize {
        until("the page has got more than it may", || (counted(&self.seen) > drawn + AHEAD_MOST).then_some(()));
        counted(&self.seen)
    }
    /// What the page has drawn, as `counted` does.
    fn drawn(&self, drawn: u64) {
        call(self.window, "terminal_drawn", json!({ "id": self.id, "drawn": drawn })).unwrap();
    }
    /// The page goes on, in the steps of the real one, until it has drawn all that the shell writes.
    fn draws_all(&self) {
        let (mut drawn, until) = (0, Instant::now() + Duration::from_secs(30));
        while !self.has("written") || drawn < counted(&self.seen) {
            assert!(Instant::now() < until, "it has drawn {drawn} of {}", counted(&self.seen));
            let ahead = counted(&self.seen) - drawn;
            assert!(ahead < HELD.end, "never too much: {ahead}");
            drawn += ahead.min(128 << 10);
            self.drawn(drawn as u64);
            std::thread::sleep(Duration::from_millis(1));
        }
    }
    fn has(&self, name: &str) -> bool {
        self.folder.join(name).exists()
    }
    /// Without a page that it waits for, its shell gets to its last word.
    fn runs_on(&self) {
        until("it has written everything", || self.has("written").then_some(()));
    }
    fn written(&self) -> Arc<Mutex<Written>> {
        lock(&self.window.state::<Hub>().terminals).written(self.id).unwrap().clone()
    }
    fn close(&self) {
        call(self.window, "terminal_close", json!({ "id": self.id })).unwrap();
        self.has_ended();
    }
    fn has_ended(&self) {
        let hub = self.window.state::<Hub>();
        until("it has ended", || lock(&hub.terminals).open.is_empty().then_some(()));
    }
}

/// How much a page has got, as the app counts it, and as the real page counts what it has drawn: each piece is its
/// bytes and 256 more.
fn counted(seen: &Pieces) -> usize {
    lock(seen).iter().map(|piece| piece.len() + 256).sum()
}

/// All that this shell writes.
fn flooded(lines: usize) -> Vec<u8> {
    ((1..=lines).map(|i| format!("{i:015}\n")).collect::<String>() + "the last word").into_bytes()
}

/// Every program can write faster than a page draws. It is held back then by its own terminal, and nothing is
/// lost, comes twice or in another order.
#[test]
fn a_program_writes_no_faster_than_the_page_draws() {
    let place = place(COUNTING_STAND_IN);
    let (_app, window) = started();
    let flood = Flood::new(&window, &place, FLOOD, false);
    let held = flood.is_held();
    std::thread::sleep(Duration::from_secs(1));
    assert_eq!(counted(&flood.seen), held, "it waits");
    assert!(HELD.contains(&held), "{held}");
    assert!(!flood.has("written"), "and so does the shell");
    let asked = Instant::now();
    assert_eq!(call(&window, "terminals", json!({})).unwrap()[0]["id"], flood.id);
    call(&window, "terminal_size", json!({ "id": flood.id, "cols": 90, "rows": 20 })).unwrap();
    assert!(asked.elapsed() < Duration::from_secs(1), "nothing else waits: {:?}", asked.elapsed());

    // A page that is slow and still says something is not given up. This takes longer than `BEHIND_LONGEST`.
    for drawn in 1..=3 {
        flood.drawn(drawn);
        std::thread::sleep(Duration::from_secs(1));
    }
    assert_eq!(counted(&flood.seen), held, "it still waits");
    assert!(lock(&flood.written()).page.is_some());

    flood.draws_all();
    let (all, seen) = (flooded(FLOOD), lock(&flood.seen).concat());
    assert!(seen == all, "nothing lost, nothing twice, all in order: {} of {}", seen.len(), all.len());
    assert!(all.ends_with(&lock(&flood.written()).scroll.copy()));
    flood.close();
}

/// Each line is a piece of its own, as far as the terminal allows: it gives two in one where the reader is slower.
#[test]
fn a_program_that_writes_short_lines_is_held_back_long_before_its_first_mib() {
    let place = place(COUNTING_STAND_IN);
    let (_app, window) = started();
    let shell = FLOODING_SHELL.replace(r#"printf "%015d\n", i"#, "{ print i; fflush() }");
    assert_ne!(shell, FLOODING_SHELL);
    let lines = 200_000; // more than a MiB, so that something waits however they come
    let flood = Flood::with(&window, &place, &shell, lines, false);
    let held = flood.is_held();
    std::thread::sleep(Duration::from_secs(1));
    let pieces = lock(&flood.seen).len();
    let bytes = lock(&flood.seen).concat().len();
    assert_eq!(counted(&flood.seen), held, "it waits");
    assert!(HELD.contains(&held), "{held}");
    assert!(pieces <= AHEAD_MOST / 256 + 1 && bytes < AHEAD_MOST, "{pieces} pieces, {bytes} bytes");
    flood.draws_all();
    let all = (1..=lines).map(|i| format!("{i}\n")).collect::<String>() + "the last word";
    assert!(lock(&flood.seen).concat() == all.as_bytes(), "nothing lost, nothing twice, all in order");
    flood.close();
}

#[test]
fn a_page_that_says_nothing_is_given_up() {
    let place = place(COUNTING_STAND_IN);
    let (app, window) = started();
    let (send, behind) = channel();
    app.listen_any("terminal-behind", move |event| send.send(serde_json::from_str::<u32>(event.payload()).unwrap()).unwrap());
    let flood = Flood::new(&window, &place, FLOOD, false);
    let held = flood.is_held();
    let since = Instant::now();
    assert_eq!(behind.recv_timeout(Duration::from_secs(20)), Ok(flood.id), "the page hears of it");
    assert!(since.elapsed() > BEHIND_LONGEST / 2, "not at once: {:?}", since.elapsed());
    assert!(lock(&flood.written()).page.is_none());
    flood.runs_on();
    assert_eq!(counted(&flood.seen), held, "nothing more comes to the old page");
    flood.drawn(held as u64);
    assert!(lock(&flood.written()).page.is_none(), "too late");
    let seen = flood.attach();
    assert!(flooded(FLOOD).ends_with(&lock(&seen).concat()), "a new one gets what was written last");
    assert!(behind.try_recv().is_err(), "it was told once");
    flood.close();
}

#[test]
fn a_program_does_not_wait_for_a_page_that_has_left() {
    let place = place(COUNTING_STAND_IN);
    let (_app, window) = started();
    let flood = Flood::new(&window, &place, FLOOD, false);
    let held = flood.is_held();
    let kept = || lock(&flood.written()).scroll.copy();
    flood.drawn(1);
    let (before, left) = (kept(), Instant::now());
    call(&window, "terminal_detach", json!({ "id": flood.id })).unwrap();
    until("its reader goes on", || (kept() != before).then_some(()));
    assert!(left.elapsed() < AT_ONCE, "{:?}", left.elapsed());
    flood.runs_on();
    assert_eq!(counted(&flood.seen), held);
    flood.close();
}

/// What the new page gets begins with what is kept, and goes on where that ends.
#[test]
fn a_program_goes_on_for_a_page_that_comes_instead() {
    let place = place(COUNTING_STAND_IN);
    let (_app, window) = started();
    let mut flood = Flood::new(&window, &place, FLOOD, false);
    // Until more is kept than the reader would go on with, had it to wait for the new page too.
    let mut drawn = 0;
    while lock(&flood.written()).scroll.copy().len() <= AHEAD_GO {
        drawn = flood.is_held_after(drawn);
        flood.drawn(drawn as u64);
    }
    let held = flood.is_held_after(drawn);
    flood.drawn(drawn as u64 + 1);
    let came = Instant::now();
    let new = flood.attach();
    let old = std::mem::replace(&mut flood.seen, new);
    let first = lock(&flood.seen)[0].len();
    assert!(first > AHEAD_GO, "{first}");
    until("its reader goes on", || (lock(&flood.seen).len() > 1).then_some(()));
    assert!(came.elapsed() < AT_ONCE, "{:?}", came.elapsed());
    flood.is_held();
    assert_eq!(counted(&old), held, "nothing more comes to the old page");
    // One after the other they are what was written.
    let (old, new) = (lock(&old).concat(), lock(&flood.seen).concat());
    assert!(flooded(FLOOD).starts_with(&[&old[..old.len() - first], &new].concat()));
    flood.close();
}

/// Also Ctrl+C, which ends the program that writes.
#[test]
fn a_terminal_that_waits_for_its_page_can_be_typed_in_and_closed() {
    let place = place(COUNTING_STAND_IN);
    let (_app, window) = started();
    let mut flood = Flood::new(&window, &place, FLOOD, false);
    let held = flood.is_held();
    flood.drawn(1);
    call(&window, "terminal_type", json!({ "id": flood.id, "text": "\x03" })).unwrap();
    until("the key arrives", || flood.has("stopped").then_some(()));
    assert!(lock(&flood.written()).page.is_some() && counted(&flood.seen) == held, "while its reader still waits");
    flood.close();

    flood = Flood::new(&window, &place, FLOOD + 1, false);
    flood.is_held();
    flood.drawn(1);
    let closed = Instant::now();
    flood.close();
    assert!(closed.elapsed() < Duration::from_secs(1), "{:?}", closed.elapsed());

    // The app quits.
    flood = Flood::new(&window, &place, FLOOD + 2, false);
    flood.is_held();
    flood.drawn(1);
    let quits = Instant::now();
    end_terminals(window.app_handle());
    flood.has_ended();
    assert!(quits.elapsed() < AT_ONCE, "{:?}", quits.elapsed());
}

#[test]
fn a_word_about_more_than_the_page_has_got_changes_nothing() {
    let place = place(COUNTING_STAND_IN);
    let (_app, window) = started();
    let flood = Flood::new(&window, &place, FLOOD, false);
    let held = flood.is_held() as u64;
    for wrong in [held + 1, u64::MAX] {
        flood.drawn(wrong);
    }
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(counted(&flood.seen) as u64, held, "it waits");
    flood.drawn(held - AHEAD_GO as u64 - 1);
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(counted(&flood.seen) as u64, held, "there is still too much");
    flood.drawn(held - AHEAD_GO as u64);
    until("it goes on", || (counted(&flood.seen) as u64 > held).then_some(()));
    // It is told that, and does not find it out when it has waited for `BEHIND_LONGEST`. Timed here, where its wait
    // has only begun.
    let held = flood.is_held_after(held as usize - AHEAD_GO);
    std::thread::sleep(Duration::from_millis(200));
    let told = Instant::now();
    flood.drawn(held as u64);
    until("it goes on again", || (counted(&flood.seen) > held).then_some(()));
    assert!(told.elapsed() < AT_ONCE, "{:?}", told.elapsed());
    // Nobody shows it, and nobody has it.
    call(&window, "terminal_detach", json!({ "id": flood.id })).unwrap();
    flood.drawn(held as u64);
    assert!(lock(&flood.written()).page.is_none());
    call(&window, "terminal_drawn", json!({ "id": 99, "drawn": 1 })).unwrap();
    flood.runs_on();
    flood.close();
}

/// Its shell ends when the reader has yet to read its last word, and waits for the page. Ctrl+C has ended the program
/// that wrote. What was on its way then is lost, as in any terminal.
#[test]
fn the_last_word_comes_also_when_the_page_was_behind_at_the_end() {
    let place = place(COUNTING_STAND_IN);
    let (_app, window) = started();
    let flood = Flood::new(&window, &place, FLOOD, true);
    let held = flood.is_held();
    let before = lock(&flood.seen).concat();
    call(&window, "terminal_type", json!({ "id": flood.id, "text": "\x03" })).unwrap();
    let mut drawn = 0;
    until("its shell is at its last word", || {
        drawn += 1; // the page is slow, and still says something
        flood.drawn(drawn);
        flood.has("written").then_some(())
    });
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(counted(&flood.seen), held, "it waits");
    flood.drawn(held as u64);
    let all = until("the last word", || Some(lock(&flood.seen).concat()).filter(|all| all.ends_with(b"the last word")));
    assert!(lock(&flood.written()).page.is_some(), "it was heard, and not given up");
    assert!(flooded(FLOOD).starts_with(&before) && all.starts_with(&before), "and it comes behind what was there");
    flood.has_ended();
    let seen = flood.attach();
    assert!(all.ends_with(&lock(&seen).concat()));
    // Its reader may still have something to read, on a system that lets a program end before that.
    flood.drawn(5);
    assert_eq!(lock(&flood.written()).page.as_ref().map(|page| page.drawn), Some(5), "the page is heard also now");
    assert_eq!(call(&window, "terminal_detach", json!({ "id": flood.id })), Ok(json!(1)), "and when it leaves");
    assert!(lock(&flood.written()).page.is_none());
}

/// The reader does not wait for a page while its terminal is being closed, and sends it nothing more. Each word about
/// that would bring the page back, for as long as the program does not end. So it hears of it once, when there is
/// nothing left to come: what it shows then ends with the last words.
#[test]
fn a_page_hears_only_at_the_end_what_it_has_missed_of_a_terminal_that_is_closed() {
    let place = place(COUNTING_STAND_IN);
    let (app, window) = started();
    let (send, heard) = channel();
    let handle = app.handle().clone();
    app.listen_any("terminal-behind", move |_| send.send(lock(&handle.state::<Hub>().terminals).open.len()).unwrap());
    let flood = Flood::new(&window, &place, FLOOD, false);
    flood.is_held();
    flood.close();
    assert_eq!(heard.recv_timeout(Duration::from_secs(5)), Ok(0), "once it has ended");
    std::thread::sleep(Duration::from_millis(300));
    assert!(heard.try_recv().is_err(), "it was told once");

    // One that has missed nothing hears nothing.
    let flood = Flood::new(&window, &place, 10, false);
    flood.runs_on();
    flood.close();
    std::thread::sleep(Duration::from_millis(300));
    assert!(heard.try_recv().is_err());
}

/// How a message ended, and what the terminal showed at that moment: a test that fails names both.
struct Ending {
    said: Result<Value, Value>,
    shows: Vec<String>,
}

impl PartialEq<Result<Value, Value>> for Ending {
    fn eq(&self, said: &Result<Value, Value>) -> bool {
        self.said == *said
    }
}

impl std::fmt::Debug for Ending {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        let end = self.shows.iter().rposition(|row| !row.is_empty()).map_or(0, |last| last + 1);
        write!(f, "{:?}, and the terminal showed {:#?}", self.said, &self.shows[..end])
    }
}

/// What a terminal shows. Nothing once it has ended.
fn shows(hub: &Hub, id: u32) -> Vec<String> {
    hub.with_terminal(id, Open::shows).unwrap_or_default()
}

/// Says this in a terminal, also from another thread.
fn say_in(hub: &Hub, id: u32, text: &str) -> Ending {
    let said = say_to(hub, id, text, None).map(|()| Value::Null).map_err(Value::from);
    Ending { said, shows: shows(hub, id) }
}

/// One of them, in a folder of its own. No page looks at its terminal.
struct Agent<'a> {
    window: &'a WebviewWindow<MockRuntime>,
    id: u32,
    folder: PathBuf,
}

impl<'a> Agent<'a> {
    fn new(window: &'a WebviewWindow<MockRuntime>, place: &Place, tool: &str, name: &str, first: Option<&str>) -> Self {
        let folder = place.base.join("work").join(tool).join(name);
        fs::create_dir_all(&folder).unwrap();
        let what = json!({ "new": { "tool": tool, "folder": folder, "first": first } });
        let id = open(window.app_handle(), serde_json::from_value(what).unwrap(), 100, 30, None, By::User, &|_| Ok(())).unwrap();
        Agent { window, id, folder }
    }
    /// Its key, once the board shows it like this.
    fn key(&self, lamp: Lamp) -> String {
        let hub = self.window.state::<Hub>();
        until("it is on the board", || hub.session_in(self.id).filter(|s| s.lamp() == lamp)).key
    }
    fn say(&self, key: &str, text: &str) -> Ending {
        let said = call(self.window, "say", json!({ "key": key, "text": text }));
        Ending { said, shows: shows(&self.window.state::<Hub>(), self.id) }
    }
    fn press(&self, keys: &str) {
        call(self.window, "terminal_type", json!({ "id": self.id, "text": keys })).unwrap();
    }
    fn file(&self, name: &str) -> String {
        fs::read_to_string(self.folder.join(name)).unwrap_or_default()
    }
    /// Every key that came before this one, which nobody else presses.
    fn keys(&self) -> String {
        self.press("!");
        until("it reads its keys", || self.file("keys").strip_suffix('!').map(str::to_string))
    }
}

#[test]
fn a_message_is_sent_only_when_it_stands_alone_on_the_input_line() {
    let (place, app, window) = typing();
    let hub = app.state::<Hub>();
    let no = |code: &str| Err(json!(code));
    let agents = |tool: &'static str| (tool, ["box", "plain", "asks", "newer", "reports", "swaps"].map(|name| Agent::new(&window, &place, tool, name, None)));
    for (tool, [one, plain, asks, newer, reports, swaps]) in [agents("claude"), agents("codex")] {
        let key = one.key(Lamp::Idle);
        assert_eq!(one.say(&key, "hello"), Ok(Value::Null), "{tool}");
        until("it is sent", || (one.file("sent") == "hello\n").then_some(()));
        assert_eq!(one.file("keys"), "\x1b[200~hello \x1b[201~\r");
        assert_eq!(one.say(&key, "你好\r\nand  bye \n"), Ok(Value::Null), "{tool}");
        until("it is sent", || (one.file("sent") == "hello\n你好\nand  bye\n").then_some(()));
        // Two paragraphs. The tool shows the empty line between them.
        let before = one.file("keys").len();
        assert_eq!(one.say(&key, "first part\n\nsecond part"), Ok(Value::Null), "{tool}");
        until("it is sent", || one.file("sent").ends_with("\nfirst part\n\nsecond part\n").then_some(()));
        assert_eq!(one.file("keys")[before..], *"\x1b[200~first part\n\nsecond part \x1b[201~\r", "{tool}");
        // What would end the paste early, and be keys from there on.
        assert_eq!(one.say(&key, "a\x1b[201~\rb\x03"), Ok(Value::Null), "{tool}");
        until("it is sent", || one.file("sent").ends_with("\na[201~\nb\n").then_some(()));

        let before = one.file("keys");
        let since = || one.file("keys")[before.len()..].to_string();
        assert_eq!(one.say(&key, &"x".repeat(20_001)), no("tooLong"));
        assert_eq!(one.say(&key, " \r\n\x07"), no("empty"));
        one.press("mine ");
        until("it is typed", || (since() == "mine ").then_some(()));
        assert_eq!(one.say(&key, "hello"), no("unsent"), "something of the user's was there");
        assert_eq!(since(), "mine \x1b[200~hello \x1b[201~", "{tool}: no Enter");
        assert_eq!(one.say(&key, "mine hello"), no("unsent"), "it stands there already, and typed again it would be there twice");
        assert_eq!(since(), "mine \x1b[200~hello \x1b[201~", "{tool}: nothing is typed again");
        one.press("\r");
        until("the user has sent it", || one.file("sent").ends_with("\nmine hello\n").then_some(()));

        // Two at once go one after the other.
        std::thread::scope(|threads| {
            for text in ["the first one", "the second one"] {
                let hub = &hub;
                let id = one.id;
                threads.spawn(move || assert_eq!(say_in(hub, id, text), Ok(Value::Null), "{tool}: {text}"));
            }
        });
        until("both are sent", || (one.file("sent").contains("\nthe first one\n") && one.file("sent").contains("\nthe second one\n")).then_some(()));

        let key = plain.key(Lamp::Idle);
        assert_eq!(plain.say(&key, "a\nb"), no("oneLine"), "without a paste in one piece, a new line is Enter");
        assert_eq!(plain.say(&key, "hello"), Ok(Value::Null));
        until("it is sent", || (plain.file("sent") == "hello\n").then_some(()));
        assert_eq!(plain.file("keys"), "hello \r", "{tool}");

        // It asks: nothing may reach the question.
        assert_eq!(asks.say(&asks.key(Lamp::Waiting), "yes"), no("asking"));
        assert_eq!(asks.keys(), "", "{tool}");
        // A list to choose from that nothing is said about. A digit would choose, and Enter as well.
        assert_eq!(newer.say(&newer.key(Lamp::Idle), "3 tests"), no("asking"));
        assert_eq!(newer.keys(), "", "{tool}");
        // It asks something after the text was typed and before Enter. One only says so: the text still
        // stands alone on its screen. The other only shows it.
        for late in [reports, swaps] {
            assert_eq!(late.say(&late.key(Lamp::Idle), "hello"), no("unsent"), "{:?}", late.folder);
            assert_eq!(late.keys(), "\x1b[200~hello \x1b[201~", "{:?}: no Enter", late.folder);
        }

        call(&window, "terminal_close", json!({ "id": plain.id })).unwrap();
        until("it has ended", || (!lock(&hub.terminals).open.contains_key(&plain.id)).then_some(()));
        assert_eq!(plain.say(&key, "hello"), no("gone"));
    }

    // In another terminal app.
    let mut outside = std::process::Command::new("/bin/sleep").arg("60").spawn().unwrap();
    let status = json!({ "pid": outside.id(), "sessionId": "s9", "cwd": place.base, "status": "idle" });
    fs::write(place.base.join("config/sessions").join(format!("{}.json", outside.id())), status.to_string()).unwrap();
    until("the outside one is on the board", || hub.session("claude:s9"));
    let say = |key: &str| call(&window, "say", json!({ "key": key, "text": "hello" }));
    assert_eq!((say("claude:s9"), say("claude:nobody")), (no("notHere"), no("gone")));
    outside.kill().unwrap();
    outside.wait().unwrap();
    lock(&hub.terminals).open.values().for_each(|open| open.pty.close());
    until("all have ended", || lock(&hub.terminals).open.is_empty().then_some(()));
}

/// Tools draw only what changes, so what is on the screen can be older than all that is kept.
#[test]
fn the_screen_is_known_however_much_was_written_since() {
    let (place, app, window) = typing();
    let hub = app.state::<Hub>();
    for tool in ["claude", "codex"] {
        let [long, draft] = ["long", "long-draft"].map(|name| Agent::new(&window, &place, tool, name, None));
        let keys = [&long, &draft].map(|agent| agent.key(Lamp::Idle));
        for agent in [&long, &draft] {
            until("the beginning is lost", || lock(&lock(&hub.terminals).open[&agent.id].written).scroll.dropped().then_some(()));
        }
        assert_eq!(long.say(&keys[0], "hello"), Ok(Value::Null), "{tool}: alone");
        assert_eq!(draft.say(&keys[1], "hello"), Err(json!("unsent")), "{tool}: behind a draft");
        until("it is sent", || (long.file("sent") == "hello\n").then_some(()));
        assert_eq!(draft.keys(), "\x1b[200~hello \x1b[201~", "{tool}: no Enter");
    }
    lock(&hub.terminals).open.values().for_each(|open| open.pty.close());
    until("all have ended", || lock(&hub.terminals).open.is_empty().then_some(()));
}

/// The app can lose its picture of a screen. The tool draws it again then, when it is asked to.
#[test]
fn a_screen_that_is_lost_is_drawn_again() {
    let (place, app, window) = typing();
    let hub = app.state::<Hub>();
    let no = |code: &str| Err(json!(code));
    for tool in ["claude", "codex"] {
        let [again, never, asks] = ["redraws", "box", "asks"].map(|name| Agent::new(&window, &place, tool, name, None));
        let keys = [&again, &never].map(|agent| agent.key(Lamp::Idle));
        let lose = |agent: &Agent| lock(&lock(&hub.terminals).open[&agent.id].written).screen.lose();
        let asking = asks.key(Lamp::Waiting);
        lose(&asks);
        assert_eq!(asks.say(&asking, "yes"), no("asking"), "{tool}");
        assert!(lock(&hub.terminals).open[&asks.id].redrawn.is_none(), "{tool}: a question need not jump");
        until("it is drawn", || lock(&hub.terminals).open[&again.id].shows().iter().any(|row| row.contains("? for help")).then_some(()));
        lose(&again);
        assert_eq!(again.say(&keys[0], "hello"), Ok(Value::Null), "{tool}");
        until("it is sent", || (again.file("sent") == "hello\n").then_some(()));
        let drawn = again.file("drawn");
        assert!(drawn.ends_with("30 100\n"), "{tool}: it has its old size again: {drawn:?}");
        assert!(lock(&lock(&hub.terminals).open[&again.id].written).sized.is_some(), "{tool}");

        // Not over and over: a screen that jumps is worse than a message that has to wait.
        lose(&again);
        assert_eq!(again.say(&keys[0], "next"), no("noLine"), "{tool}");
        std::thread::sleep(Duration::from_millis(500)); // for it to be drawn, if it is
        assert_eq!((again.file("drawn"), again.file("keys").as_str()), (drawn.clone(), "\x1b[200~hello \x1b[201~\r"), "{tool}");
        // Later it is asked again, and what stood there all the time is seen.
        again.press("mine ");
        until("it is typed", || again.file("keys").ends_with("\rmine ").then_some(()));
        lock(&hub.terminals).open.get_mut(&again.id).unwrap().redrawn = None;
        assert_eq!(again.say(&keys[0], "next"), no("unsent"), "{tool}");
        assert!(again.file("drawn").len() > drawn.len());
        assert_eq!(again.keys(), "\x1b[200~hello \x1b[201~\rmine \x1b[200~next \x1b[201~", "{tool}: no Enter");

        // This one does not draw anything by itself.
        lose(&never);
        assert_eq!(never.say(&keys[1], "hello"), no("noLine"), "{tool}");
        assert_eq!(never.keys(), "", "{tool}");
        assert!(lock(&lock(&hub.terminals).open[&never.id].written).screen.is_lost(), "{tool}: a part of it is not the screen");
    }
    lock(&hub.terminals).open.values().for_each(|open| open.pty.close());
    until("all have ended", || lock(&hub.terminals).open.is_empty().then_some(()));
}

/// A slow tool pauses in the middle of drawing its screen again. The first row that it shows looks like an
/// input line, so that much is taken for all of it, and what comes later is no list that has opened.
#[test]
fn a_message_is_sent_also_when_the_screen_comes_back_in_pieces() {
    let (place, app, window) = typing();
    let hub = &app.state::<Hub>();
    for tool in ["claude", "codex"] {
        let agent = Agent::new(&window, &place, tool, "pauses", None);
        agent.key(Lamp::Idle);
        let id = agent.id;
        until("it is drawn", || shows(hub, id).iter().any(|row| row.contains("? for help")).then_some(()));
        lock(&lock(&hub.terminals).open[&id].written).screen.lose();
        let asked = Instant::now();
        let (said, looked) = std::thread::scope(|threads| {
            let said = threads.spawn(move || say_in(hub, id, "hello"));
            let redrawn = until("its tool is asked to draw", || lock(&hub.terminals).open[&id].redrawn);
            // On a very slow machine the board may not have looked in the time that there is for it.
            let looked = lock(&hub.looked.0).is_some_and(|began| began >= asked) || redrawn - asked >= BOARD_LOOKS;
            (said.join().unwrap(), looked)
        });
        assert_eq!(said, Ok(Value::Null), "{tool}");
        assert!(looked, "{tool}: the board looks before that, as nothing may wait after it");
        until("it is sent", || (agent.file("sent") == "hello\n").then_some(()));
        assert_eq!(agent.keys(), "\x1b[200~hello \x1b[201~\r", "{tool}");
    }
    lock(&hub.terminals).open.values().for_each(|open| open.pty.close());
    until("all have ended", || lock(&hub.terminals).open.is_empty().then_some(()));
}

/// Tools open a list while the last word begins in a certain way. Enter takes a row of it then.
#[test]
fn enter_is_not_pressed_while_a_list_is_open() {
    let (place, app, window) = typing();
    let hub = app.state::<Hub>();
    for tool in ["claude", "codex"] {
        let [files, always] = ["files", "always"].map(|name| Agent::new(&window, &place, tool, name, None));
        assert_eq!(files.say(&files.key(Lamp::Idle), "look at @notes"), Ok(Value::Null), "{tool}: a space closes the list");
        until("it is sent", || (files.file("sent") == "look at @notes\n").then_some(()));
        assert_eq!(files.keys(), "\x1b[200~look at @notes \x1b[201~\r", "{tool}");
        terminal_size(app.state(), always.id, 100, 30); // the size that it has: nothing changes on its screen
        assert_eq!(always.say(&always.key(Lamp::Idle), "hello"), Err(json!("unsent")), "{tool}");
        assert_eq!(always.keys(), "\x1b[200~hello \x1b[201~", "{tool}: no Enter");
    }
    lock(&hub.terminals).open.values().for_each(|open| open.pty.close());
    until("all have ended", || lock(&hub.terminals).open.is_empty().then_some(()));
}

/// The screen of an agent that works changes by itself, so nothing can be told from a new row there. The
/// price: Enter is pressed also when its tool has opened a list although a space ends the message, and
/// then the list takes it. The same list stops the message while the agent waits: see the test above.
#[test]
fn a_message_to_an_agent_that_works_is_sent_whatever_is_new_on_its_screen_also_a_list() {
    let (place, app, window) = typing();
    let hub = app.state::<Hub>();
    for tool in ["claude", "codex"] {
        let [works, list] = ["works", "works/always"].map(|name| Agent::new(&window, &place, tool, name, None));
        assert_eq!(works.say(&works.key(Lamp::Working), "hello"), Ok(Value::Null), "{tool}");
        until("it is sent", || (works.file("sent") == "hello\n").then_some(()));
        assert_eq!(works.keys(), "\x1b[200~hello \x1b[201~\r", "{tool}");
        // All that stands on the input line still counts.
        works.press("mine ");
        until("it is shown", || lock(&hub.terminals).open[&works.id].shows().iter().any(|row| row.contains("mine")).then_some(()));
        assert_eq!(works.say(&works.key(Lamp::Working), "next"), Err(json!("unsent")), "{tool}");
        assert!(!works.keys().ends_with('\r'), "{tool}: no Enter");

        assert_eq!(list.say(&list.key(Lamp::Working), "hello"), Ok(Value::Null), "{tool}");
        assert_eq!((list.keys().as_str(), list.file("sent").as_str()), ("\x1b[200~hello \x1b[201~\r", ""), "{tool}: its list took Enter");
    }
    lock(&hub.terminals).open.values().for_each(|open| open.pty.close());
    until("all have ended", || lock(&hub.terminals).open.is_empty().then_some(()));
}

/// The board is slow, and the agent has begun to work since its last look. Such a tool says something new
/// under its input when a text is typed. Codex tells of it by itself, Claude Code only in a file.
#[test]
fn an_agent_that_has_just_begun_to_work_gets_the_message_too() {
    let (place, app, window) = typing();
    let hub = app.state::<Hub>();
    call(&window, "set_settings", json!({ "patch": { "refreshMs": 5000 } })).unwrap();
    for tool in ["claude", "codex"] {
        let agent = Agent::new(&window, &place, tool, "begins", None);
        let key = agent.key(Lamp::Idle);
        // Right after a look, so that the next one is far away.
        let looked = || lock(&hub.latest).1.filter(|beat| beat.every_ms == 5000).map(|beat| beat.at);
        let last = looked();
        until("the board looks", || looked().filter(|at| Some(*at) != last));
        fs::write(agent.folder.join("go"), "").unwrap();
        until("it works", || (agent.file("begun") == "yes\n").then_some(()));
        assert_eq!(agent.say(&key, "hello"), Ok(Value::Null), "{tool}");
        until("it is sent", || (agent.file("sent") == "hello\n").then_some(()));
        assert_eq!(agent.keys(), "\x1b[200~hello \x1b[201~\r", "{tool}");
    }
    lock(&hub.terminals).open.values().for_each(|open| open.pty.close());
    until("all have ended", || lock(&hub.terminals).open.is_empty().then_some(()));
}

/// The terminal gets higher right after the message was typed. A tool that has the whole screen shows
/// older rows then, and those are no list that has opened.
#[test]
fn a_message_is_sent_also_when_the_terminal_gets_higher_meanwhile() {
    let (place, app, window) = typing();
    let hub = &app.state::<Hub>();
    for tool in ["claude", "codex"] {
        let agent = Agent::new(&window, &place, tool, "whole", None);
        agent.key(Lamp::Idle);
        let (id, older) = (agent.id, |shows: &[String]| shows.iter().any(|row| row.contains(&"x".repeat(25))));
        assert!(!older(&lock(&hub.terminals).open[&id].shows()), "{tool}");
        std::thread::scope(|threads| {
            let said = threads.spawn(move || say_in(hub, id, "hello"));
            until("it is typed", || (agent.file("keys") == "\x1b[200~hello \x1b[201~").then_some(()));
            terminal_size(app.state(), id, 100, 35);
            fs::write(agent.folder.join("go"), "").unwrap();
            assert_eq!(said.join().unwrap(), Ok(Value::Null), "{tool}");
        });
        assert!(older(&lock(&hub.terminals).open[&id].shows()), "{tool}: older rows have come into sight");
        until("it is sent", || (agent.file("sent") == "hello\n").then_some(()));
        assert_eq!(agent.keys(), "\x1b[200~hello \x1b[201~\r", "{tool}");
    }
    lock(&hub.terminals).open.values().for_each(|open| open.pty.close());
    until("all have ended", || lock(&hub.terminals).open.is_empty().then_some(()));
}

#[test]
fn nothing_is_typed_where_something_else_stands_or_nothing_can() {
    let (place, app, window) = typing();
    let hub = app.state::<Hub>();
    let no = |code: &str| Err(json!(code));
    for tool in ["claude", "codex"] {
        let [note, view, own] = ["note", "view", "box"].map(|name| Agent::new(&window, &place, tool, name, None));
        let key = note.key(Lamp::Idle);
        for text in ["a\nb", "short"] {
            assert_eq!(note.say(&key, text), no("taken"), "{tool}: a note of some other text");
        }
        assert_eq!(note.keys(), "", "{tool}");
        assert_eq!(view.say(&view.key(Lamp::Idle), "hello"), no("noLine"), "{tool}");
        assert_eq!(view.keys(), "", "{tool}");
        // It stands there from an earlier try, and looks like a list to choose from.
        let key = own.key(Lamp::Idle);
        own.press("1. first");
        until("it is typed", || (own.file("keys") == "1. first").then_some(()));
        until("it is shown", || lock(&lock(&hub.terminals).open[&own.id].written).scroll.copy().windows(8).any(|shown| shown == b"1. first").then_some(()));
        assert_eq!(own.say(&key, "1. first"), no("unsent"), "{tool}");
        assert_eq!(own.keys(), "1. first", "{tool}");
    }
    lock(&hub.terminals).open.values().for_each(|open| open.pty.close());
    until("all have ended", || lock(&hub.terminals).open.is_empty().then_some(()));
}

/// A list opens after the text was seen, and before Enter: also when it was seen well once.
#[test]
fn enter_comes_with_the_last_look_at_the_screen() {
    let (place, app, window) = typing();
    let hub = &app.state::<Hub>();
    for (tool, one_look) in [("claude", false), ("codex", false), ("claude", true), ("codex", true)] {
        let agent = Agent::new(&window, &place, tool, if one_look { "once/turns" } else { "turns" }, None);
        agent.key(Lamp::Idle);
        let mut judged = true;
        let (id, file) = (agent.id, |name: &str| fs::write(agent.folder.join(name), "").unwrap());
        let shows = |text: &str| until(text, || String::from_utf8_lossy(&lock(&lock(&hub.terminals).open[&id].written).scroll.copy()).contains(text).then_some(()));
        std::thread::scope(|threads| {
            let said = threads.spawn(move || say_in(hub, id, "hello"));
            until("it is typed", || (agent.file("keys") == "\x1b[200~hello \x1b[201~").then_some(()));
            // Whether the agent asks something cannot be told as long as this is held.
            let mut latest = lock(&hub.latest);
            file("go");
            shows("hello");
            std::thread::sleep(Duration::from_millis(300)); // for it to be seen
            if one_look {
                drop(latest);
                let free = Instant::now();
                std::thread::sleep(LOOK_AT_TEXT / 3);
                latest = lock(&hub.latest);
                // On a very slow machine it may have looked twice, and then it is right to send it.
                judged = free.elapsed() < LOOK_AT_TEXT;
            }
            file("ask");
            shows("Update now");
            drop(latest);
            let said = said.join().unwrap();
            assert!(!judged || said == Err(json!("unsent")), "{tool}, seen well once {one_look}: {said:?}");
        });
        let keys = agent.keys();
        assert!(!judged || keys == "\x1b[200~hello \x1b[201~", "{tool}: Enter would install something: {keys:?}");
    }
    lock(&hub.terminals).open.values().for_each(|open| open.pty.close());
    until("all have ended", || lock(&hub.terminals).open.is_empty().then_some(()));
}

#[test]
fn one_look_in_the_middle_of_a_drawing_is_not_believed() {
    let mut looks = vec![];
    until_seen_twice(|| {
        looks.push(Instant::now());
        [false, true, false, true, true, true][looks.len() - 1]
    });
    assert_eq!(looks.len(), 5, "until two in a row have seen it");
    assert!(looks.windows(2).all(|two| two[1] - two[0] >= LOOK_AT_TEXT));
}

#[test]
fn rows_are_compared_only_while_the_terminal_keeps_its_size() {
    let look = Instant::now() + Duration::from_secs(60);
    let compares = |sized| Written { sized, ..Written::new(Screen::new(100, 30), None) }.compares_with(look);
    let ms = Duration::from_millis;
    assert!(compares(None) && compares(Some(look - ms(500))));
    assert!(!compares(Some(look - ms(499))) && !compares(Some(look + ms(1))), "its tool may still draw, and after the look too");
}

#[test]
fn a_message_and_the_command_for_the_phone_do_not_mix() {
    let (place, app, window) = typing();
    let hub = &app.state::<Hub>();
    let agent = Agent::new(&window, &place, "claude", "slow", None);
    let (id, key) = (agent.id, agent.key(Lamp::Idle));
    let phone = |step: Step| to_phone(app.state(), &key, step);
    std::thread::scope(|threads| {
        let said = threads.spawn(move || say_in(hub, id, "hello"));
        until("it is typed", || (agent.file("keys") == "\x1b[200~hello \x1b[201~").then_some(()));
        let (handle, key) = (app.handle().clone(), key.clone());
        let command = threads.spawn(move || to_phone(handle.state(), &key, Step::Type));
        std::thread::sleep(Duration::from_millis(300)); // for it to be typed, if it does not wait
        fs::write(agent.folder.join("go"), "").unwrap();
        assert_eq!(said.join().unwrap(), Ok(Value::Null));
        assert_eq!(command.join().unwrap(), Ok(()));
    });
    until("one after the other", || (agent.file("keys") == "\x1b[200~hello \x1b[201~\r/remote-control").then_some(()));
    assert_eq!(agent.file("sent"), "hello\n", "the tool had taken that Enter before anything else was typed");
    assert_eq!(say_in(hub, id, "next"), Err(json!("taken")), "until the page has seen that the command stands alone");
    until("the page sees it", || screen::typed_alone(&lock(&hub.terminals).open[&id].shows(), "/remote-control").then_some(()));
    phone(Step::Enter).unwrap();
    assert_eq!(say_in(hub, id, "next"), Ok(Value::Null));
    until("each is sent by itself", || (agent.file("sent") == "hello\n/remote-control\nnext\n").then_some(()));
    let sent = "\x1b[200~hello \x1b[201~\r/remote-control\r\x1b[200~next \x1b[201~\r";
    assert_eq!(agent.file("keys"), sent);

    // The page takes the command back when it does not stand alone, but not once it took too long: then a
    // message can stand behind it, and would lose its end.
    phone(Step::Type).unwrap();
    phone(Step::Undo).unwrap();
    let undone = format!("{sent}/remote-control{}", "\x7f".repeat(15));
    until("it is taken back", || (agent.file("keys") == undone).then_some(()));
    assert_eq!(phone(Step::Undo), Err("notAlone"), "there is nothing to take back");
    phone(Step::Type).unwrap();
    let saying = lock(&hub.terminals).open[&id].saying.clone();
    *lock(&saying) = Instant::now().checked_sub(PHONE_DECIDES);
    assert_eq!((phone(Step::Undo), phone(Step::Enter)), (Err("notAlone"), Err("notAlone")));
    assert_eq!(agent.keys(), format!("{undone}/remote-control"));

    // It asks something now, and the board has not seen that yet: it looks only every five seconds. If it does just then,
    // that is no try.
    call(&window, "set_settings", json!({ "patch": { "refreshMs": 5000 } })).unwrap();
    let refused = |step: fn() -> Step| {
        until("the board is behind", || {
            says(&place, &hub.session_in(id).unwrap(), "idle");
            agent.key(Lamp::Idle);
            says(&place, &hub.session_in(id).unwrap(), "waiting");
            let said = phone(step());
            hub.session(&key).is_some_and(|s| s.lamp() == Lamp::Idle).then_some(said)
        })
    };
    assert_eq!(refused(|| Step::Type), Err("notIdle"), "it would be an answer");
    *lock(&saying) = Some(Instant::now());
    assert_eq!(refused(|| Step::Enter), Err("notIdle"));
    agent.press("!");
    until("it has read nothing but the keys of the two looks", || (agent.file("keys") == format!("{undone}/remote-control!!")).then_some(()));
    lock(&hub.terminals).open.values().for_each(|open| open.pty.close());
    until("all have ended", || lock(&hub.terminals).open.is_empty().then_some(()));
}

/// The shell is a stand-in here too: see `place`.
#[test]
fn a_plain_terminal_is_the_users_shell_in_a_folder() {
    let (place, app, window) = typing();
    let hub = app.state::<Hub>();
    let folder = place.base.join("work/shop");
    fs::create_dir_all(&folder).unwrap();
    let file = |name: &str| fs::read_to_string(folder.join(name)).unwrap_or_default();
    assert_eq!(installed(&hub).last().map(|t| (t.id, t.name, t.installed)), Some(("shell", "Terminal", true)));
    let open = |folder: &Path| call(&window, "open_here", json!({ "what": { "shell": { "folder": folder } }, "cols": 90, "rows": 30, "output": "__CHANNEL__:7" }));
    assert_eq!(open(&place.base.join("nowhere")), Err(json!("noFolder")));
    let id = open(&place.base.join("work/../work/shop/")).unwrap().as_u64().unwrap() as u32;
    let key = format!("shell:{id}");
    let row = until("it is on the board", || hub.session(&key));
    assert_eq!((row.tool, row.name.as_str(), row.cwd.as_str(), row.lamp(), row.terminal), ("shell", "shop", folder.to_str().unwrap(), Lamp::Open, Some(id)), "one folder has one name");
    assert_eq!(call(&window, "terminals", json!({})), Ok(json!([{ "id": id, "key": null, "tool": "shell", "folder": folder, "cols": 90, "rows": 30 }])));
    let enter = |line: &str| call(&window, "terminal_type", json!({ "id": id, "text": format!("{line}\n") })).unwrap();
    enter("pwd > here");
    until("it runs what is typed", || (file("here") == format!("{}\n", folder.display())).then_some(()));
    assert!(shows(&hub, id).iter().all(String::is_empty), "nobody needs a picture of it, and any file can be shown in it");

    // What the page hides, the command does not do either: a message would be run as a command.
    let say = |key: &str| call(&window, "say", json!({ "key": key, "text": "touch sent" }));
    let stop = |key: &str| call(&window, "stop", json!({ "key": key, "remove": false, "force": false, "window": true }));
    assert_eq!(say(&key), Err(json!("inShell")));
    // Not to an agent that was started in it either: it can end or be put aside at any moment, and then the
    // shell has the keys.
    enter(&format!("CLAUDE_CONFIG_DIR='{0}/config' '{0}/claude'", place.base.display()));
    let agent = until("the agent stands for its terminal", || hub.session_in(id).filter(|s| s.tool == CLAUDE && s.lamp() == Lamp::Idle));
    assert!(hub.session(&key).is_none(), "one terminal is one row");
    assert_eq!(agent.cwd, row.cwd, "both are in one project");
    assert_eq!((say(&agent.key), to_phone(app.state(), &agent.key, Step::Type)), (Err(json!("inShell")), Err("inShell")));
    assert_eq!(file("keys"), "");
    stop(&agent.key).unwrap();
    until("the shell is there again", || hub.session(&key));
    until("it goes on", || {
        enter("echo yes > again"); // the first one goes to a program that the stand-in has left behind
        (file("again") == "yes\n").then_some(())
    });

    stop(&key).unwrap();
    until("it has ended", || lock(&hub.terminals).open.is_empty().then_some(()));
    until("and it is off the board", || hub.session(&key).is_none().then_some(()));
    assert!(!folder.join("sent").exists());
}

/// Nobody knows whether Copilot asks something, so only the user presses Enter.
#[test]
fn the_phone_command_of_a_tool_that_is_not_read_is_typed_and_not_sent() {
    let place = place(CLAUDE_STAND_IN);
    let program = place.base.join("bin/copilot");
    fs::write(&program, "#!/bin/sh\nstty -icanon -echo\n[ -e rings ] && printf '\\007'\nwhile piece=$(dd bs=64 count=1 2>/dev/null) && [ -n \"$piece\" ]; do printf %s \"$piece\" >> keys; done\n").unwrap();
    std::process::Command::new("/bin/chmod").arg("+x").arg(&program).status().unwrap();
    let (app, window) = started();
    let hub = app.state::<Hub>();
    let open = |name: &str| {
        let folder = place.base.join(name);
        fs::create_dir_all(&folder).unwrap();
        if name == "rings" {
            fs::write(folder.join("rings"), "").unwrap();
        }
        let what = json!({ "new": { "tool": "copilot", "folder": folder, "account": null, "phone": true } });
        let id = call(&window, "open_here", json!({ "what": what, "cols": 90, "rows": 30, "output": "__CHANNEL__:7" })).unwrap().as_u64().unwrap() as u32;
        (id, folder)
    };
    let (id, folder) = open("quiet");
    let key = until("it is on the board", || hub.session_in(id).filter(|s| s.lamp() == Lamp::Open)).key;
    let phone = |key: &str, step| to_phone(app.state(), key, step);
    assert_eq!((phone(&key, Step::Enter), phone(&key, Step::Undo)), (Err("notAlone"), Err("notAlone")));
    phone(&key, Step::Type).unwrap();
    until("it is typed", || (fs::read_to_string(folder.join("keys")).unwrap_or_default() == "/remote on").then_some(()));
    assert_eq!(phone(&key, Step::Enter), Err("notAlone"), "that is for the user");

    let (id, folder) = open("rings");
    let key = until("it waits for something", || hub.session_in(id).filter(|s| s.lamp() == Lamp::Waiting)).key;
    assert_eq!(phone(&key, Step::Type), Err("notIdle"), "it would be an answer");
    assert!(!folder.join("keys").exists());
}

/// The user signs in on the tool's own screen. The stand-in keeps what it was started with, and ends at the word "end".
#[test]
fn who_signs_in_does_so_in_a_terminal_that_is_their_own() {
    let place = place(RESTING_STAND_IN);
    fs::write(place.base.join("bin/codex"), RESTING_STAND_IN).unwrap();
    let (app, window) = started();
    let hub = app.state::<Hub>();
    let home = place.base.join("home");
    let sign_in = |tool: &str, account: &str| call(&window, "open_here", json!({ "what": { "signIn": { "tool": tool, "account": account } }, "cols": 90, "rows": 30, "output": "__CHANNEL__:7" }));
    assert_eq!(sign_in("shell", ""), Err(json!("notInstalled")));
    assert_eq!(sign_in("codex", "nobody"), Err(json!("noAccount")));
    fs::write(place.base.join("bin/aider"), "").unwrap();
    assert_eq!(sign_in("aider", ""), Err(json!("noLogin")), "nobody knows how");

    let id = sign_in("codex", "").unwrap().as_u64().unwrap() as u32;
    let row = until("it is on the board", || hub.session(&format!("shell:{id}")));
    assert_eq!((row.name.as_str(), row.cwd.as_str(), row.lamp()), ("codex login", home.to_str().unwrap(), Lamp::Open));
    let file = |name: &str| fs::read_to_string(home.join(name)).unwrap_or_default();
    until("it has begun", || (!file("account").is_empty()).then_some(()));
    assert_eq!((file("args"), file("account")), ("login\n".into(), format!("{}\n", place.base.join("codex").display())), "for the account that was named");
    assert_eq!(call(&window, "say", json!({ "key": row.key, "text": "secret" })), Err(json!("inShell")), "only the user types there");
    assert!(shows(&hub, id).iter().all(String::is_empty), "and nothing that stands there is kept");
    let (before, _) = hub.again.now();
    call(&window, "terminal_type", json!({ "id": id, "text": "end\n" })).unwrap();
    until("it has ended", || lock(&hub.terminals).open.is_empty().then_some(()));
    until("the accounts are asked again", || (hub.again.now().0 > before).then_some(()));
}

/// Its program starts another one, so no process has its name for long.
#[test]
fn an_agent_that_the_user_adds_is_opened_seen_and_taken_away() {
    let place = place(CLAUDE_STAND_IN);
    let program = place.base.join("bin/bb-writer");
    fs::write(&program, "#!/bin/sh\necho \"$*\" > args\nprintf '\\007'\nexec /bin/sleep 60\n").unwrap();
    std::process::Command::new("/bin/chmod").arg("+x").arg(&program).status().unwrap();
    let (app, window) = started();
    let hub = app.state::<Hub>();
    let add = |program: &str| call(&window, "own_add", json!({ "own": { "name": "Writer", "program": program, "login": "" } }));
    let remove = || call(&window, "own_remove", json!({ "program": "bb-writer" }));
    let listed = || lock(&hub.tools).iter().filter(|t| t.own).map(|t| (t.id, t.installed)).collect::<Vec<_>>();
    assert_eq!((add("bb-nobody"), add("codex"), add("zsh")), (Err(json!("notInstalled")), Err(json!("isKnown")), Err(json!("runsOthers"))));
    assert_eq!(listed(), []);
    add("bb-writer").unwrap();
    assert_eq!(listed(), [("bb-writer", true)], "at once, and not with the next search");
    assert_eq!(lock(&hub.tools).last().map(|t| t.id), Some(SHELL));

    let folder = place.base.join("work");
    fs::create_dir_all(&folder).unwrap();
    let what = json!({ "new": { "tool": "bb-writer", "folder": folder, "account": null, "phone": true } });
    let id = call(&window, "open_here", json!({ "what": what, "cols": 90, "rows": 30, "output": "__CHANNEL__:7" })).unwrap().as_u64().unwrap() as u32;
    assert_eq!(remove(), Err(json!("ownOpen")), "it would go on where nobody sees it");
    let row = until("it is on the board, and its bell is heard", || hub.session_in(id).filter(|s| s.lamp() == Lamp::Waiting));
    assert_eq!((row.tool, row.name.as_str(), row.cwd.as_str()), ("bb-writer", "work", folder.to_str().unwrap()));
    assert_eq!(fs::read_to_string(folder.join("args")).unwrap(), "\n", "nothing is added to its command");
    call(&window, "stop", json!({ "key": row.key, "remove": false, "force": false, "window": true })).unwrap();
    until("it is off the board", || hub.session(&row.key).is_none().then_some(()));
    remove().unwrap();
    assert_eq!(listed(), []);
    assert!(program.is_file(), "its program stays");
}

/// The user can put an agent aside at any moment, and then the shell or another agent has the keys. So its
/// questions are answered in the terminal only. And what one agent has said is not the word of the next one.
#[test]
fn nobody_answers_for_the_user_in_a_plain_terminal() {
    let place = place(CLAUDE_STAND_IN);
    let base = &place.base;
    fs::write(base.join("bin/gemini"), "#!/bin/sh\nsleep 60\n").unwrap();
    std::process::Command::new("/bin/chmod").arg("+x").arg(base.join("bin/gemini")).status().unwrap();
    fs::write(base.join("hooks.json"), "PreToolUse").unwrap();
    let (app, window) = started();
    let hub = app.state::<Hub>();
    let id = call(&window, "open_here", json!({ "what": { "shell": { "folder": base } }, "cols": 90, "rows": 30, "output": "__CHANNEL__:7" })).unwrap().as_u64().unwrap() as u32;
    let press = |keys: &str| call(&window, "terminal_type", json!({ "id": id, "text": keys })).unwrap();
    let stop = |key: &str| call(&window, "stop", json!({ "key": key, "remove": false, "force": false, "window": false })).unwrap();
    let read = |name: &str| fs::read_to_string(base.join(name)).unwrap_or_default();

    press(&format!("CLAUDE_CONFIG_DIR='{0}/config' '{0}/claude' --settings '{0}/hooks.json'\n", base.display()));
    let claude = until("Claude asks", || hub.session_in(id).filter(|s| s.ask.as_ref().is_some_and(|ask| ask.id == "t1" && ask.simple)));
    until("it reads its keys", || base.join("config/key").exists().then_some(()));
    assert_eq!(call(&window, "answer", json!({ "key": claude.key, "ask": "t1", "choice": 2 })), Err(json!("inShell")));
    press("1");
    assert_eq!(until("the key arrives", || Some(read("config/key")).filter(|key| !key.is_empty())), "1", "the user's own is the first");
    stop(&claude.key);
    until("the shell is there again", || hub.session(&format!("shell:{id}")));

    press(&format!("CODEX_HOME='{}/codex' codex\n", base.display()));
    let asks = until("Codex asks", || hub.session_in(id).filter(|s| s.tool == CODEX && s.lamp() == Lamp::Waiting));
    let number = asks.says.unwrap().number;
    assert_eq!(call(&window, "pick", json!({ "key": asks.key, "number": number, "choice": 1 })), Err(json!("inShell")));
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(read("codex/key"), "");

    // It is stopped in the middle of its question.
    stop(&asks.key);
    until("the shell is there again", || hub.session(&format!("shell:{id}")));
    let next = until("the next one is on the board", || {
        press("gemini\n"); // again, as what the stand-in has left behind takes a key
        hub.session_in(id).filter(|s| s.tool == "gemini")
    });
    assert_eq!((next.lamp(), next.says), (Lamp::Open, None), "it has asked nothing");
    lock(&hub.terminals).open.values().for_each(|open| open.pty.close());
    until("all have ended", || lock(&hub.terminals).open.is_empty().then_some(()));
}

/// A shell rings for each key that it has no use for, such as one that is held down.
#[test]
fn bells_in_a_shell_do_not_hurry_the_board() {
    const COUNTS: Duration = Duration::from_secs(4);
    let (place, app, window) = typing();
    let hub = app.state::<Hub>();
    let (send, looks) = channel();
    app.listen_any("beat", move |_| {
        let _ = send.send(());
    });
    let id = call(&window, "open_here", json!({ "what": { "shell": { "folder": place.base } }, "cols": 90, "rows": 30, "output": "__CHANNEL__:7" })).unwrap().as_u64().unwrap() as u32;
    let press = |keys: &str| call(&window, "terminal_type", json!({ "id": id, "text": keys })).unwrap();
    let calls = || lock(&lock(&hub.terminals).open[&id].terminal.listening).says().map(|says| says.number);
    until("it is on the board", || hub.session_in(id));
    press("while read -r key; do printf '\\a'; done\n");
    let first = until("it rings", || {
        press("\n");
        std::thread::sleep(Duration::from_millis(50)); // the key has taken the last call back
        calls()
    });
    std::thread::sleep(Duration::from_secs(1));
    looks.try_iter().for_each(drop);
    let began = Instant::now();
    while began.elapsed() < COUNTS {
        press("\n");
        std::thread::sleep(Duration::from_millis(30));
    }
    let (looks, time) = (looks.try_iter().count(), began.elapsed());
    let last = until("the last bell", calls);
    assert!(last > first + 50, "it rang only {} times", last - first);
    assert!(looks as u64 <= time.as_secs() + 4, "{looks} looks in {time:?}");
    lock(&hub.terminals).open.values().for_each(|open| open.pty.close());
    until("all have ended", || lock(&hub.terminals).open.is_empty().then_some(()));
}

/// It is tried after each look of the board. A try that asked for another look would go on without a rest.
#[test]
fn a_first_message_that_has_to_wait_does_not_hurry_the_board() {
    const COUNTS: Duration = Duration::from_secs(4);
    let (place, app, window) = typing();
    let hub = app.state::<Hub>();
    let (send, looks) = channel();
    app.listen_any("beat", move |_| {
        let _ = send.send(());
    });
    // Two of them, as each one's look would be a new try for the other.
    let agents = ["claude", "codex"].map(|tool| Agent::new(&window, &place, tool, "newer", Some("hello")));
    agents.iter().for_each(|agent| drop(agent.key(Lamp::Idle)));
    looks.try_iter().for_each(drop);
    let began = Instant::now();
    std::thread::sleep(COUNTS);
    let (looks, time) = (looks.try_iter().count(), began.elapsed());
    // One a second, and some more because something has happened.
    assert!(looks as u64 <= time.as_secs() + 4, "{looks} looks in {time:?}");
    for agent in &agents {
        // Not `keys`: a key would close the list, and then the message is typed.
        assert_eq!(agent.file("keys"), "", "a list to choose from stands there all the time");
    }
    lock(&hub.terminals).open.values().for_each(|open| open.pty.close());
    until("all have ended", || lock(&hub.terminals).open.is_empty().then_some(()));
}

#[test]
fn the_first_message_waits_until_the_agent_does() {
    let (place, app, window) = typing();
    let hub = app.state::<Hub>();
    let (send, unsent) = channel();
    app.listen_any("first-unsent", move |event| drop(send.send(serde_json::from_str::<Value>(event.payload()).unwrap())));
    let new = |tool: &str, name: &str, first: &str| Agent::new(&window, &place, tool, name, Some(first));

    let busy = new("codex", "busy", "hello");
    for tool in ["claude", "codex"] {
        let later = new(tool, "later", "  hello\r\nthere \n");
        later.key(Lamp::Working);
        assert_eq!(later.file("keys"), "", "{tool}: it is busy");
        fs::write(later.folder.join("go"), "").unwrap();
        until("it is sent", || (later.file("sent") == "  hello\nthere\n").then_some(()));
        assert_eq!(later.file("keys"), "idle now: \x1b[200~  hello\nthere \x1b[201~\r", "{tool}");
    }
    let next = || unsent.recv_timeout(Duration::from_secs(30)).expect("the page is told");
    // What stands in the log: it is there when the page hears that a message was not sent.
    let log = || call(&window, "activity", json!({})).unwrap();
    let entry = |agent: &Agent, why: &str| json!({ "kind": "unsent", "name": "", "tool": "codex", "folder": agent.folder, "account": "", "why": why });
    let without_time = |log: Value| log.as_array().unwrap().iter().cloned().map(|mut one| {
        let at = one.as_object_mut().unwrap().remove("at").unwrap().as_i64().unwrap();
        assert!((now_ms() - at).abs() < 600_000, "{at}");
        one
    }).collect::<Vec<_>>();
    assert_eq!(log(), json!([]));
    // Idle, it says, and shows a list where Enter would install something. The user takes it away in one
    // of them.
    let [newer, opens] = ["newer", "opens"].map(|name| new("codex", name, "3 tests"));
    opens.key(Lamp::Idle);
    std::thread::sleep(Duration::from_secs(3)); // for its screen to stand still, and for the message to be tried
    assert_eq!(opens.file("keys"), "");
    fs::write(opens.folder.join("go"), "").unwrap();
    until("it is sent after all", || (opens.file("sent") == "3 tests\n").then_some(()));
    assert_eq!(opens.file("keys"), "\x1b[200~3 tests \x1b[201~\r");
    assert_eq!(next(), json!({ "key": busy.key(Lamp::Working), "id": busy.id, "why": "notIdle", "text": "hello" }));
    assert_eq!(without_time(log()).last(), Some(&entry(&busy, "notIdle")));
    assert_eq!(busy.keys(), "", "never typed blind");
    assert_eq!(next(), json!({ "key": newer.key(Lamp::Idle), "id": newer.id, "why": "asking", "text": "3 tests" }), "only after all the time");
    assert_eq!(without_time(log()), [entry(&newer, "asking"), entry(&busy, "notIdle")], "one for each, and none for those that were sent");
    assert_eq!(json!(Activities::open(place.base.join("data/activity.json")).list()), log(), "it is in the app's own folder");
    assert_eq!(newer.keys(), "");
    assert_eq!(lock(&hub.terminals).open.len(), 5, "all of them stay open");

    let open = |first: &str| call(&window, "open_here", json!({ "what": { "new": { "tool": "codex", "folder": place.base, "first": first } }, "cols": 90, "rows": 30, "output": "__CHANNEL__:7" }));
    assert_eq!(open(&"x".repeat(20_001)), Err(json!("tooLong")));
    assert_eq!(lock(&hub.terminals).open.len(), 5, "before anything is started");
    let id = open(" \n").unwrap().as_u64().unwrap() as u32;
    assert!(lock(&hub.terminals).open[&id].first.is_none(), "an empty box is no message");
    assert!(unsent.try_recv().is_err());
    lock(&hub.terminals).open.values().for_each(|open| open.pty.close());
    until("all have ended", || lock(&hub.terminals).open.is_empty().then_some(()));
}

/// A message that nobody can send must not cost the user the agent that it was for: that one is ended before it goes on here.
#[test]
fn a_message_goes_along_with_an_agent_that_is_moved_here_and_one_that_is_refused_ends_nothing() {
    let (place, app, window) = typing();
    let hub = app.state::<Hub>();
    let (folder, config) = (place.base.join("work/moved"), place.base.join("config"));
    for folder in [&folder, &config.join("projects/any")] {
        fs::create_dir_all(folder).unwrap();
    }
    // Its parent does not wait for it, so it is gone as soon as it ends.
    let started = std::process::Command::new("/bin/sh").args(["-c", "sleep 60 > /dev/null 2>&1 & echo $!"]).output().unwrap();
    let pid: u32 = String::from_utf8(started.stdout).unwrap().trim().parse().unwrap();
    let runs = || std::process::Command::new("/bin/kill").args(["-0", &pid.to_string()]).output().unwrap().status.success();
    let said = json!({ "type": "user", "cwd": folder, "entrypoint": "cli", "message": { "content": "please" } });
    fs::write(config.join("projects/any/s9.jsonl"), said.to_string()).unwrap();
    let status = json!({ "pid": pid, "sessionId": "s9", "cwd": folder, "status": "idle" });
    fs::write(config.join(format!("sessions/{pid}.json")), status.to_string()).unwrap();
    until("it is on the board", || hub.session_or_past("claude:s9"));

    let go_on = |first: &str| call(&window, "open_here", json!({ "what": { "continue": { "key": "claude:s9", "shown": "", "first": first } }, "cols": 90, "rows": 30, "output": "__CHANNEL__:7" }));
    assert_eq!(go_on(&"x".repeat(20_001)), Err(json!("tooLong")));
    assert!(runs(), "it goes on where it is");
    assert!(lock(&hub.terminals).open.is_empty());
    go_on("  hello\r\nthere \n").unwrap();
    assert!(!runs(), "two programs must not write one conversation");
    let file = |name: &str| fs::read_to_string(folder.join(name)).unwrap_or_default();
    until("it is sent", || (file("sent") == "  hello\nthere\n").then_some(()));
    assert_eq!(file("keys"), "\x1b[200~  hello\nthere \x1b[201~\r", "once, and nothing else");
    lock(&hub.terminals).open.values().for_each(|open| open.pty.close());
    until("all have ended", || lock(&hub.terminals).open.is_empty().then_some(()));
}

/// A new agent has to be idle first, as nothing else says that its input line is there. One in the background has been at
/// work for long, and it can go on with that for hours.
#[test]
fn an_agent_in_the_background_gets_the_message_that_it_is_opened_with_also_while_it_works() {
    // As with the real one, what runs in the terminal says nothing of its own: the list of the agents does.
    let stand_in = TYPING_STAND_IN.replacen("echo '[]'", "cat \"$CLAUDE_CONFIG_DIR/jobs\"", 1).replacen("*crush) ;;", "*claude) ;;", 1);
    let place = place(&stand_in);
    let folder = place.base.join("work/works");
    fs::create_dir_all(&folder).unwrap();
    let job = json!([{ "id": "ab12cd34", "sessionId": "j1", "kind": "background", "state": "working", "cwd": folder, "name": "one" }]);
    fs::write(place.base.join("config/jobs"), job.to_string()).unwrap();
    let (app, window) = started();
    let hub = app.state::<Hub>();
    let key = until("it is on the board", || lock(&hub.latest).0.iter().flat_map(|s| &s.groups).flat_map(|g| &g.sessions).find(|s| s.job.is_some()).map(|s| s.key.clone()));
    let what = json!({ "continue": { "key": key, "shown": "", "first": "hello" } });
    call(&window, "open_here", json!({ "what": what, "cols": 90, "rows": 30, "output": "__CHANNEL__:7" })).unwrap();
    until("it is sent", || (fs::read_to_string(folder.join("sent")).unwrap_or_default() == "hello\n").then_some(()));
    lock(&hub.terminals).open.values().for_each(|open| open.pty.close());
    until("all have ended", || lock(&hub.terminals).open.is_empty().then_some(()));
}

/// A new tool says that it is idle with its first prompt, and draws more by itself a moment later. A text that is typed in
/// between stands there with new rows around it, and nobody can tell those from a list that the text has opened.
#[test]
fn a_first_message_waits_until_the_screen_of_the_tool_stands_still() {
    let (place, app, window) = typing();
    let hub = app.state::<Hub>();
    let new = |tool: &str, name: &str| (Instant::now(), Agent::new(&window, &place, tool, name, Some("hello")));
    let log = || call(&window, "activity", json!({})).unwrap();
    let sent = |(began, agent): &(Instant, Agent)| {
        until("it is sent", || {
            assert_eq!(log(), json!([]), "and it showed {:#?}", shows(&hub, agent.id));
            (agent.file("sent") == "hello\n").then_some(())
        });
        let time = began.elapsed();
        println!("{} got its message after {time:?}", agent.folder.strip_prefix(&place.base).unwrap().display());
        assert_eq!(agent.file("keys"), "\x1b[200~hello \x1b[201~\r", "typed once");
        time
    };
    // One after the other, so that nothing but its own word makes the board look at it.
    for tool in ["claude", "codex"] {
        sent(&new(tool, "greets"));
    }

    // What it asks can take longer than the app waits for the screen of one that is idle, and it draws again after that.
    let trusts = new("codex", "trusts");
    trusts.1.key(Lamp::Waiting);
    std::thread::sleep(STILL_LONGEST + Duration::from_secs(1));
    assert_eq!(trusts.1.file("keys"), "", "never while it asks");
    fs::write(trusts.1.folder.join("go"), "").unwrap();
    sent(&trusts);

    // One that never stops writing is no reason to say nothing to it at all.
    let time = sent(&new("codex", "spins"));
    assert!((STILL_LONGEST..FIRST_WAITS).contains(&time), "{time:?}");
    lock(&hub.terminals).open.values().for_each(|open| open.pty.close());
    until("all have ended", || lock(&hub.terminals).open.is_empty().then_some(()));
}

/// The text of a message as it is typed, and the keys that take it back.
fn typed(text: &str) -> String {
    format!("\x1b[200~{text} \x1b[201~")
}
fn taken_back(text: &str) -> String {
    "\x7f".repeat(text.chars().map(|c| if c == '\t' { 8 } else { 1 }).sum::<usize>() + 1)
}

/// The tool draws a row of its own just when the message has been typed. With the text there nobody can tell it from a
/// list that the text has opened. Without the text it is still there, so it is no such list.
#[test]
fn a_first_message_is_typed_once_more_when_the_tool_has_drawn_something_in_between() {
    let (place, app, window) = typing();
    let hub = app.state::<Hub>();
    let (send, unsent) = channel();
    app.listen_any("first-unsent", move |event| drop(send.send(event.payload().to_string())));
    // A tool can put several spaces in the place of a tab, and each of them takes a key.
    let new = |tool: &str, name: &str, text: &'static str| (Agent::new(&window, &place, tool, name, Some(text)), text);
    let agents = [new("claude", "adds", "hello"), new("codex", "adds", "hello"), new("claude", "tabs", "a\tb\tc")];
    for (agent, text) in &agents {
        until("it is sent", || {
            assert_eq!(unsent.try_recv().ok(), None, "and it showed {:#?}", shows(&hub, agent.id));
            (!agent.file("sent").is_empty()).then_some(())
        });
        assert_eq!(agent.keys(), [typed(text), taken_back(text), typed(text), "\r".into()].concat());
        assert_eq!(agent.file("sent"), text.replace('\t', "    ") + "\n", "once");
    }
    assert!(unsent.try_recv().is_err());
    assert_eq!(call(&window, "activity", json!({})), Ok(json!([])));
    lock(&hub.terminals).open.values().for_each(|open| open.pty.close());
    until("all have ended", || lock(&hub.terminals).open.is_empty().then_some(()));
}

/// A dozen points are an ordinary first message, and a tool can show all of their rows.
#[test]
fn a_first_message_of_many_rows_is_sent_and_taken_back_like_a_short_one() {
    let (place, app, window) = typing();
    let hub = app.state::<Hub>();
    let text = (1..=18).map(|n| format!("- point {n} of the task")).collect::<Vec<_>>().join("\n");
    let agents = [("claude", "box"), ("codex", "box"), ("claude", "adds"), ("codex", "adds")].map(|(tool, name)| Agent::new(&window, &place, tool, name, Some(&text)));
    for agent in &agents {
        until("it is sent", || {
            assert_eq!(call(&window, "activity", json!({})), Ok(json!([])), "and it showed {:#?}", shows(&hub, agent.id));
            (agent.file("sent") == format!("{text}\n")).then_some(())
        });
        let again = if agent.folder.ends_with("adds") { taken_back(&text) + &typed(&text) } else { String::new() };
        assert_eq!(agent.keys(), typed(&text) + &again + "\r");
    }
    lock(&hub.terminals).open.values().for_each(|open| open.pty.close());
    until("all have ended", || lock(&hub.terminals).open.is_empty().then_some(()));
}

/// Of most tools the app hears nothing, and such a one can ask something while it shows no input line. The lowest row with a
/// mark is a message from before then, and without a paste in one piece every character of a text is a key.
#[test]
fn a_tool_that_says_nothing_gets_a_text_only_where_its_input_line_is_certain() {
    let (place, app, window) = typing();
    let hub = app.state::<Hub>();
    fs::copy(place.base.join("bin/codex"), place.base.join("bin/crush")).unwrap();
    let [cursor, elsewhere, question] = ["cursor", "box", "question"].map(|name| Agent::new(&window, &place, "crush", name, None));
    let keys = [&cursor, &elsewhere, &question].map(|agent| agent.key(Lamp::Open));
    until("they are drawn", || [&cursor, &elsewhere, &question].iter().all(|agent| shows(&hub, agent.id)[0] == "> before").then_some(()));
    assert_eq!(cursor.say(&keys[0], "hello"), Ok(Value::Null));
    until("it is sent", || (cursor.file("sent") == "hello\n").then_some(()));
    for (agent, key) in [(&elsewhere, &keys[1]), (&question, &keys[2])] {
        assert_eq!(agent.say(key, "yes"), Err(json!("noLine")));
        assert_eq!(agent.keys(), "", "{:?}: no key reaches it", agent.folder);
    }
    // One that says what it does is asked by its own word, as before: see the other tests.
    let says = Agent::new(&window, &place, "codex", "box", None);
    assert_eq!(says.say(&says.key(Lamp::Idle), "hello"), Ok(Value::Null));
    lock(&hub.terminals).open.values().for_each(|open| open.pty.close());
    until("all have ended", || lock(&hub.terminals).open.is_empty().then_some(()));
}

/// The text stands there unsent, and the user presses Enter, or goes on writing. Until the tool has drawn that, its screen
/// shows the text as before. What would take the text back comes to an empty line then, and the message is sent twice.
#[test]
fn a_first_message_is_not_taken_back_once_the_user_has_pressed_a_key() {
    let (place, app, window) = typing();
    let hub = app.state::<Hub>();
    let (send, unsent) = channel();
    app.listen_any("first-unsent", move |event| drop(send.send(serde_json::from_str::<Value>(event.payload()).unwrap())));
    // One after the other, as each has to get its key before the app gives up to send the text.
    let agents = [("claude", "lags", "\r"), ("codex", "lags", "\r"), ("codex", "writes/lags", "/x")].map(|(tool, name, keys)| {
        let agent = Agent::new(&window, &place, tool, name, Some("hello"));
        until("it is on the screen", || screen::typed_alone(&shows(&hub, agent.id), "hello").then_some(()));
        agent.press(keys);
        (agent, keys)
    });
    for _ in &agents {
        let one = until("the page is told", || {
            agents.iter().for_each(|(agent, _)| assert!(agent.file("sent").len() <= "hello\n".len(), "sent twice: {:?}", agent.file("keys")));
            unsent.try_recv().ok()
        });
        assert_eq!(one["why"], "unsent");
    }
    for (agent, keys) in &agents {
        assert_eq!(agent.keys(), typed("hello") + keys);
        assert_eq!(agent.file("sent"), if *keys == "\r" { "hello\n" } else { "" });
    }
    lock(&hub.terminals).open.values().for_each(|open| open.pty.close());
    until("all have ended", || lock(&hub.terminals).open.is_empty().then_some(()));
}

/// Without a key of the user's a first message may still be taken back. What the app does not know has to count as one.
#[test]
fn what_the_terminal_of_the_page_says_by_itself_is_no_key() {
    let answers = ["\x1b[24;80R", "\x1b[?24;80R", "\x1b[?1;2c", "\x1b[>0;276;0c", "\x1b[0n", "\x1b[?2026;2$y", "\x1b[8;30;100t", "\x1b]11;rgb:1a1a/1b1b/2626\x1b\\", "\x1bP1$r0m\x1b\\"];
    for said in ["\x1b[I", "\x1b[O", "\x1b[<35;10;5M", "\x1b[<65;10;5M"].iter().chain(&answers) {
        assert!(no_key(said), "{said:?}");
    }
    let mouse = ["\x1b[<0;10;5M", "\x1b[<0;10;5m", "\x1b[M !I"];
    for key in ["\r", "x", "\x7f", "\x1b", "\x1b[A", "\x1bOA", "\x1b[3~", "\x1b[Z", "\x1b[1;2P", "\x1b\r", "\x1b[", "\x1b]", "\x1bP", "\x1b[200~I\x1b[201~", "/remote-control"].iter().chain(&mouse) {
        assert!(!no_key(key), "{key:?}");
    }
}

/// The terminal of the page tells the tool when the window comes to the front. The user has pressed nothing then.
#[test]
fn a_first_message_is_taken_back_also_when_the_window_comes_to_the_front() {
    let (place, app, window) = typing();
    let hub = app.state::<Hub>();
    for tool in ["claude", "codex"] {
        let agent = Agent::new(&window, &place, tool, "adds", Some("hello"));
        until("it is typed", || (agent.file("keys") == typed("hello")).then_some(()));
        agent.press("\x1b[O");
        agent.press("\x1b[I");
        until("it is sent", || {
            assert_eq!(call(&window, "activity", json!({})), Ok(json!([])), "and it showed {:#?}", shows(&hub, agent.id));
            (agent.file("sent") == "hello\n").then_some(())
        });
        assert_eq!(agent.keys(), [typed("hello"), "\x1b[O\x1b[I".into(), taken_back("hello"), typed("hello"), "\r".into()].concat());
    }
    lock(&hub.terminals).open.values().for_each(|open| open.pty.close());
    until("all have ended", || lock(&hub.terminals).open.is_empty().then_some(()));
}

/// However often it is tried: Enter never goes into a list that the text has opened, and what takes the text back never
/// into a question, nor into anything that the app has not typed itself.
#[test]
fn a_first_message_that_cannot_be_sent_stays_there_for_the_user() {
    let (place, app, window) = typing();
    let hub = app.state::<Hub>();
    let (send, unsent) = channel();
    app.listen_any("first-unsent", move |event| drop(send.send(serde_json::from_str::<Value>(event.payload()).unwrap())));
    let new = |tool: &str, name: &str, first: &str| (Agent::new(&window, &place, tool, name, Some(first)), first.to_string());
    let three = |text: &str| [typed(text), taken_back(text), typed(text), taken_back(text), typed(text)].concat();
    let mut agents = vec![];
    for tool in ["claude", "codex"] {
        // It opens a list whenever something stands on its input line.
        agents.push((new(tool, "always", "hello"), three("hello"), true));
        // The same one, and its input knows nothing of the key. A character is one key, however many bytes it has.
        agents.push((new(tool, "deaf", "hello 一二"), typed("hello 一二") + &taken_back("hello 一二"), true));
        // It asks after the text was typed. One only says so, the other only shows it.
        agents.push((new(tool, "reports", "hello"), typed("hello"), true));
        agents.push((new(tool, "swaps", "hello"), typed("hello"), false));
        // The user has typed something, before the app or behind it.
        agents.push((new(tool, "joins", "hello"), typed("hello"), false));
        // By chance those can be the very words of the message.
        for (name, own, keys, alone) in [("mine", "mine ", format!("mine {}", typed("hello")), false), ("same", "hello", "hello".into(), true)] {
            let agent = Agent::new(&window, &place, tool, name, None);
            agent.key(Lamp::Idle);
            agent.press(own);
            until("it is on the screen", || screen::typed_alone(&shows(&hub, agent.id), own).then_some(()));
            lock(&hub.terminals).open.get_mut(&agent.id).unwrap().first = Some(First { text: "hello".into(), since: Instant::now(), idle: None, typed: 0 });
            agents.push(((agent, "hello".into()), keys, alone));
        }
    }
    let mut told: Vec<Value> = agents.iter().map(|_| unsent.recv_timeout(Duration::from_secs(60)).expect("the page is told")).collect();
    for ((agent, text), keys, alone) in &agents {
        let name = agent.folder.strip_prefix(&place.base).unwrap().display();
        assert_eq!(screen::typed_alone(&shows(&hub, agent.id), text), *alone, "{name} shows {:#?}", shows(&hub, agent.id));
        assert_eq!(agent.keys(), *keys, "{name}");
        assert_eq!(agent.file("sent"), "", "{name}");
        let at = told.iter().position(|one| one["id"] == agent.id).unwrap_or_else(|| panic!("{name}: the page is told once"));
        let one = told.remove(at);
        assert_eq!((&one["why"], &one["text"]), (&json!("unsent"), &json!(text)), "{name}");
    }
    assert!(unsent.try_recv().is_err());
    let log = call(&window, "activity", json!({})).unwrap();
    let mut folders: Vec<&str> = log.as_array().unwrap().iter().filter(|one| one["kind"] == "unsent" && one["why"] == "unsent").map(|one| one["folder"].as_str().unwrap()).collect();
    folders.sort();
    folders.dedup();
    assert_eq!((folders.len(), log.as_array().unwrap().len()), (agents.len(), agents.len()), "one entry for each");
    lock(&hub.terminals).open.values().for_each(|open| open.pty.close());
    until("all have ended", || lock(&hub.terminals).open.is_empty().then_some(()));
}

/// An agent can say that it is idle while a list stands there. How long it has been idle by then says nothing about the
/// screen that comes after the list.
#[test]
fn a_first_message_waits_for_a_screen_that_stands_still_also_after_a_long_list() {
    let (place, app, window) = typing();
    let hub = app.state::<Hub>();
    let agent = Agent::new(&window, &place, "codex", "fidgets", Some("hello"));
    agent.key(Lamp::Idle);
    std::thread::sleep(STILL_LONGEST + Duration::from_secs(2));
    assert_eq!(agent.file("keys"), "", "a list to choose from stands there");
    fs::write(agent.folder.join("go"), "").unwrap();
    until("it is sent", || (agent.file("sent") == "hello\n").then_some(()));
    assert_eq!(agent.file("keys"), format!("still now: {}\r", typed("hello")));
    lock(&hub.terminals).open.values().for_each(|open| open.pty.close());
    until("all have ended", || lock(&hub.terminals).open.is_empty().then_some(()));
}

/// The app sees that the screen stands still, and types a moment later. In between the tool can close its list and begin to
/// draw.
#[test]
fn a_first_message_is_not_typed_once_the_tool_has_written_after_it_stood_still() {
    let (place, app, window) = typing();
    let hub = app.state::<Hub>();
    let agent = Agent::new(&window, &place, "codex", "opens", None);
    agent.key(Lamp::Idle);
    let wrote = || hub.with_terminal(agent.id, |open| lock(&open.written).wrote).unwrap();
    let (stood, mut typed_times) = (wrote(), 0);
    fs::write(agent.folder.join("go"), "").unwrap();
    until("the list is gone", || shows(&hub, agent.id).iter().any(|row| row.contains("? for help")).then_some(()));
    assert_eq!(say_to(&hub, agent.id, "hello", Some((&mut typed_times, Some(stood)))), Err("noLine"));
    assert_eq!((typed_times, agent.keys().as_str()), (0, ""), "nothing was typed");
    agent.press("\x7f");
    until("the line is empty again", || screen::typed_alone(&shows(&hub, agent.id), "!").eq(&false).then_some(()));
    assert_eq!(say_to(&hub, agent.id, "hello", Some((&mut typed_times, Some(wrote())))), Ok(()), "it has stood still since");
    assert_eq!((typed_times, agent.file("sent").as_str()), (1, "hello\n"));
    lock(&hub.terminals).open.values().for_each(|open| open.pty.close());
    until("all have ended", || lock(&hub.terminals).open.is_empty().then_some(()));
}

/// The user has said that it may end. A tool that takes its time for that still reads its keys.
#[test]
fn no_first_message_is_typed_while_its_terminal_or_the_app_ends() {
    let (place, app, window) = typing();
    let hub = app.state::<Hub>();
    let new = |name: &str| Agent::new(&window, &place, "codex", name, Some("hello"));
    let go = |agent: &Agent| fs::write(agent.folder.join("go"), "").unwrap();
    // Each of the first two is idle for the first time only when its end has begun.
    let [closed, kept] = ["stays/later", "later"].map(new);
    for agent in [&closed, &kept] {
        agent.key(Lamp::Working);
    }
    // Only this terminal ends, and the app goes on. It takes some seconds, and that is long enough for a message.
    lock(&hub.terminals).open[&closed.id].close();
    go(&closed);
    until("it is gone in the end", || (!lock(&hub.terminals).open.contains_key(&closed.id)).then_some(()));
    assert_eq!(closed.file("keys"), "idle now: ");

    let late = new("whole");
    until("it is typed, and does not show yet", || (late.file("keys") == typed("hello")).then_some(()));
    hub.updates.store(true, Ordering::SeqCst);
    for agent in [&kept, &late] {
        go(agent);
    }
    kept.key(Lamp::Idle);
    until("it would have been sent", || screen::typed_alone(&shows(&hub, late.id), "hello").then_some(()));
    std::thread::sleep(Duration::from_secs(3)); // for a screen that stands still, and for a try
    assert_eq!([&kept, &late].map(|agent| agent.file("keys")), ["idle now: ".into(), typed("hello")]);

    // The new version could not be put in place, so the app stays.
    update::stay(&hub);
    until("it is sent after all", || (kept.file("sent") == "hello\n").then_some(()));
    assert_eq!(kept.file("keys"), format!("idle now: {}\r", typed("hello")));
    lock(&hub.terminals).open.values().for_each(|open| open.pty.close());
    until("all have ended", || lock(&hub.terminals).open.is_empty().then_some(()));
}

/// An agent in another terminal app. It ends with the test, however that ends.
struct Outside(std::process::Child);

impl Drop for Outside {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// The computer that runs this can have other agents that are idle, and those are on no list of the app either.
#[test]
fn agents_in_a_terminal_here_that_are_idle_for_long_are_listed_and_none_is_closed() {
    let place = place(RESTING_STAND_IN);
    fs::write(place.base.join("bin/codex"), RESTING_STAND_IN).unwrap();
    let (app, window) = started();
    let hub = app.state::<Hub>();
    let (send, told) = channel();
    app.listen_any("auto", move |event| drop(send.send(serde_json::from_str::<Value>(event.payload()).unwrap()["idle"].clone())));
    let list = || call(&window, "get_auto", json!({})).unwrap()["idle"].clone();
    let now = || {
        auto::look(app.handle());
        list()
    };
    assert_eq!(now(), json!([]));

    // None of these is for the list, and each is what it is for longer than the others.
    let others = ["busy", "asks"].map(|name| Agent::new(&window, &place, "claude", name, None));
    others[0].key(Lamp::Working);
    others[1].key(Lamp::Waiting);
    let outside = Outside(std::process::Command::new("/bin/sleep").arg("120").spawn().unwrap());
    let status = json!({ "pid": outside.0.id(), "sessionId": "outside", "cwd": place.base, "status": "idle" });
    fs::write(place.base.join(format!("config/sessions/{}.json", outside.0.id())), status.to_string()).unwrap();
    until("the one in another terminal app is on the board", || hub.session("claude:outside").filter(|s| s.lamp() == Lamp::Idle));
    let plain = |name: &str| {
        let folder = place.base.join("work").join(name);
        fs::create_dir_all(&folder).unwrap();
        call(&window, "open_here", json!({ "what": { "shell": { "folder": folder } }, "cols": 90, "rows": 30, "output": "__CHANNEL__:7" })).unwrap().as_u64().unwrap() as u32
    };
    let shell = plain("shell");
    until("a plain terminal is on the board", || hub.session(&format!("shell:{shell}")));

    let agents = [("claude", "one"), ("claude", "command"), ("codex", "two")].map(|(tool, name)| Agent::new(&window, &place, tool, name, None));
    let by_hand = plain("by-hand");
    call(&window, "terminal_type", json!({ "id": by_hand, "text": format!("CLAUDE_CONFIG_DIR='{0}/config' '{0}/claude'\n", place.base.display()) })).unwrap();
    let by_hand = until("one that was started by hand", || hub.session_in(by_hand).filter(|s| s.lamp() == Lamp::Idle));
    let [one, command, two] = agents.each_ref().map(|agent| agent.key(Lamp::Idle));

    // To the millisecond, and only as the tool itself says.
    let s = hub.session(&one).unwrap();
    let (since, pid) = (s.since.unwrap(), s.pid.unwrap());
    let long = |s: &Session| auto::idle_long(s, since + auto::IDLE_LONG);
    assert_eq!((auto::idle_long(&s, since + auto::IDLE_LONG - 1), long(&s)), (None, Some((since, pid))));
    for status in [Status::Busy, Status::Shell, Status::Waiting, Status::Blocked, Status::Open, Status::Unknown] {
        assert_eq!(long(&Session { status, ..s.clone() }), None, "{status:?}");
    }
    let not = [Session { terminal: None, ..s.clone() }, Session { since: None, ..s.clone() }, Session { pid: None, ..s.clone() }, Session { subagent_running: 1, ..s.clone() }];
    assert_eq!(not.each_ref().map(long), [None; 4], "elsewhere, for nobody knows how long, without a program, and with subagents at work");

    let big = |one: &Value| one["mb"].as_u64().unwrap() >= 60;
    // The names of what runs below its shell, and none of a shell or of what was typed there.
    let runs = |one: &Value| one["runs"] == json!(["dd", "sleep"]);
    let listed = until("all of them are listed", || Some(now()).filter(|list| list.as_array().unwrap().len() >= 4 && list.as_array().unwrap().iter().any(|one| big(one) && runs(one))));
    let listed = listed.as_array().unwrap();
    let keys: HashSet<&str> = listed.iter().map(|one| one["key"].as_str().unwrap()).collect();
    assert_eq!(keys, HashSet::from([&*one, &*command, &*two, &*by_hand.key]));
    assert!(listed.windows(2).all(|two| two[0]["since"].as_i64() <= two[1]["since"].as_i64()), "the longest first: {listed:?}");
    for idle in listed {
        let key = idle["key"].as_str().unwrap();
        assert_eq!(idle["since"], json!(hub.session(key).unwrap().since));
        assert_eq!((runs(idle), idle["runs"] == json!([]), big(idle)), (key == command, key != command, key == command), "{idle}");
    }

    // The page hears of it, but only when something has changed.
    let mut news = vec![];
    until("the page has been told all of that", || {
        news.extend(told.try_iter());
        (news.last() == Some(&list())).then_some(())
    });
    assert!(news.windows(2).all(|two| two[0] != two[1]), "{news:?}");
    // From here on nobody asks for a look: the app looks by itself. It has closed none, and the user closes one.
    assert_eq!(lock(&hub.terminals).open.len(), 7);
    call(&window, "stop", json!({ "key": one, "remove": false, "force": false, "window": false })).unwrap();
    until("the user has closed one", || hub.session(&one).is_none().then_some(()));
    let mut lists = std::iter::from_fn(|| told.recv_timeout(SLOW_REFRESH + Duration::from_secs(30)).ok());
    assert!(lists.any(|list| list.as_array().unwrap().len() == 3 && !list.as_array().unwrap().iter().any(|idle| idle["key"] == json!(one))), "it is off the list");
    assert_eq!(lock(&hub.terminals).open.len(), 6, "and the others go on");
    lock(&hub.terminals).open.values().for_each(|open| open.pty.close());
    until("all have ended", || lock(&hub.terminals).open.is_empty().then_some(()));
}

/// What a stand-in for Claude Code writes when it begins to do something else.
fn says(place: &Place, s: &Session, status: &str) {
    let text = json!({ "pid": s.pid, "sessionId": s.session_id, "cwd": s.cwd, "status": status }).to_string();
    fs::write(place.base.join(format!("config/sessions/{}.json", s.pid.unwrap())), text).unwrap();
}

/// The app with a line that counts only what works in the terminals of this app, on a computer that is as full as the
/// test says. What else runs on the real one changes nothing.
struct Lined {
    place: Place,
    app: App<MockRuntime>,
    window: WebviewWindow<MockRuntime>,
    load: Arc<Mutex<Load>>,
    /// The time that its schedules go by, in seconds since 1970. It stands still until the test says something else.
    clock: Arc<AtomicI64>,
    /// The other clock, that nobody can set. It goes on with `goes_on_until`, and not while the computer sleeps.
    steady: Arc<AtomicI64>,
    /// So many more times the app hears whether a folder is there that is on the slow disk. Then that disk does not
    /// answer any more, until the test says something else. It has the folders "slow" and all that is in one.
    answers: Arc<Mutex<usize>>,
    /// So many threads of the app wait for an answer of it.
    asks: Arc<AtomicUsize>,
    /// The notifications that the app has shown: the id and the title of each, the oldest first.
    told: Arc<Mutex<Vec<(String, String)>>>,
}

/// The time of a day that no calendar has: see `Lined::with`.
const fn at(hour: i64, minute: i64) -> i64 {
    (20_000 * 24 + hour) * 3600 + minute * 60
}

impl Lined {
    fn new(claude: &str) -> Self {
        Lined::with(claude, &[])
    }
    /// With these schedules from before, on and tried, each for a folder of its name. It is 08:56 when the app starts, on
    /// a computer in London without summer time.
    fn with(claude: &str, schedules: &[(&str, Value)]) -> Self {
        Lined::after(claude, schedules, None)
    }
    /// The same, and their file was last written then.
    fn after(claude: &str, schedules: &[(&str, Value)], written: Option<i64>) -> Self {
        let place = place(claude);
        let saved: Vec<Value> = schedules.iter().zip(1..).map(|((name, more), id)| planned(&place, name, json!({ "id": id, "on": true, "tried": true }), more)).collect();
        fs::create_dir_all(place.base.join("data")).unwrap();
        fs::write(place.base.join("data/schedules.json"), json!(saved).to_string()).unwrap();
        let clock = Arc::new(AtomicI64::new(at(8, 56)));
        let time = clock.clone();
        let local = |secs: i64| {
            let (days, minutes) = (secs.div_euclid(86_400), secs.rem_euclid(86_400) / 60);
            Local { year: days as i32, month: 1, day: 1, hour: (minutes / 60) as u8, minute: (minutes % 60) as u8, weekday: ((days + 4) % 7) as u8 }
        };
        fs::write(place.base.join("bin/codex"), claude).unwrap();
        let load = Arc::new(Mutex::new(Load { cpu: Some(10.0), mem: 10.0, pressure: None }));
        let now = load.clone();
        let meter = move || {
            let now = now.clone();
            Box::new(move || *lock(&now)) as auto::Meter
        };
        let working = |board: &Snapshot| board.groups.iter().flat_map(|g| &g.sessions).filter(|s| s.terminal.is_some() && s.lamp() == Lamp::Working).count();
        let answers = Arc::new(Mutex::new(usize::MAX));
        let asks = Arc::new(AtomicUsize::new(0));
        let (left, waits) = (answers.clone(), asks.clone());
        let answers_now = move || {
            let mut left = lock(&left);
            let one = *left > 0;
            *left -= usize::from(one);
            one
        };
        let is_dir = move |folder: &Path| {
            if folder.components().any(|part| part.as_os_str() == "slow") {
                waits.fetch_add(1, Ordering::SeqCst);
                while !answers_now() {
                    std::thread::sleep(Duration::from_millis(5));
                }
                waits.fetch_sub(1, Ordering::SeqCst);
            }
            folder.is_dir()
        };
        let mut app = with_hub(mock_builder()).build(mock_context(noop_assets())).unwrap();
        let clock_now = Box::new(move || time.load(Ordering::SeqCst));
        let steady = Arc::new(AtomicI64::new(0));
        let goes_on = steady.clone();
        let steady_now = Box::new(move || goes_on.load(Ordering::SeqCst));
        let told = Arc::new(Mutex::new(vec![]));
        let tells = told.clone();
        let notify = move |id: &str, title: &str, _: &str| lock(&tells).push((id.to_string(), title.to_string()));
        start_with(&mut app, installed, auto::Around { working, meter: Box::new(meter), clock: clock_now, steady: steady_now, local, is_dir: Box::new(is_dir), written: Box::new(move |_| written), notify: Box::new(notify) }).unwrap();
        let window = tauri::WebviewWindowBuilder::new(&app, "main", Default::default()).build().unwrap();
        Lined { place, app, window, load, clock, steady, answers, asks, told }
    }
    /// The slow disk answers so many more questions, and then no more.
    fn disk(&self, answers: usize) {
        *lock(&self.answers) = answers;
    }
    /// The slow disk answers again, and every run that was on its way has come to its end. One that was given up asks on
    /// until then, however late its thread has its turn. It would take an answer that is meant for the next run, and as
    /// long as it is there no other one of its schedule is due.
    fn disk_is_back(&self) {
        self.disk(usize::MAX);
        until("no run is on its way", || lock(&self.hub().line).comes.is_empty().then_some(()));
    }
    /// The app waits for an answer of the slow disk, or will at its next question.
    fn hangs(&self) -> Option<()> {
        (*lock(&self.answers) == 0).then_some(())
    }
    /// So many threads of the app wait for the slow disk now.
    fn asks(&self, count: usize) {
        until("the disk is asked", || (self.asks.load(Ordering::SeqCst) == count).then_some(()));
    }
    fn hub(&self) -> State<'_, Hub> {
        self.app.state()
    }
    fn set(&self, patch: Value) {
        call(&self.window, "set_settings", json!({ "patch": patch })).unwrap();
    }
    fn folder(&self, name: &str) -> PathBuf {
        let folder = self.place.base.join("work").join(name);
        fs::create_dir_all(&folder).unwrap();
        folder
    }
    /// What the page asks for when the user starts one in this folder. `line`: what they have said to the question.
    fn ask(&self, name: &str, more: Value, line: Option<bool>) -> Result<Value, Value> {
        let mut new = json!({ "tool": "claude", "folder": self.folder(name) });
        new.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        call(&self.window, "open_here", json!({ "what": { "new": new }, "cols": 90, "rows": 30, "output": "__CHANNEL__:7", "line": line }))
    }
    /// An agent that works, and the limit is one.
    fn full(&self) -> Agent<'_> {
        self.set(json!({ "mostWorking": 1 }));
        let agent = Agent::new(&self.window, &self.place, "claude", "busy", None);
        agent.key(Lamp::Working);
        agent
    }
    /// It has nothing more to do.
    fn rests(&self, agent: &Agent) {
        says(&self.place, &self.hub().session_in(agent.id).unwrap(), "idle");
    }
    fn auto(&self) -> Value {
        call(&self.window, "get_auto", json!({})).unwrap()
    }
    /// The names of the folders of those that wait, in the order of the line.
    fn waits(&self) -> Vec<String> {
        self.auto()["queue"].as_array().unwrap().iter().map(|one| last(&one["folder"])).collect()
    }
    /// The user takes all of them out of it.
    fn empties_line(&self) {
        for one in self.auto()["queue"].as_array().unwrap() {
            call(&self.window, "queue_remove", json!({ "id": one["id"] })).unwrap();
        }
    }
    fn is_open(&self, name: &str) -> Option<u32> {
        lock(&self.hub().terminals).open.iter().find(|(_, open)| open.folder.ends_with(name)).map(|(id, _)| *id)
    }
    /// The app has had the time to start one, and has not done it.
    fn stays(&self) {
        let (open, waits) = (lock(&self.hub().terminals).last, self.waits());
        for _ in 0..4 {
            assert!(self.hub().look_now(BOARD_MUST_LOOK));
        }
        assert_eq!((lock(&self.hub().terminals).last, self.waits()), (open, waits));
    }
    /// What the log has of this kind, the oldest first: the name of the folder, and why.
    fn log(&self, kind: &str) -> Vec<(String, String)> {
        let log = call(&self.window, "activity", json!({})).unwrap();
        log.as_array().unwrap().iter().rev().filter(|one| one["kind"] == kind).map(|one| (last(&one["folder"]), one["why"].as_str().unwrap().to_string())).collect()
    }
    fn end(&self) {
        lock(&self.hub().terminals).open.values().for_each(Open::close);
        until("all have ended", || lock(&self.hub().terminals).open.is_empty().then_some(()));
    }
    /// The next moment that the app sees is this one. If that is far away, the computer has slept. What the app does then
    /// is done, but for what it leaves to other threads: the start of a run, and what it writes down.
    fn sleeps_until(&self, time: i64) {
        self.clock.store(time, Ordering::SeqCst);
        until("the app has looked at the clock", || {
            assert!(self.hub().look_now(BOARD_MUST_LOOK));
            (self.hub().planned.looked.load(Ordering::SeqCst) == time).then_some(())
        });
        // It says so before it goes on with what it has seen. The next look at the board begins after all that.
        assert!(self.hub().look_now(BOARD_MUST_LOOK));
    }
    /// The time goes on until this moment, and the app looks at the clock by itself, as often as it has to.
    fn goes_on_until(&self, time: i64) {
        let now = self.clock.load(Ordering::SeqCst);
        (now + 60..=time).step_by(60).for_each(|time| {
            self.steady.fetch_add(60, Ordering::SeqCst);
            self.sleeps_until(time);
        });
        assert_eq!(self.clock.load(Ordering::SeqCst), time);
    }
    /// The user saves a new schedule for a folder of this name.
    fn plan(&self, name: &str, more: Value) -> Result<Value, Value> {
        call(&self.window, "schedule_put", json!({ "schedule": planned(&self.place, name, json!({}), &more) }))
    }
    /// The user changes something of one.
    fn change(&self, id: u64, more: Value) -> Result<Value, Value> {
        let mut schedule = self.schedule(id);
        for view in ["next", "open"] {
            schedule.as_object_mut().unwrap().remove(view);
        }
        schedule.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        call(&self.window, "schedule_put", json!({ "schedule": schedule }))
    }
    fn schedule(&self, id: u64) -> Value {
        let all = call(&self.window, "schedules", json!({})).unwrap();
        all.as_array().unwrap().iter().find(|one| one["id"] == id).cloned().unwrap_or(Value::Null)
    }
    /// "Run now", or "Try now".
    fn run(&self, id: u64) -> Result<Value, Value> {
        call(&self.window, "schedule_run", json!({ "id": id }))
    }
    /// The same, and the test goes on meanwhile.
    fn runs(&self, id: u64) -> std::thread::JoinHandle<Result<(), &'static str>> {
        let app = self.app.handle().clone();
        std::thread::spawn(move || auto::schedule_run(app, id))
    }
    /// What the list says that became of it the last time, and why.
    fn ran(&self, id: u64) -> String {
        let ran = &self.schedule(id)["last"];
        format!("{} {}", ran["how"].as_str().unwrap_or("never"), ran["why"].as_str().unwrap_or_default()).trim_end().to_string()
    }
    /// How many terminals there have been.
    fn opened(&self) -> u32 {
        lock(&self.hub().terminals).last
    }
}

/// A schedule as the page saves it: every day at nine.
fn planned(place: &Place, name: &str, state: Value, more: &Value) -> Value {
    let folder = place.base.join("work").join(name);
    fs::create_dir_all(&folder).unwrap();
    let mut schedule = json!({ "id": 0, "name": format!("My {name}"), "tool": "claude", "folder": folder, "account": null, "first": "go on", "phone": false, "when": { "kind": "daily", "at": 540 }, "on": false, "tried": false, "last": null });
    for more in [&state, more] {
        schedule.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    }
    schedule
}

fn last(folder: &Value) -> String {
    Path::new(folder.as_str().unwrap()).file_name().unwrap().to_string_lossy().into_owned()
}

fn entry(folder: &str, why: &str) -> (String, String) {
    (folder.to_string(), why.to_string())
}

#[test]
fn a_new_agent_over_the_limit_waits_and_starts_when_there_is_room() {
    let lined = Lined::new(TYPING_STAND_IN);
    let hub = lined.hub();
    let (send, opened) = channel();
    lined.app.listen_any("terminal-opened", move |event| drop(send.send(serde_json::from_str::<Value>(event.payload()).unwrap())));
    let no = |code: &str| Err(json!(code));
    lined.set(json!({ "mostWorking": 1 }));
    let first = lined.ask("busy", json!({}), None).expect("the first agent always starts").as_u64().unwrap() as u32;
    let s = until("it works", || hub.session_in(first).filter(|s| s.lamp() == Lamp::Working));

    let more = json!({ "first": "go on\n", "phone": false });
    // Nobody waits, so the next look at the board forgets why it was held. The page asks again then too.
    let auto = until("the page can say why", || {
        assert_eq!(lined.ask("next", more.clone(), None), no("held"));
        Some(lined.auto()).filter(|auto| auto["held"] == "most")
    });
    assert_eq!((&auto["queue"], &auto["working"], &auto["load"]), (&json!([]), &json!(1), &Value::Null), "nothing has happened");
    // What is wrong with it is said at once, and not when its turn comes.
    for line in [None, Some(true)] {
        assert_eq!(lined.ask("next", json!({ "folder": "/nope" }), line), no("noFolder"));
        assert_eq!(lined.ask("next", json!({ "tool": "nothing" }), line), no("notInstalled"));
        assert_eq!(lined.ask("next", json!({ "account": "nobody" }), line), no("noAccount"));
        assert_eq!(lined.ask("next", json!({ "first": "x".repeat(20_001) }), line), no("tooLong"));
    }
    assert_eq!(lined.waits(), [""; 0]);

    let before = now_ms();
    assert_eq!(lined.ask("next", more, Some(true)), no("queued"));
    assert_eq!(lined.ask("after", json!({ "tool": "codex" }), Some(true)), no("queued"));
    let queue = lined.auto()["queue"].clone();
    let since = queue[0]["since"].as_i64().unwrap();
    assert!((before..=now_ms()).contains(&since));
    assert_eq!(queue[0], json!({ "id": 1, "tool": "claude", "folder": lined.folder("next"), "account": null, "since": since, "why": "most", "schedule": null, "phone": false, "first": "go on" }));
    assert_eq!((&queue[1]["id"], &queue[1]["tool"], queue[1].get("first")), (&json!(2), &json!("codex"), None));
    lined.stays();
    assert_eq!(lined.log("started"), []);

    // A plain terminal and an older conversation are no new agents, and wait for nobody.
    let shell = call(&lined.window, "open_here", json!({ "what": { "shell": { "folder": lined.place.base } }, "cols": 90, "rows": 30, "output": "__CHANNEL__:7" }));
    assert_eq!(shell, Ok(json!(2)));

    says(&lined.place, &s, "idle");
    let view = opened.recv_timeout(Duration::from_secs(20)).expect("the page hears of it");
    assert_eq!(view, json!({ "id": 3, "key": null, "tool": "claude", "folder": lined.folder("next"), "cols": 100, "rows": 30 }));
    let sent = || fs::read_to_string(lined.folder("next").join("sent")).unwrap_or_default();
    until("its first message is sent", || (sent() == "go on\n").then_some(()));
    until("the other one follows", || lined.is_open("after"));
    until("nobody waits any more", || lined.waits().is_empty().then_some(()));
    until("both are in the log", || (lined.log("started").len() == 2).then_some(()));
    assert_eq!(lined.log("started"), [entry("next", "queue"), entry("after", "queue")], "one for each");
    assert_eq!(lock(&hub.terminals).open.len(), 4, "and nothing was closed for it");
    until("nothing is held then", || (lined.auto()["held"] == Value::Null).then_some(()));
    lined.end();
}

/// Two that wait for the same folder are told apart by it, in one row.
#[test]
fn the_line_shows_how_a_first_message_begins() {
    let begins = |text: &str| auto::beginning(text);
    for nothing in ["", " \n\t ", "\x1b\x07", "\u{3000}"] {
        assert_eq!(begins(nothing), None, "{nothing:?}");
    }
    assert_eq!(begins("  mend\r\n\r\n\tthe \u{3000} shop\n").as_deref(), Some("mend the shop"));
    assert_eq!(begins("a \x1b[31mred\x07 word").as_deref(), Some("a [31mred word"), "no command for a terminal, as it is typed");
    // Characters and not bytes, and no character is cut in two.
    for one in ["x", "字", "🦀"] {
        assert_eq!(begins(&one.repeat(120)), Some(one.repeat(120)), "all of it");
        assert_eq!(begins(&one.repeat(121)), Some(format!("{}…", one.repeat(119))), "it says that there is more");
        assert_eq!(begins(&format!("{}  \n ", one.repeat(120))), Some(one.repeat(120)), "white space is no more");
    }
    assert_eq!(begins(&"word ".repeat(4_000)).map(|text| text.chars().count()), Some(120));
}

#[test]
fn the_user_can_start_one_of_the_line_at_once_or_take_it_out() {
    let lined = Lined::new(RESTING_STAND_IN);
    let hub = lined.hub();
    let _works = lined.full();
    for name in ["one", "two", "three"] {
        assert_eq!(lined.ask(name, json!({}), Some(true)), Err(json!("queued")));
    }
    let on = |command: &str, id: u64| call(&lined.window, command, json!({ "id": id }));
    assert_eq!(on("queue_start", 2), Ok(Value::Null));
    assert!(lined.is_open("two").is_some(), "in spite of the limit");
    assert_eq!(on("queue_start", 2), Err(json!("gone")), "a second click");
    assert_eq!(on("queue_remove", 1), Ok(Value::Null));
    assert_eq!(on("queue_remove", 1), Ok(Value::Null), "nor does this do anything twice");
    assert_eq!(on("queue_start", 1), Err(json!("gone")));
    assert_eq!(lined.waits(), ["three"]);

    // One that cannot be opened keeps its place: the user has heard of it, and what they wrote is not lost.
    fs::remove_dir(lined.folder("three")).unwrap();
    assert_eq!(on("queue_start", 3), Err(json!("noFolder")));
    assert_eq!(lined.auto()["queue"][0]["id"], 3);
    lined.folder("three");
    assert_eq!(on("queue_start", 3), Ok(Value::Null));
    assert_eq!(lined.waits(), [""; 0]);

    assert!(lined.ask("four", json!({}), Some(false)).is_ok(), "the user has said that it starts all the same");
    assert_eq!(lock(&hub.terminals).open.len(), 4);
    assert!(lined.is_open("one").is_none());
    assert_eq!(call(&lined.window, "activity", json!({})), Ok(json!([])), "the app has done nothing by itself");
    lined.end();
}

/// What the user has written for it can be long, and nobody else has it.
#[test]
fn one_that_cannot_start_any_more_keeps_its_row_and_the_next_one_starts() {
    let lined = Lined::with(TYPING_STAND_IN, &[("nightly", json!({ "on": false }))]);
    let works = lined.full();
    for name in ["gone", "next"] {
        assert_eq!(lined.ask(name, json!({ "first": "hello" }), Some(true)), Err(json!("queued")));
    }
    fs::remove_dir(lined.folder("gone")).unwrap();
    lined.rests(&works);
    until("the next one starts", || lined.is_open("next"));
    until("both are in the log", || (lined.log("started").len() + lined.log("skipped").len() == 2).then_some(()));
    assert_eq!((lined.log("skipped"), lined.log("started")), (vec![entry("gone", "noFolder")], vec![entry("next", "queue")]));
    let row = || lined.auto()["queue"][0].clone();
    assert_eq!((lined.waits(), &row()["failed"], &row()["first"]), (vec!["gone".to_string()], &json!("noFolder"), &json!("hello")));

    // The app does not try it again by itself, also when its folder is back, and it holds up nobody.
    lined.folder("gone");
    lined.set(json!({ "mostWorking": 0, "holdBusy": true }));
    assert_eq!((lined.run(1), lined.ran(1)), (Ok(Value::Null), "started".into()), "there is room, and nobody waits for it");
    std::thread::sleep(Duration::from_millis(1_000)); // longer than between two starts
    lined.stays();
    assert_eq!((lined.waits(), lined.log("skipped").len()), (vec!["gone".to_string()], 1));
    // The user can, and what stands in the way now is what the row says.
    let start = || call(&lined.window, "queue_start", json!({ "id": row()["id"] }));
    let shell = lined.place.base.join("bin/zsh"); // through which the app starts it
    fs::rename(&shell, lined.place.base.join("away")).unwrap();
    assert_eq!((start(), &row()["failed"]), (Err(json!("failed")), &json!("failed")));
    fs::rename(lined.place.base.join("away"), &shell).unwrap();
    assert_eq!((start(), lined.waits()), (Ok(Value::Null), vec![]));
    until("its first message is sent", || (fs::read_to_string(lined.folder("gone").join("sent")).unwrap_or_default() == "hello\n").then_some(()));
    lined.end();
}

/// As when it is not signed in. The page that has sent the text away does not have it any more, or never had it.
#[test]
fn the_first_message_of_a_tool_that_ends_at_once_goes_back_to_the_user() {
    let lined = Lined::new(RESTING_STAND_IN);
    let (send, news) = channel();
    for name in ["first-unsent", "terminal-ended"] {
        let send = send.clone();
        lined.app.listen_any(name, move |event| drop(send.send((name, serde_json::from_str::<Value>(event.payload()).unwrap()))));
    }
    let hears = || news.recv_timeout(Duration::from_secs(20)).expect("the page hears of it");
    let works = lined.full();
    assert_eq!(lined.ask("sign-in", json!({ "first": "mend it\nplease" }), Some(true)), Err(json!("queued")));
    lined.rests(&works);
    let (name, told) = hears();
    assert_eq!((name, &told["id"], &told["why"], &told["text"]), ("first-unsent", &json!(2), &json!("ended"), &json!("mend it\nplease")));
    assert_eq!(hears(), ("terminal-ended", json!(2)), "the text comes first, so it is there when the page draws the end");
    until("the log says so", || (lined.log("unsent") == [entry("sign-in", "ended")]).then_some(()));

    // One that the user closes has not ended by itself, and they know it.
    let closed = lined.ask("closed", json!({ "first": "hello" }), Some(false)).unwrap();
    call(&lined.window, "terminal_close", json!({ "id": closed })).unwrap();
    assert_eq!(hears(), ("terminal-ended", closed));
    assert_eq!(lined.log("unsent").len(), 1);
    lined.end();
}

/// How full the computer is shows a moment after a start. So there is a rest after each, also when there is room for all.
#[test]
fn the_line_does_not_empty_itself_at_once_when_there_is_room_for_all() {
    let lined = Lined::new(RESTING_STAND_IN);
    let _works = lined.full();
    let names = ["one", "two", "three"];
    for name in names {
        assert_eq!(lined.ask(name, json!({}), Some(true)), Err(json!("queued")));
    }
    let room = now_ms();
    lined.set(json!({ "mostWorking": 0 }));
    let times = until("all have started", || {
        let log = call(&lined.window, "activity", json!({})).unwrap();
        let times: Vec<i64> = log.as_array().unwrap().iter().rev().filter(|one| one["kind"] == "started").map(|one| one["at"].as_i64().unwrap() - room).collect();
        (times.len() == names.len()).then_some(times)
    });
    // An entry can be late on a computer that is slow, but never early. So each one is measured from the beginning, and
    // not from the one before.
    assert!(times.iter().zip(0..).all(|(time, before)| *time >= before * 700), "{times:?}");
    let mut opened = names.map(|name| lined.is_open(name).unwrap());
    let in_line = opened;
    opened.sort();
    assert_eq!(opened, in_line, "whoever has waited longest comes first");
    lined.end();
}

/// It has nothing to do yet, and says so. Without this, a limit of one would let in everyone who waits.
#[test]
fn a_new_agent_counts_as_one_that_works_for_its_first_seconds() {
    const COUNTS: Duration = Duration::from_millis(1_500);
    let lined = Lined::new(RESTING_STAND_IN);
    let hub = lined.hub();
    lined.set(json!({ "mostWorking": 1 }));
    let first = lined.ask("first", json!({}), None).unwrap().as_u64().unwrap() as u32;
    until("it is idle", || hub.session_in(first).filter(|s| s.lamp() == Lamp::Idle));
    // As if it were opened now, however long that has taken.
    let began = Instant::now();
    lock(&hub.terminals).open.get_mut(&first).unwrap().since = began;
    loop {
        let before = began.elapsed();
        let said = lined.ask("second", json!({}), None);
        if said.is_ok() {
            assert!(began.elapsed() >= COUNTS, "after {:?}", began.elapsed());
            break;
        }
        assert_eq!(said, Err(json!("held")));
        assert!(before < COUNTS, "it does not count for ever: {before:?}");
    }
    for name in ["third", "fourth"] {
        assert_eq!(lined.ask(name, json!({}), Some(true)), Err(json!("queued")));
    }
    let since = ["second", "third", "fourth"].map(|name| {
        let id = until("it starts", || lined.is_open(name));
        hub.with_terminal(id, |open| open.since).unwrap()
    });
    assert!(since.windows(2).all(|two| two[1] - two[0] >= COUNTS), "each of the line has the place for itself first: {since:?}");
    lined.end();
}

/// There is nobody to ask when the app starts one by itself.
#[test]
fn an_agent_that_the_app_starts_by_itself_waits_in_the_line_without_a_question() {
    let lined = Lined::with(RESTING_STAND_IN, &[("busy", json!({})), ("later", json!({})), ("nope", json!({ "folder": "/nope" }))]);
    let hub = lined.hub();
    assert_eq!(lined.run(1), Ok(Value::Null));
    let first = lined.is_open("busy").expect("the first one always starts");
    lined.set(json!({ "mostWorking": 1 }));
    until("it works", || hub.session_in(first).filter(|s| s.lamp() == Lamp::Working));
    assert_eq!(lined.run(2), Ok(Value::Null));
    assert_eq!((lined.waits(), &lined.auto()["queue"][0]["why"]), (vec!["later".to_string()], &json!("most")));
    assert_eq!(lined.run(3), Err(json!("noFolder")));
    says(&lined.place, &hub.session_in(first).unwrap(), "idle");
    let second = until("it starts", || lined.is_open("later"));
    let by = |id: u32| hub.with_terminal(id, |open| open.by);
    assert_eq!((by(first), by(second)), (Ok(By::Schedule(1)), Ok(By::Schedule(2))), "whose it is, is known as long as it is open");
    lined.end();
}

/// The user has put someone in line. When there is room, what the clock starts does not take it.
#[test]
fn what_the_app_starts_by_itself_goes_to_the_end_of_the_line_also_when_there_is_room() {
    let lined = Lined::new(RESTING_STAND_IN);
    let _works = lined.full();
    assert_eq!(lined.ask("first", json!({}), Some(true)), Err(json!("queued")));
    lined.plan("second", json!({})).unwrap();
    {
        // Until this is dropped the app does not come as far as its line.
        let hub = lined.hub();
        let _still = lock(&hub.meter);
        lock(&hub.settings).set(&json!({ "mostWorking": 0 })).unwrap();
        assert_eq!(auto::room(lined.app.handle()), Ok(()));
        assert_eq!(lined.run(1), Ok(Value::Null));
        assert_eq!((lined.waits(), lined.ran(1)), (vec!["first".to_string(), "second".to_string()], "queued".into()));
    }
    until("both start", || (lined.log("started").len() == 2).then_some(()));
    assert_eq!(lined.log("started"), [entry("first", "queue"), entry("second", "queue")]);
    lined.end();
}

#[test]
fn a_schedule_can_be_on_once_the_user_has_seen_it_run() {
    let lined = Lined::new(TYPING_STAND_IN);
    let hub = lined.hub();
    let (send, opened) = channel();
    lined.app.listen_any("terminal-opened", move |event| drop(send.send(serde_json::from_str::<Value>(event.payload()).unwrap())));
    let no = |code: &str| Err(json!(code));
    assert_eq!(call(&lined.window, "schedules", json!({})), Ok(json!([])));
    assert_eq!(lined.plan("nightly", json!({ "folder": " " })), no("badFolder"));
    assert_eq!(lined.plan("nightly", json!({ "tool": "codex", "phone": true })), no("badPhone"));
    assert_eq!(lined.plan("nightly", json!({ "first": "go on\n" })).unwrap()["id"], 1);
    assert_eq!((lined.change(1, json!({ "on": true })), lined.plan("nightly", json!({ "id": 7 }))), (no("tryFirst"), no("gone")));
    assert_eq!((lined.run(7), lined.opened()), (no("gone"), 0));

    assert_eq!(lined.run(1), Ok(Value::Null));
    let folder = lined.folder("nightly");
    assert_eq!(opened.try_recv(), Ok(json!({ "id": 1, "key": null, "tool": "claude", "folder": folder, "cols": 100, "rows": 30, "schedule": 1 })), "the page knows which one it is by now");
    let one = lined.schedule(1);
    assert!((now_ms() - one["last"]["at"].as_i64().unwrap()).abs() < 60_000);
    assert_eq!((&one["last"]["how"], &one["tried"], &one["on"], &one["open"], &one["next"]), (&json!("started"), &json!(true), &json!(false), &json!(true), &Value::Null));
    assert_eq!(lined.log("started"), [entry("nightly", "schedule")]);
    assert_eq!(call(&lined.window, "activity", json!({})).unwrap()[0]["name"], "My nightly", "the log says which one it was");
    until("its first message is sent", || (fs::read_to_string(folder.join("sent")).unwrap_or_default() == "go on\n").then_some(()));

    // There is never a second one beside it, and the first one is left alone.
    assert_eq!((lined.run(1), lined.ran(1), lined.opened()), (no("open"), "started".into(), 1), "the user is told, and it still says what the last run has done");
    assert_eq!(lined.log("skipped"), []);
    assert_eq!(hub.with_terminal(1, |open| open.by), Ok(By::Schedule(1)));

    assert_eq!(lined.change(1, json!({ "on": true })).unwrap()["on"], true);
    assert_eq!(lined.schedule(1)["next"], at(9, 0) * 1000);
    let other = lined.change(1, json!({ "folder": lined.folder("other"), "on": true })).unwrap();
    assert_eq!((&other["on"], &other["tried"]), (&json!(false), &json!(false)), "nobody has seen what it does there");
    lined.end();
    until("it is known", || (lined.schedule(1)["open"] == false).then_some(()));
    assert_eq!(call(&lined.window, "schedule_remove", json!({ "id": 1 })), Ok(Value::Null));
    assert_eq!(call(&lined.window, "schedules", json!({})), Ok(json!([])));
}

#[test]
fn a_schedule_runs_at_its_minute_and_what_was_missed_never_runs() {
    let every_day = |minute: u16| json!({ "when": { "kind": "daily", "at": minute } });
    let lined = Lined::with(RESTING_STAND_IN, &[("nightly", every_day(540)), ("off", json!({ "on": false }))]);
    lined.goes_on_until(at(8, 59));
    assert_eq!((lined.opened(), lined.ran(1)), (0, "never".into()));
    lined.goes_on_until(at(9, 0));
    let id = until("it runs", || lined.is_open("nightly"));
    until("that is written down", || (lined.ran(1) == "started").then_some(()));
    until("in the log too", || (lined.log("started") == [entry("nightly", "schedule")]).then_some(()));
    // It is still there when it is due again, a little later as the user has said so in between.
    assert_eq!(lined.change(1, every_day(543)).unwrap()["on"], true);
    lined.goes_on_until(at(9, 3));
    until("that is written down", || (lined.ran(1) == "skipped open").then_some(()));
    assert_eq!((lined.opened(), lined.is_open("nightly")), (1, Some(id)), "it goes on, and there is no other one");
    lined.end();

    // The computer sleeps until the next day.
    lined.sleeps_until(at(24 + 9, 30));
    until("that is written down", || (lined.ran(1) == "missed asleep").then_some(()));
    assert_eq!((&lined.schedule(1)["last"]["at"], &lined.schedule(1)["next"]), (&json!(at(24 + 9, 3) * 1000), &json!(at(48 + 9, 3) * 1000)), "it says when it was due");
    until("in the log too", || (lined.log("missed") == [entry("nightly", "asleep")]).then_some(()));
    lined.goes_on_until(at(24 + 9, 36));
    lined.stays();
    assert_eq!((lined.opened(), lined.log("missed").len(), lined.ran(2)), (1, 1, "never".into()));
}

/// What a run needs can be on a disk that takes hours to answer. When it does at last, its minute is long gone, and until
/// then nobody waits for it: neither the others of that minute nor the next run of the same one.
#[test]
fn a_run_whose_disk_does_not_answer_is_missed_and_holds_up_no_other() {
    let every_day = |minute: u16| json!({ "when": { "kind": "daily", "at": minute } });
    let lined = Lined::with(RESTING_STAND_IN, &[("slow", every_day(540)), ("other", every_day(540))]);
    let missed = |count: usize| vec![entry("slow", "late"); count];
    lined.goes_on_until(at(8, 59));
    lined.disk(0);
    lined.goes_on_until(at(9, 0));
    until("the other one runs", || (lined.ran(2) == "started").then_some(()));
    lined.goes_on_until(at(9, 1));
    assert_eq!((lined.ran(1), lined.log("missed")), ("never".into(), vec![]), "it can still answer");
    lined.goes_on_until(at(9, 2));
    until("the user can read it, though it never answers", || (lined.ran(1) == "missed late").then_some(()));
    assert_eq!(lined.schedule(1)["last"]["at"], at(9, 0) * 1000, "it says when it was due");
    until("in the log too", || (lined.log("missed") == missed(1)).then_some(()));
    lined.change(1, every_day(545)).unwrap();
    lined.goes_on_until(at(9, 7));
    until("that was no run that is still open", || (lined.log("missed") == missed(2)).then_some(()));
    assert_eq!((lined.schedule(1)["last"]["at"].clone(), lined.log("skipped")), (json!(at(9, 5) * 1000), vec![]));
    lined.disk_is_back();
    lined.stays();

    // It can also be there at first, and be gone when the terminal is to be opened.
    lined.change(1, every_day(550)).unwrap();
    lined.goes_on_until(at(9, 9));
    lined.disk(1);
    lined.goes_on_until(at(9, 12));
    until("that is written down", || (lined.log("missed") == missed(3)).then_some(()));
    lined.disk_is_back();
    lined.stays();
    assert_eq!((lined.opened(), lined.ran(1), lined.log("missed")), (1, "missed late".into(), missed(3)));

    // One that is only a little late starts, and all is as before.
    lined.change(1, every_day(555)).unwrap();
    lined.goes_on_until(at(9, 14));
    lined.disk(0);
    lined.goes_on_until(at(9, 16));
    lined.disk(usize::MAX);
    until("it runs", || (lined.ran(1) == "started").then_some(()));
    assert_eq!(lined.log("missed"), missed(3));
    lined.end();
}

/// The disk can say that the folder is there and stop when the settings in it are read, which is the last that is asked
/// before the start. Two pipes stand for these files: until somebody writes there they do not end.
#[test]
fn a_run_whose_disk_stops_at_the_last_question_is_missed() {
    let daily = |minute: u16| json!({ "when": { "kind": "daily", "at": minute } });
    let lined = Lined::with(RESTING_STAND_IN, &[("one", daily(540)), ("two", daily(545)), ("other", daily(540))]);
    let pipes = ["one/.claude", "two/.claude"].map(|name| lined.folder(name).join("settings.json"));
    pipes.iter().for_each(|pipe| assert!(std::process::Command::new("mkfifo").arg(pipe).status().unwrap().success()));
    let reads = |pipe: &PathBuf| {
        let (pipe, (send, opened)) = (pipe.clone(), channel());
        std::thread::spawn(move || send.send(fs::OpenOptions::new().write(true).open(pipe).unwrap()));
        opened.recv_timeout(Duration::from_secs(20)).expect("somebody reads the settings")
    };
    lined.goes_on_until(at(9, 0));
    let disk = reads(&pipes[0]);
    until("the other one runs", || (lined.ran(3) == "started").then_some(()));
    lined.goes_on_until(at(9, 2));
    until("the user can read it, though it never answers", || (lined.ran(1) == "missed late").then_some(()));
    drop(disk);
    lined.stays();

    // It answers when the computer has slept, and the app has not looked at the clock yet.
    lined.goes_on_until(at(9, 5));
    let disk = reads(&pipes[1]);
    lined.clock.store(at(14, 0), Ordering::SeqCst);
    drop(disk);
    until("the user can read it", || (lined.ran(2) == "missed asleep").then_some(()));
    until("in the log too", || (lined.log("missed") == [entry("one", "late"), entry("two", "asleep")]).then_some(()));
    lined.stays();
    assert_eq!(lined.opened(), 1);
    lined.end();
}

/// Its folder does not answer at all, or it has answered once and then no more. What is due later has another folder, and
/// one of them has another tool.
#[test]
fn a_run_whose_disk_does_not_answer_holds_up_none_that_is_due_later() {
    let daily = |minute: u16| json!({ "when": { "kind": "daily", "at": minute } });
    for answers in [0, 1] {
        let eleven = json!({ "when": { "kind": "daily", "at": 660 }, "tool": "codex" });
        let lined = Lined::with(RESTING_STAND_IN, &[("slow", daily(540)), ("next", daily(541)), ("ten", daily(600)), ("eleven", eleven)]);
        lined.goes_on_until(at(8, 59));
        lined.disk(answers);
        for (id, time) in [(2, at(9, 1)), (3, at(10, 0)), (4, at(11, 0))] {
            lined.goes_on_until(time);
            until("it runs at its minute", || (lined.ran(id) == "started").then_some(()));
        }
        until("the user can read it", || (lined.log("missed") == [entry("slow", "late")]).then_some(()));
        assert_eq!(lined.ran(1), "missed late");
        lined.disk_is_back();
        lined.stays();
        assert_eq!(lined.opened(), 3);
        lined.end();
    }
}

/// Five are due at one minute, and there is room for two.
#[test]
fn a_run_has_its_place_in_the_order_of_the_list_whichever_disk_answers_first() {
    let all = ["a/busy", "b/busy", "slow/three", "four", "five"].map(|name| (name, json!({})));
    let lined = Lined::with(RESTING_STAND_IN, &all);
    let hub = lined.hub();
    lined.set(json!({ "mostWorking": 2 }));
    lined.goes_on_until(at(8, 59));
    lined.disk(0);
    {
        // Until this is dropped the app does not come as far as its line. The thread that looks at the clock can stand still
        // there already, after a look at 08:59. So it is a click on "Save" that sees that it is nine: that looks too.
        let _still = lock(&hub.meter);
        lined.clock.store(at(9, 0), Ordering::SeqCst);
        lined.change(1, json!({})).unwrap();
        until("two of them wait", || ([4, 5].map(|id| lined.ran(id)) == ["queued", "queued"]).then_some(()));
        until("two start", || ([1, 2].map(|id| lined.ran(id)) == ["started", "started"]).then_some(()));
        assert_eq!((lined.opened(), lined.waits(), lined.ran(3)), (2, vec!["four".to_string(), "five".into()], "never".into()));
        lined.disk(usize::MAX);
        until("its folder is found at last", || (lined.ran(3) == "queued").then_some(()));
        assert_eq!((lined.opened(), lined.waits()), (2, ["three", "four", "five"].map(String::from).to_vec()));
        lined.empties_line();
    }
    lined.end();
}

/// The computer is full, and the folders of two runs answer when the user has put agents of their own in the line. Also a
/// "Run now" is one that they have asked for.
#[test]
fn a_run_whose_disk_answers_late_goes_behind_the_agents_of_the_user() {
    let off = json!({ "on": false });
    let later = json!({ "when": { "kind": "daily", "at": 541 } });
    let lined = Lined::with(RESTING_STAND_IN, &[("slow/one", json!({})), ("two", json!({})), ("clicked", off), ("later", later), ("slow/five", json!({}))]);
    let _works = lined.full();
    lined.goes_on_until(at(8, 59));
    lined.disk(0);
    lined.goes_on_until(at(9, 0));
    until("it waits", || (lined.ran(2) == "queued").then_some(()));
    assert_eq!((lined.ask("mine", json!({}), Some(true)), lined.run(3)), (Err(json!("queued")), Ok(Value::Null)));
    lined.goes_on_until(at(9, 1));
    until("it waits too", || (lined.ran(4) == "queued").then_some(()));
    assert_eq!(lined.waits(), ["two", "mine", "clicked", "later"]);
    lined.disk_is_back();
    until("those that were late wait", || ([1, 5].map(|id| lined.ran(id)) == ["queued", "queued"]).then_some(()));
    assert_eq!(lined.waits(), ["two", "mine", "clicked", "one", "five", "later"], "nobody goes before them, and behind them each has its place in the order of the list");
    lined.empties_line();
    lined.end();
}

/// There is room for one. It counts as one that works, and not for good.
#[test]
fn a_run_that_does_not_answer_gives_its_place_back() {
    let lined = Lined::with(RESTING_STAND_IN, &[("slow", json!({})), ("next", json!({}))]);
    lined.set(json!({ "mostWorking": 1 }));
    lined.goes_on_until(at(8, 59));
    lined.disk(1);
    lined.goes_on_until(at(9, 0));
    until("the other one waits", || (lined.ran(2) == "queued").then_some(()));
    lined.asks(1);
    lined.goes_on_until(at(9, 1));
    lined.stays();
    assert_eq!((lined.opened(), lined.waits(), lined.ask("mine", json!({}), None)), (0, vec!["next".to_string()], Err(json!("held"))));
    lined.goes_on_until(at(9, 2));
    until("it has been given up", || (lined.ran(1) == "missed late").then_some(()));
    until("the next one has the place", || (lined.ran(2) == "started").then_some(()));
    until("in the log too", || (lined.log("missed") == [entry("slow", "late")] && lined.log("started") == [entry("next", "queue")]).then_some(()));
    lined.disk_is_back();
    lined.stays();
    assert_eq!((lined.opened(), lined.log("missed").len(), lined.log("started").len()), (1, 1, 1));
    lined.end();

    // One that the user has asked for is never too late. All the same nobody has to wait for it for ever.
    lined.disk(0);
    let clicked = lined.runs(1);
    lined.asks(1);
    assert_eq!(lined.ask("mine", json!({}), None), Err(json!("held")));
    lined.goes_on_until(at(9, 5));
    assert!(lined.ask("mine", json!({}), None).is_ok());
    lined.disk(usize::MAX);
    assert_eq!((clicked.join().unwrap(), lined.ran(1)), (Ok(()), "started".into()));
    lined.end();
}

/// A thread more that waits beside the first one would be of no use to anybody.
#[test]
fn a_run_does_not_wait_for_a_disk_that_has_not_answered_the_last_one() {
    let lined = Lined::with(RESTING_STAND_IN, &[("slow", json!({}))]);
    let daily = |minute: u16| json!({ "when": { "kind": "daily", "at": minute } });
    let due = |time: i64| lined.schedule(1)["last"]["at"] == time * 1000;
    lined.goes_on_until(at(8, 59));
    lined.disk(0);
    lined.goes_on_until(at(9, 2));
    until("it is given up", || (lined.ran(1) == "missed late").then_some(()));
    for minute in [5, 10] {
        lined.change(1, daily(540 + minute as u16)).unwrap();
        lined.goes_on_until(at(9, minute));
        until("the user can read it at once", || due(at(9, minute)).then_some(()));
        assert_eq!(lined.ran(1), "missed late");
        lined.asks(1);
    }
    until("in the log too", || (lined.log("missed").len() == 3).then_some(()));

    // The user can try it all the same. Then they choose another folder, and nothing waits for the old one any more.
    let clicked = lined.runs(1);
    lined.asks(2);
    lined.change(1, json!({ "folder": lined.folder("other") })).unwrap();
    assert_eq!((lined.run(1), lined.ran(1)), (Ok(Value::Null), "started".into()));
    lined.end();
    until("it is known", || (lined.schedule(1)["open"] == false).then_some(()));
    lined.change(1, json!({ "on": true, "when": { "kind": "daily", "at": 555 } })).unwrap();
    lined.goes_on_until(at(9, 15));
    until("it runs", || (lined.opened() == 2).then_some(()));
    until("that is written down", || (lined.log("started") == [entry("other", "schedule"), entry("other", "schedule")]).then_some(()));
    lined.disk(usize::MAX);
    assert_eq!(clicked.join().unwrap(), Err("off"));
    lined.asks(0);
    lined.stays();
    assert_eq!((lined.opened(), lined.ran(1)), (2, "started".into()), "what the old ones do says nothing of it");
    lined.end();
}

/// The user has asked for a run, and its folder does not answer. There is no terminal that they could close.
#[test]
fn a_run_that_is_due_while_the_last_one_waits_for_its_disk_says_so() {
    let lined = Lined::with(RESTING_STAND_IN, &[("slow", json!({}))]);
    lined.goes_on_until(at(8, 57));
    lined.disk(0);
    let clicked = lined.runs(1);
    lined.asks(1);
    lined.goes_on_until(at(9, 0));
    until("the list says so", || (lined.ran(1) == "skipped coming").then_some(()));
    until("and the log", || (lined.log("skipped") == [entry("slow", "coming")]).then_some(()));
    assert_eq!((lined.run(1), lined.schedule(1)["open"].clone()), (Err(json!("coming")), json!(false)));
    lined.disk(usize::MAX);
    assert_eq!((clicked.join().unwrap(), lined.ran(1), lined.opened()), (Ok(()), "started".into(), 1));
    lined.end();
}

/// How long a run has waited does not change with what the clock says.
#[test]
fn a_run_is_late_also_when_the_clock_is_set_back() {
    let lined = Lined::with(RESTING_STAND_IN, &[("slow", json!({}))]);
    lined.goes_on_until(at(8, 59));
    lined.disk(0);
    lined.goes_on_until(at(9, 0));
    lined.asks(1);
    lined.sleeps_until(at(8, 0));
    lined.goes_on_until(at(8, 1));
    assert_eq!(lined.ran(1), "never", "it can still answer");
    lined.goes_on_until(at(8, 2));
    until("the user can read it", || (lined.ran(1) == "missed late").then_some(()));
    lined.disk_is_back();
    lined.stays();

    // The same when its turn in the line has come.
    let works = lined.full();
    lined.disk(2);
    lined.run(1).unwrap();
    assert_eq!(lined.waits(), ["slow"]);
    lined.rests(&works);
    lined.asks(1);
    lined.sleeps_until(at(7, 0));
    lined.goes_on_until(at(7, 2));
    lined.disk(usize::MAX);
    until("it is not in the line any more", || lined.waits().is_empty().then_some(()));
    until("the user can read it", || (lined.log("missed") == [entry("slow", "late"), entry("slow", "late")]).then_some(()));
    assert_eq!((lined.opened(), lined.ran(1)), (1, "missed late".into()));
    lined.end();
}

/// The program begins in its folder, and the system itself can wait for that. So what has happened meanwhile counts too.
#[test]
fn a_run_that_may_not_stay_is_closed_as_it_begins() {
    let lined = Lined::new(RESTING_STAND_IN);
    let (hub, app) = (lined.hub(), lined.app.handle());
    let (send, heard) = channel();
    for event in ["terminal-opened", "terminal-ended"] {
        let send = send.clone();
        lined.app.listen_any(event, move |_| send.send(event).unwrap());
    }
    let folder = lined.folder("shop").display().to_string();
    let begin = |ready: auto::Ready| {
        let new = What::New { tool: "claude".into(), folder: folder.clone(), account: None, phone: None, first: None };
        open(app, new, 100, 30, None, By::Schedule(1), ready)
    };
    assert_eq!((begin(&|_| Err("late")), lined.opened()), (Err("late"), 0), "nothing was started");

    let sessions = lined.place.base.join("config/sessions");
    let pid = || fs::read_dir(&sessions).unwrap().find_map(|file| file.unwrap().path().file_stem()?.to_str()?.parse::<u32>().ok());
    let late = |stays: bool| {
        if !stays {
            return Ok(());
        }
        until("its program runs", pid);
        Err("late")
    };
    assert_eq!(begin(&late), Err("late"));
    until("it has ended", || running(&[pid().unwrap()]).is_empty().then_some(()));

    // The app begins to leave in that moment.
    let leaves = |stays: bool| {
        hub.updates.store(stays, Ordering::SeqCst);
        Ok(())
    };
    assert_eq!(begin(&leaves), Err("updating"));
    update::stay(&hub);
    assert_eq!(lock(&hub.terminals).open.len(), 0);

    // The next one stays, and is the first that the page hears of.
    begin(&|_| Ok(())).unwrap();
    lined.end();
    assert_eq!([(); 2].map(|_| heard.recv_timeout(Duration::from_secs(20)).unwrap()), ["terminal-opened", "terminal-ended"]);
    assert_eq!(heard.try_iter().count(), 0);
}

/// Two programs must not write one conversation, also when the second click comes while the first one still opens it.
#[test]
fn a_conversation_that_is_just_being_opened_is_not_opened_again() {
    let lined = Lined::new(RESTING_STAND_IN);
    let folder = lined.place.base.join("config/projects/any");
    fs::create_dir_all(&folder).unwrap();
    let said = json!({ "type": "user", "cwd": lined.folder("shop"), "entrypoint": "cli", "message": { "content": "please" } });
    fs::write(folder.join("old-1.jsonl"), said.to_string()).unwrap();
    call(&lined.window, "past", json!({})).unwrap();
    let again = |ready: auto::Ready| open(lined.app.handle(), What::Continue { key: "past:claude:old-1".into(), account: None, shown: String::new(), first: None }, 100, 30, None, By::User, ready);
    let twice = |stays: bool| {
        if stays {
            assert_eq!(again(&|_| Ok(())), Err("isOpen"), "its program runs already");
        }
        Ok(())
    };
    assert!(again(&twice).is_ok());
    assert_eq!(again(&|_| Ok(())), Err("isOpen"));
    lined.end();
    // One that was not opened in the end is not in the way.
    let said = until("it can be opened again", || Some(again(&|stays| if stays { Err("late") } else { Ok(()) })).filter(|said| *said != Err("isOpen")));
    assert_eq!(said, Err("late"));
    assert!(again(&|_| Ok(())).is_ok());
    lined.end();
}

/// Between the look at the clock and the start, or while its turn in the line has come.
#[test]
fn a_run_over_which_the_computer_falls_asleep_is_missed() {
    let lined = Lined::with(RESTING_STAND_IN, &[("slow", json!({}))]);
    let missed = |count: usize| vec![entry("slow", "asleep"); count];
    lined.goes_on_until(at(8, 59));
    lined.disk(0);
    lined.goes_on_until(at(9, 0));
    lined.sleeps_until(at(14, 0));
    until("the user can read it", || (lined.ran(1) == "missed asleep").then_some(()));
    assert_eq!(lined.schedule(1)["last"]["at"], at(9, 0) * 1000);
    lined.disk_is_back();
    lined.stays();
    until("in the log once", || (lined.log("missed") == missed(1)).then_some(()));

    // Its disk can be awake before the app has looked at the clock.
    lined.change(1, json!({ "when": { "kind": "daily", "at": 14 * 60 + 5 } })).unwrap();
    lined.goes_on_until(at(14, 4));
    lined.disk(1);
    lined.goes_on_until(at(14, 5));
    until("its terminal is being opened", || lined.hangs());
    lined.clock.store(at(20, 0), Ordering::SeqCst);
    lined.disk_is_back();
    until("the user can read it", || (lined.schedule(1)["last"]["at"] == at(14, 5) * 1000).then_some(()));
    until("in the log once more", || (lined.log("missed") == missed(2)).then_some(()));
    lined.stays();

    let works = lined.full();
    lined.disk(2);
    lined.run(1).unwrap();
    assert_eq!((lined.waits(), lined.hangs()), (vec!["slow".to_string()], Some(())));
    lined.rests(&works);
    until("its turn has come", || (!lined.auto()["held"].is_string()).then_some(()));
    lined.stays();
    lined.clock.store(at(24 + 5, 0), Ordering::SeqCst);
    lined.disk(usize::MAX);
    until("it is not in the line any more", || lined.waits().is_empty().then_some(()));
    until("in the log a third time", || (lined.log("missed") == missed(3)).then_some(()));
    assert_eq!((lined.opened(), lined.ran(1)), (1, "missed asleep".into()));
    lined.end();
}

/// It must not start as the user opens the lid. What they have put in the line themselves does: they asked for it.
#[test]
fn a_run_that_waits_in_the_line_is_missed_when_the_computer_sleeps() {
    let lined = Lined::with(RESTING_STAND_IN, &[("one", json!({})), ("two", json!({}))]);
    let works = lined.full();
    assert_eq!(lined.ask("mine", json!({}), Some(true)), Err(json!("queued")));
    lined.goes_on_until(at(9, 0));
    until("both wait", || ([1, 2].map(|id| lined.ran(id)) == ["queued", "queued"]).then_some(()));
    lined.goes_on_until(at(9, 10));
    assert_eq!(lined.waits().len(), 3, "the computer is awake, and they wait for as long as it takes");
    lined.sleeps_until(at(24 + 8, 30));
    assert_eq!(lined.waits(), ["mine"]);
    until("the user can read it", || ([1, 2].map(|id| lined.ran(id)) == ["missed asleep", "missed asleep"]).then_some(()));
    assert_eq!([1, 2].map(|id| lined.schedule(id)["last"]["at"].clone()), [json!(at(9, 0) * 1000), json!(at(9, 0) * 1000)], "the minute at which it was due");
    let mut missed = until("in the log too", || Some(lined.log("missed")).filter(|missed| missed.len() == 2));
    missed.sort();
    assert_eq!(missed, [entry("one", "asleep"), entry("two", "asleep")]);
    lined.rests(&works);
    until("the user's own starts", || (lined.log("started") == [entry("mine", "queue")]).then_some(()));
    lined.stays();
    assert_eq!((lined.opened(), lined.log("started").len()), (2, 1));
    lined.end();
}

/// The user has said something else while it was on its way: also a few seconds after its minute, when the clicks of the
/// user and the look at the clock come together. On the phone the conversation would go to the maker of the tool.
#[test]
fn a_run_that_was_changed_while_it_was_on_its_way_does_not_start_as_it_was() {
    let lined = Lined::with(RESTING_STAND_IN, &[("slow", json!({ "phone": true }))]);
    let off = |count: usize| vec![entry("slow", "off"); count];
    let _works = lined.full();
    lined.goes_on_until(at(8, 59));
    lined.disk(1); // on the way into the line it asks twice
    lined.goes_on_until(at(9, 0));
    until("it is on its way", || lined.hangs());
    lined.change(1, json!({ "phone": false })).unwrap();
    lined.disk(usize::MAX);
    until("the list says so", || (lined.ran(1) == "skipped off").then_some(()));
    until("and the log", || (lined.log("skipped") == off(1)).then_some(()));
    assert_eq!(lined.waits(), [""; 0]);

    // The same when there is room, and when the user clicks.
    lined.set(json!({ "mostWorking": 0 }));
    for (count, now) in [(2, json!({ "first": "something else" })), (3, json!({ "on": false }))] {
        lined.disk(1);
        let clicked = lined.runs(1);
        until("it is on its way", || lined.hangs());
        lined.change(1, now).unwrap();
        lined.disk(usize::MAX);
        assert_eq!(clicked.join().unwrap(), Err("off"));
        assert_eq!((lined.opened(), lined.ran(1), lined.log("skipped")), (1, "skipped off".into(), off(count)));
    }
    lined.disk(1);
    let clicked = lined.runs(1);
    until("it is on its way", || lined.hangs());
    call(&lined.window, "schedule_remove", json!({ "id": 1 })).unwrap();
    lined.disk(usize::MAX);
    assert_eq!(clicked.join().unwrap(), Err("gone"));
    assert_eq!((lined.opened(), lined.log("skipped")), (1, off(3)));
    lined.end();
}

/// The user has heard that it is saved. After that nothing starts as it was before, and it makes no difference whether the
/// app is just busy with the list for something else.
#[test]
fn a_run_goes_by_what_was_saved_whatever_else_is_saved_meanwhile() {
    for room in [true, false] {
        let lined = Lined::with(RESTING_STAND_IN, &[("slow", json!({ "phone": true })), ("other", json!({ "on": false }))]);
        let _works = (!room).then(|| lined.full());
        let opened = lined.opened();
        let ends = Arc::new(AtomicBool::new(false));
        let (app, stop, mut other) = (lined.app.handle().clone(), ends.clone(), lined.schedule(2));
        for view in ["next", "open"] {
            other.as_object_mut().unwrap().remove(view);
        }
        let saves = std::thread::spawn(move || {
            while !stop.load(Ordering::SeqCst) {
                auto::schedule_put(app.clone(), app.state(), serde_json::from_value(other.clone()).unwrap()).unwrap();
            }
        });
        for _ in 0..6 {
            lined.change(1, json!({ "phone": true })).unwrap();
            lined.disk(if room { 1 } else { 0 });
            let clicked = lined.runs(1);
            lined.asks(1);
            assert_eq!(lined.change(1, json!({ "phone": false })).unwrap()["phone"], false);
            lined.disk(usize::MAX);
            assert_eq!((clicked.join().unwrap(), lined.ran(1)), (Err("off"), "skipped off".into()));
            assert_eq!((lined.waits(), lined.opened()), (vec![], opened));
        }
        ends.store(true, Ordering::SeqCst);
        saves.join().unwrap();
        lined.end();
    }
}

/// The same when its turn in the line has come, or when the user starts it there at once.
#[test]
fn a_run_of_the_line_goes_by_what_was_saved_while_it_is_opened() {
    let lined = Lined::with(RESTING_STAND_IN, &[("slow", json!({ "phone": true }))]);
    let works = lined.full();
    lined.run(1).unwrap();
    assert_eq!(lined.waits(), ["slow"]);
    lined.disk(0);
    lined.rests(&works);
    lined.asks(1);
    lined.change(1, json!({ "phone": false })).unwrap();
    lined.disk(usize::MAX);
    until("the list says so", || (lined.ran(1) == "skipped off").then_some(()));
    until("and the log", || (lined.log("skipped") == [entry("slow", "off")]).then_some(()));
    assert_eq!((lined.waits(), lined.opened()), (vec![], 1));

    let _works = lined.full();
    for (count, gone) in [(2, false), (2, true)] {
        lined.run(1).unwrap();
        let id = lined.auto()["queue"][0]["id"].as_u64().unwrap();
        lined.disk(0);
        let app = lined.app.handle().clone();
        let clicked = std::thread::spawn(move || auto::queue_start(app.clone(), app.state(), id));
        lined.asks(1);
        if gone {
            call(&lined.window, "schedule_remove", json!({ "id": 1 })).unwrap();
        } else {
            lined.change(1, json!({ "first": "something else" })).unwrap();
        }
        lined.disk(usize::MAX);
        assert_eq!(clicked.join().unwrap(), Err("off"));
        assert_eq!((lined.waits(), lined.opened(), lined.log("skipped")), (vec![], 2, vec![entry("slow", "off"); count]));
    }
    lined.end();
}

/// The user clicks more than once, and the clock is there too.
#[test]
fn a_schedule_runs_once_however_many_ask_for_it_at_once() {
    let lined = Lined::with(RESTING_STAND_IN, &[("nightly", json!({}))]);
    lined.goes_on_until(at(8, 59));
    lined.clock.store(at(9, 0), Ordering::SeqCst);
    let said = [(); 12].map(|_| lined.runs(1)).map(|one| one.join().unwrap());
    lined.sleeps_until(at(9, 0));
    // The time stands still until then: one that needs two minutes of it to start would be too late.
    until("one of them has started it", || (lined.log("started") == [entry("nightly", "schedule")]).then_some(()));
    lined.goes_on_until(at(9, 2));
    lined.stays();
    assert!(said.iter().all(|said| matches!(said, Ok(()) | Err("open" | "coming"))) && said.iter().filter(|said| said.is_ok()).count() <= 1, "{said:?}");
    assert_eq!((lined.opened(), lined.log("started").len()), (1, 1));
    lined.end();
}

/// The list says "tomorrow" by then.
#[test]
fn a_schedule_that_is_switched_on_after_its_minute_does_not_run_that_day() {
    let lined = Lined::with(RESTING_STAND_IN, &[("nightly", json!({ "on": false }))]);
    lined.goes_on_until(at(8, 59));
    lined.sleeps_until(at(8, 59) + 50);
    lined.clock.store(at(9, 0) + 5, Ordering::SeqCst); // too soon for the next look
    assert_eq!(lined.change(1, json!({ "on": true })).unwrap()["on"], true);
    assert_eq!(lined.schedule(1)["next"], at(24 + 9, 0) * 1000);
    lined.sleeps_until(at(9, 1));
    lined.goes_on_until(at(9, 6));
    lined.stays();
    assert_eq!((lined.opened(), lined.ran(1)), (0, "never".into()));
}

/// Two are due at the same minute, and there is room for one.
#[test]
fn a_run_waits_in_the_line_like_everyone_else() {
    let lined = Lined::with(RESTING_STAND_IN, &[("one", json!({})), ("two", json!({})), ("three", json!({ "on": false }))]);
    let hub = lined.hub();
    lined.set(json!({ "mostWorking": 1 }));
    // In that folder it works at once, and does not end.
    lined.change(1, json!({ "folder": lined.folder("busy") })).unwrap();
    lined.run(1).unwrap();
    let works = until("it works", || hub.session_in(1).filter(|s| s.lamp() == Lamp::Working));
    assert_eq!(lined.schedule(1)["tried"], true);

    lined.goes_on_until(at(9, 0));
    until("that is written down", || (lined.ran(2) == "queued").then_some(()));
    until("in the log too", || (lined.log("queued") == [entry("two", "schedule")]).then_some(()));
    let queue = lined.auto()["queue"].clone();
    assert_eq!((&queue[0]["schedule"], &queue[0]["first"], &queue[0]["why"]), (&json!("My two"), &json!("go on"), &json!("most")));
    assert_eq!((lined.schedule(2)["open"].clone(), lined.opened()), (json!(true), 1));
    assert_eq!((lined.run(2), lined.waits(), lined.ran(2)), (Err(json!("open")), vec!["two".to_string()], "queued".into()), "one that waits is enough");
    // Its next minute comes while it still waits, and the list goes on saying so.
    lined.change(2, json!({ "when": { "kind": "daily", "at": 542 } })).unwrap();
    lined.goes_on_until(at(9, 2));
    until("the log has it", || (lined.log("skipped").last() == Some(&entry("two", "open"))).then_some(()));
    assert_eq!((lined.waits(), lined.ran(2)), (vec!["two".to_string()], "queued".into()));

    // What the user does not want any more does not start.
    let remove = |id: u64| call(&lined.window, "queue_remove", json!({ "id": id })).unwrap();
    remove(1);
    assert_eq!((lined.ran(2), lined.waits()), ("skipped removed".into(), vec![]));
    lined.run(2).unwrap();
    lined.change(2, json!({ "on": false })).unwrap();
    assert_eq!((lined.ran(2), lined.waits()), ("skipped off".into(), vec![]));
    // Nor does it start as it was before: on the phone, which sends the conversation away, or with other words.
    for (what, value) in [("phone", json!(true)), ("phone", json!(false)), ("first", json!("go")), ("folder", json!(lined.folder("other")))] {
        lined.run(3).unwrap();
        lined.change(3, json!({ what: value })).unwrap();
        assert_eq!((lined.ran(3), lined.waits()), ("skipped off".into(), vec![]), "{what}");
    }
    lined.run(3).unwrap();
    lined.change(3, json!({ "name": "Other" })).unwrap();
    assert_eq!((lined.ran(3), lined.waits()), ("queued".into(), vec!["other".to_string()]), "that is still the same agent");
    call(&lined.window, "schedule_remove", json!({ "id": 3 })).unwrap();
    assert_eq!((lined.schedule(3), lined.waits()), (Value::Null, vec![]));

    // One can fail when its turn comes, and one that nobody has tried yet has been tried when it has run.
    assert_eq!(lined.plan("gone", json!({})).unwrap()["id"], 4, "a number is given once");
    assert_eq!(lined.plan("new", json!({})).unwrap()["id"], 5);
    for id in [4, 5, 2] {
        lined.run(id).unwrap();
    }
    assert_eq!((lined.waits(), lined.ran(5), lined.schedule(5)["tried"].clone()), (vec!["gone".to_string(), "new".into(), "two".into()], "queued".into(), json!(false)));
    fs::remove_dir(lined.folder("gone")).unwrap();
    says(&lined.place, &works, "idle");
    until("the last one starts", || (lined.log("started").len() == 3).then_some(()));
    assert_eq!(lined.log("started"), [entry("busy", "schedule"), entry("new", "queue"), entry("two", "queue")]);
    assert_eq!(lined.log("skipped").last(), Some(&entry("gone", "noFolder")));
    assert_eq!([4, 5, 2].map(|id| (lined.ran(id), lined.schedule(id)["tried"] == true)), [("failed noFolder".into(), false), ("started".into(), true), ("started".into(), true)]);
    // The user starts one of the line at once.
    lined.set(json!({ "mostWorking": 1 }));
    let works = Agent::new(&lined.window, &lined.place, "claude", "busy", None);
    works.key(Lamp::Working);
    lined.plan("now", json!({})).unwrap();
    lined.run(6).unwrap();
    assert_eq!(lined.ran(6), "queued");
    let id = lined.auto()["queue"][0]["id"].as_u64().unwrap();
    assert_eq!(call(&lined.window, "queue_start", json!({ "id": id })), Ok(Value::Null));
    assert_eq!((lined.ran(6), lined.schedule(6)["tried"].clone()), ("started".into(), json!(true)));
    lined.end();
}

/// It is still on its way when its minute comes once more, and has its place in the line before that is written down.
#[test]
fn the_list_goes_on_saying_that_a_run_waits_when_its_next_minute_comes() {
    let lined = Lined::with(RESTING_STAND_IN, &[("busy", json!({})), ("slow/two", json!({}))]);
    let hub = lined.hub();
    lined.set(json!({ "mostWorking": 1 }));
    lined.run(1).unwrap();
    until("it works", || hub.session_in(1).filter(|s| s.lamp() == Lamp::Working));
    lined.disk(0);
    let clicked = lined.runs(2);
    lined.asks(1);
    // What becomes of the two at nine is written down one after the other. Nobody can write into the log now, so the
    // second one has to wait.
    let log = lock(&hub.activities);
    lined.goes_on_until(at(9, 0));
    until("that of the first one is written down", || (lined.ran(1) == "skipped open").then_some(()));
    lined.disk(usize::MAX);
    until("the other one waits in the line", || (lined.ran(2) == "queued").then_some(()));
    drop(log);
    assert_eq!(clicked.join().unwrap(), Ok(()));
    until("the log has both", || (lined.log("skipped") == [entry("busy", "open"), entry("two", "coming")]).then_some(()));
    assert_eq!((lined.ran(2), lined.waits()), ("queued".into(), vec!["two".to_string()]));
    lined.empties_line();
    lined.end();
}

#[test]
fn a_run_that_does_not_do_what_the_user_wanted_has_failed() {
    let lined = Lined::with(TYPING_STAND_IN, &[("gone", json!({})), ("busy", json!({}))]);
    let hub = lined.hub();
    fs::remove_dir(lined.folder("gone")).unwrap();
    assert_eq!((lined.run(1), lined.ran(1)), (Err(json!("noFolder")), "failed noFolder".into()));
    assert_eq!((lined.log("skipped"), lined.opened()), (vec![entry("gone", "noFolder")], 0));
    // This one works all the time, so its first message never goes out. As if it had waited for long enough.
    assert_eq!((lined.run(2), lined.ran(2)), (Ok(Value::Null), "started".into()));
    lock(&hub.terminals).open.get_mut(&1).unwrap().first.as_mut().unwrap().since = Instant::now().checked_sub(FIRST_WAITS).unwrap();
    until("the list says so", || (lined.ran(2) == "failed notIdle").then_some(()));
    until("and the log", || (lined.log("unsent") == [entry("busy", "notIdle")]).then_some(()));
    assert_eq!(lined.is_open("busy"), Some(1), "it stays open for the user");
    assert_eq!((lined.run(2), lined.ran(2)), (Err(json!("open")), "failed notIdle".into()), "a click that does nothing says nothing of the last run");
    lined.end();
    assert_eq!(lined.log("unsent"), [entry("busy", "notIdle")]);
}

/// As when it is not signed in, or does not know one of its options. Then its first message goes with its terminal.
#[test]
fn a_run_whose_tool_ends_at_once_has_failed() {
    let lined = Lined::with(RESTING_STAND_IN, &[("sign-in", json!({})), ("slow/sign-in", json!({ "on": false })), ("busy", json!({ "on": false }))]);
    let failed = |id: u64| until("the list says so", || (lined.ran(id) == "failed ended").then_some(()));
    lined.goes_on_until(at(9, 0));
    failed(1);
    until("and the log", || (lined.log("unsent") == [entry("sign-in", "ended")]).then_some(()));
    until("with its last words", || (lined.log("ended") == [entry("sign-in", "not signed in")]).then_some(()));
    let log = call(&lined.window, "activity", json!({})).unwrap();
    assert!(log.as_array().unwrap().iter().all(|one| one["account"] == ""), "each says whose sign-in that is: {log:#}");
    assert_eq!(lined.schedule(1)["open"], false);
    lined.stays();
    assert_eq!((lined.ran(1), lined.log("unsent").len()), ("failed ended".into(), 1));

    // It can have ended before the app has written down that it has started.
    let answers = lined.answers.clone();
    lined.app.listen_any("terminal-opened", move |_| *lock(&answers) = 0);
    let clicked = lined.runs(2);
    failed(2);
    lined.disk(usize::MAX);
    clicked.join().unwrap().unwrap();
    until("and the log", || (lined.log("unsent").len() == 2).then_some(()));
    assert_eq!(lined.ran(2), "failed ended");

    // One that the user closes has not failed, also when it still had its first message.
    lined.run(3).unwrap();
    assert!(lined.hub().with_terminal(3, |open| open.first.is_some()).unwrap());
    call(&lined.window, "terminal_close", json!({ "id": 3 })).unwrap();
    until("it is closed", || (lined.schedule(3)["open"] == false).then_some(()));
    lined.stays();
    assert_eq!((lined.ran(3), lined.log("unsent").len()), ("started".into(), 2));
}

/// A schedule is for the time when nobody looks, and the log is in Settings.
#[test]
fn a_run_that_did_not_happen_becomes_a_notification() {
    let every_day = |minute: u16| json!({ "when": { "kind": "daily", "at": minute } });
    let lined = Lined::with(TYPING_STAND_IN, &[("busy", every_day(540)), ("gone", every_day(540)), ("slow/other", every_day(545))]);
    let told = |what: &[(u64, &str)]| until("the user is told", || (*lock(&lined.told) == what.iter().map(|(id, title)| entry(&format!("schedule:{id}"), title)).collect::<Vec<_>>()).then_some(()));
    fs::remove_dir(lined.folder("gone")).unwrap();
    lined.goes_on_until(at(9, 0));
    let failed = (2, "My gone did not run");
    told(&[failed]);
    // Its agent works all the time, so its first message never goes out. As if it had waited for long enough.
    until("it runs", || (lined.ran(1) == "started").then_some(()));
    lock(&lined.hub().terminals).open.get_mut(&1).unwrap().first.as_mut().unwrap().since = Instant::now().checked_sub(FIRST_WAITS).unwrap();
    let unsent = (1, "The first message of My busy was not sent");
    told(&[failed, unsent]);

    // What the user does themselves is no news for them.
    lined.disk(0);
    lined.goes_on_until(at(9, 5));
    lined.asks(1);
    lined.change(3, json!({ "on": false })).unwrap();
    lined.goes_on_until(at(9, 6));
    until("that is written down", || (lined.ran(3) == "skipped off").then_some(()));
    lined.disk_is_back();
    // The computer sleeps until the next day, and nobody is told once they have said that they want to hear nothing.
    lined.end();
    lined.set(json!({ "notify": "off" }));
    lined.sleeps_until(at(24 + 9, 30));
    until("both are in the log", || (lined.log("missed").len() == 2).then_some(()));
    assert_eq!(lock(&lined.told).len(), 2);
    lined.set(json!({ "notify": "waiting" }));
    lined.sleeps_until(at(48 + 9, 30));
    told(&[failed, unsent, (1, "My busy did not run"), (2, "My gone did not run")]);
}

/// Nobody has seen its minute, and it is not started late.
#[test]
fn a_run_that_was_due_while_the_app_was_not_open_is_missed() {
    let schedules = [("nightly", json!({})), ("off", json!({ "on": false }))];
    let lined = Lined::after(RESTING_STAND_IN, &schedules, Some(at(-48, 0)));
    until("that is written down", || (lined.ran(1) == "missed closed").then_some(()));
    assert_eq!(lined.schedule(1)["last"]["at"], json!(at(9 - 24, 0) * 1000), "the last time at which it was due");
    until("in the log too", || (lined.log("missed") == [entry("nightly", "closed")]).then_some(()));
    lined.goes_on_until(at(8, 59));
    lined.stays();
    assert_eq!((lined.opened(), lined.log("missed").len(), lined.ran(2)), (0, 1, "never".into()));
    lined.goes_on_until(at(9, 0));
    until("the next one runs", || lined.is_open("nightly"));
    lined.end();
}

/// Being on the phone sends the conversation to the maker of the tool. The switch is about agents that the user starts.
#[test]
fn the_switch_for_the_phone_says_nothing_about_a_schedule() {
    let lined = Lined::with(RESTING_STAND_IN, &[("plain", json!({ "phone": false })), ("phone", json!({ "phone": true }))]);
    let args = |name: &str| until("it starts", || fs::read_to_string(lined.folder(name).join("args")).ok().filter(|args| args.ends_with('\n')));
    lined.set(json!({ "phoneNew": true }));
    lined.run(1).unwrap();
    assert!(!args("plain").contains("remote"), "{}", args("plain"));
    lined.set(json!({ "phoneNew": false }));
    lined.run(2).unwrap();
    assert!(args("phone").contains("--remote-control"), "{}", args("phone"));
    lined.end();
}

/// While a new version is put in place nothing starts. That can still fail, and the run is not made up for then.
#[test]
fn nothing_is_run_while_the_app_leaves() {
    let lined = Lined::with(RESTING_STAND_IN, &[("nightly", json!({}))]);
    lined.hub().updates.store(true, Ordering::SeqCst);
    assert_eq!((lined.run(1), lined.ran(1)), (Err(json!("updating")), "never".into()));
    lined.goes_on_until(at(9, 0));
    until("the user can read why", || (lined.ran(1) == "skipped updating").then_some(()));
    until("in the log too", || (lined.log("skipped") == [entry("nightly", "updating")]).then_some(()));
    update::stay(&lined.hub());
    lined.goes_on_until(at(9, 2));
    lined.stays();
    assert_eq!(lined.opened(), 0);
}

/// Being on the phone sends the conversation to the maker of the tool. The switch for new agents can be moved while one
/// waits, and has no say in it then.
#[test]
fn what_the_user_has_said_about_the_phone_stays_with_an_agent_that_waits() {
    let lined = Lined::new(RESTING_STAND_IN);
    let args = |name: &str| fs::read_to_string(lined.folder(name).join("args")).ok().filter(|args| args.ends_with('\n'));
    for (switch, phone) in [(true, false), (false, true)] {
        let name = |name: &str| format!("{name}-{phone}");
        let works = lined.full();
        lined.set(json!({ "phoneNew": phone }));
        assert_eq!(lined.ask(&name("said"), json!({ "phone": phone }), Some(true)), Err(json!("queued")));
        // One that does not say it means the switch as it is at that moment. Codex has no such way.
        assert_eq!(lined.ask(&name("silent"), json!({}), Some(true)), Err(json!("queued")));
        assert_eq!(lined.ask(&name("codex"), json!({ "tool": "codex", "phone": true }), Some(true)), Err(json!("queued")));
        lined.set(json!({ "phoneNew": switch }));
        let queue = lined.auto()["queue"].as_array().unwrap().iter().map(|one| one["phone"].as_bool().unwrap()).collect::<Vec<_>>();
        assert_eq!(queue, [phone, phone, false], "the line says so");
        lined.rests(&works);
        for name in [name("said"), name("silent")] {
            let args = until("it starts", || args(&name));
            assert_eq!(args.contains("--remote-control"), phone, "{name}, and the switch is {switch}: {args}");
        }
        assert!(!until("it starts", || args(&name("codex"))).contains("remote"));
        until("nobody waits", || lined.waits().is_empty().then_some(()));
        lined.end();
        until("the board knows it", || lined.hub().session_in(works.id).is_none().then_some(()));
    }
}

/// As on a Mac.
#[test]
fn where_the_system_has_a_word_for_the_memory_it_decides_who_is_held() {
    let lined = Lined::new(RESTING_STAND_IN);
    let (send, told) = channel();
    lined.app.listen_any("auto", move |event| drop(send.send(serde_json::from_str::<Value>(event.payload()).unwrap())));
    let is = |mem: f32, level: u8| *lock(&lined.load) = Load { cpu: Some(10.0), mem, pressure: Some(level) };
    let shows = |what: &str, mem: u8, level: u8| {
        let shown = json!({ "cpu": 10.0, "mem": f32::from(mem), "pressure": level });
        until(what, || (lined.auto()["load"] == shown).then_some(()));
    };
    is(40.0, 2);
    lined.set(json!({ "holdBusy": true }));
    shows("the page has the word too", 40, 2);
    let first = lined.ask("busy", json!({}), None).expect("the first agent always starts").as_u64().unwrap() as u32;
    until("it works", || lined.hub().session_in(first).filter(|s| s.lamp() == Lamp::Working));
    assert_eq!(lined.ask("next", json!({}), None), Err(json!("held")), "at 40 percent");
    assert_eq!(lined.auto()["held"], "memory");
    assert_eq!(lined.ask("next", json!({}), Some(true)), Err(json!("queued")));
    assert_eq!(lined.auto()["queue"][0]["why"], "memory");
    lined.stays();

    is(95.0, 1);
    until("it starts as soon as the system is content", || lined.is_open("next"));
    shows("the percentage has come up", 95, 1);
    assert!(lined.ask("third", json!({}), None).is_ok(), "at 95 percent");

    lined.stays();
    told.try_iter().for_each(drop);
    is(95.0, 4);
    // The list of idle agents can be news in between.
    let news = until("the page hears of the word when the numbers are the same", || told.try_iter().find(|auto| auto["load"]["pressure"] != 1));
    assert_eq!(news["load"], json!({ "cpu": 10.0, "mem": 95.0, "pressure": 4 }));
    lined.end();
}

#[test]
fn a_full_computer_holds_a_new_agent_only_when_the_user_wants_that() {
    let lined = Lined::new(RESTING_STAND_IN);
    let (send, told) = channel();
    lined.app.listen_any("auto", move |event| drop(send.send(serde_json::from_str::<Value>(event.payload()).unwrap())));
    let is = |cpu: f32, mem: f32| *lock(&lined.load) = Load { cpu: Some(cpu), mem, pressure: None };
    let shows = |what: &str, cpu: u8, mem: u8| {
        let shown = json!({ "cpu": f32::from(cpu), "mem": f32::from(mem) });
        until(what, || (lined.auto()["load"] == shown).then_some(()));
    };
    *lock(&lined.load) = Load { cpu: None, mem: 95.2, pressure: None };
    lined.stays(); // for some looks at the board
    assert_eq!((&lined.auto()["load"], told.try_iter().count()), (&Value::Null, 0), "nobody has asked for it");
    assert!(lock(&lined.hub().meter).is_none());

    lined.set(json!({ "holdBusy": true }));
    until("there is no number of the processors yet, and none is shown", || (lined.auto()["load"] == json!({ "mem": 95.0 })).then_some(()));
    is(20.4, 95.2);
    shows("it is read, and shown in whole percents", 20, 95);
    let first = lined.ask("busy", json!({}), None).expect("the first agent always starts").as_u64().unwrap() as u32;
    until("it works", || lined.hub().session_in(first).filter(|s| s.lamp() == Lamp::Working));
    assert_eq!(lined.ask("next", json!({}), None), Err(json!("held")));
    assert_eq!((&lined.auto()["held"], &lined.auto()["load"]["mem"]), (&json!("memory"), &json!(95.0)));
    assert_eq!(lined.ask("next", json!({}), Some(true)), Err(json!("queued")));
    assert_eq!(lined.auto()["queue"][0]["why"], "memory");
    lined.stays();
    // The reason is the one of now, and not the one of the moment when it was put there.
    is(99.0, 95.0);
    until("the processors are busy too", || lined.auto()["load"]["cpu"].as_f64().filter(|cpu| *cpu > 90.0));
    assert_eq!(lined.auto()["queue"][0]["why"], "memory", "that comes first");
    is(99.0, 20.0);
    until("it waits for something else", || (lined.auto()["queue"][0]["why"] == "cpu").then_some(()));
    is(20.0, 20.0);
    until("it starts", || lined.is_open("next"));
    shows("the load comes down with the rest", 20, 20);
    lined.stays();
    let news: Vec<Value> = told.try_iter().map(|mut auto| {
        auto["working"] = Value::Null;
        auto
    }).collect();
    assert!(news.len() > 3 && news.windows(2).all(|two| two[0] != two[1]), "the page hears only of what is new to it: {news:?}");
    lined.stays();
    assert_eq!(told.try_iter().count(), 0, "a load that is the same is no news");

    lined.set(json!({ "holdBusy": false }));
    until("nobody looks at it any more", || lock(&lined.hub().meter).is_none().then_some(()));
    assert_eq!((&lined.auto()["load"], &lined.auto()["held"]), (&Value::Null, &Value::Null));
    is(99.0, 99.0);
    assert!(lined.ask("third", json!({}), None).is_ok());
    lined.end();
}

/// The line is only in the memory of the app, so whoever ends that has to know of it.
#[test]
fn the_app_asks_before_it_ends_with_agents_in_the_line() {
    let lined = Lined::new(RESTING_STAND_IN);
    let hub = lined.hub();
    let (send, asked) = channel();
    lined.app.listen_any("quit-asked", move |event| drop(send.send(serde_json::from_str::<Value>(event.payload()).unwrap())));
    let asked = || asked.recv_timeout(Duration::from_secs(20)).unwrap();
    call(&lined.window, "page_language", json!({ "zh": false })).unwrap();
    assert!(may_quit(lined.app.handle()));
    let works = lined.full();
    for name in ["one", "two"] {
        assert_eq!(lined.ask(name, json!({}), Some(true)), Err(json!("queued")));
    }
    assert!(!may_quit(lined.app.handle()));
    assert_eq!(asked(), json!({ "open": 1, "waiting": 2 }));
    call(&lined.window, "heard", json!({})).unwrap();

    // While a new version is put in place nothing starts, and nothing is taken out for that.
    hub.updates.store(true, Ordering::SeqCst);
    lock(&hub.terminals).open[&works.id].close();
    until("it has ended", || lock(&hub.terminals).open.is_empty().then_some(()));
    until("the board knows it", || hub.session_in(works.id).is_none().then_some(()));
    lined.stays();
    assert_eq!((lined.waits(), lined.log("skipped")), (vec!["one".to_string(), "two".to_string()], vec![]));
    assert_eq!(call(&lined.window, "queue_start", json!({ "id": 1 })), Err(json!("updating")));
    assert!(!may_quit(lined.app.handle()), "nothing runs, but they would never start");
    assert_eq!(asked(), json!({ "open": 0, "waiting": 2 }));
    call(&lined.window, "heard", json!({})).unwrap();
    assert_eq!(lined.ask("three", json!({}), Some(false)), Err(json!("updating")));
    // The user is asked before that too, and again when one more has come into the line since.
    *lock(&hub.newer) = Some(update::Newer { version: "9.9.9".into(), notes: "news".into(), percent: None });
    assert_eq!(call(&lined.window, "update_now", json!({ "end": false })), Err(json!("agentsRun")));
    assert_eq!(update::leave(lined.app.handle(), &update::Agreed { terminals: vec![], line: 1 }), Err("agentsRun"), "they were told of the first one only");
    // It did not work, so the line goes on.
    update::stay(&hub);
    until("both have started", || lined.is_open("one").and(lined.is_open("two")));
    lined.end();
}

/// The user has read that those in the line will not start, and has said yes to that. The place that becomes free when
/// the app closes its terminals is for nobody.
#[test]
fn none_of_the_line_starts_while_the_app_ends() {
    let lined = Lined::new(TYPING_STAND_IN);
    let hub = lined.hub();
    let _works = lined.full();
    for name in ["next", "after"] {
        assert_eq!(lined.ask(name, json!({ "first": "go on" }), Some(true)), Err(json!("queued")));
    }
    // A new version is being put in place, and that does not work while the app ends. It takes back only what it has said
    // itself.
    assert_eq!(update::leave(lined.app.handle(), &update::Agreed::to_all(&hub)), Ok(()));
    end_all(lined.app.handle()); // as `quit` does
    update::stay(&hub);
    let opened = || {
        let terminals = lock(&hub.terminals);
        (terminals.last, terminals.open.len())
    };
    assert_eq!(opened(), (1, 0), "nobody would close one that opens now");
    lined.stays();
    assert_eq!((opened(), lined.waits().len(), lined.log("started")), ((1, 0), 2, vec![]));
    assert_eq!(fs::read_to_string(lined.folder("next").join("keys")).unwrap_or_default(), "", "and nothing was typed");
    assert_eq!(update::leave(lined.app.handle(), &update::Agreed::to_all(&hub)), Err("updating"));
    assert!(hub.leaves());
    lined.end();
}

/// Nobody was there to see why it has ended, for example that it wanted a sign-in.
#[test]
fn the_last_words_of_an_agent_that_nobody_has_seen_are_in_the_log() {
    let lined = Lined::new(RESTING_STAND_IN);
    let hub = lined.hub();
    let works = lined.full();
    assert_eq!(lined.ask("sign-in", json!({}), Some(true)), Err(json!("queued")));
    let types = |id: u32, text: &str| call(&lined.window, "terminal_type", json!({ "id": id, "text": text })).unwrap();
    let ended = |id: u32| until("it has ended", || (!lock(&hub.terminals).open.contains_key(&id)).then_some(()));

    // These end too, and are nobody's news: one that a page has shown once, one that the user has closed, and a plain
    // terminal, whose rows are never written down.
    let seen = Agent::new(&lined.window, &lined.place, "claude", "seen", None);
    let (output, _pieces) = page();
    terminal_attach(lined.app.handle().clone(), lined.app.state(), seen.id, output).unwrap();
    call(&lined.window, "terminal_detach", json!({ "id": seen.id })).unwrap();
    types(seen.id, "end\n");
    ended(seen.id);
    let closed = Agent::new(&lined.window, &lined.place, "claude", "closed", None);
    call(&lined.window, "terminal_close", json!({ "id": closed.id })).unwrap();
    ended(closed.id);
    let shell = open(lined.app.handle(), What::Shell { folder: lined.folder("shell").display().to_string() }, 100, 30, None, By::User, &|_| Ok(())).unwrap();
    types(shell, "echo mine; exit\n");
    ended(shell);
    // Nor is one that the user goes on with in another terminal: the app ends the first program for that.
    let moved = Agent::new(&lined.window, &lined.place, "claude", "moved", None);
    let id = until("it is on the board", || hub.session_in(moved.id)).session_id.unwrap();
    fs::create_dir_all(lined.place.base.join("config/projects/any")).unwrap();
    let said = json!({ "type": "user", "cwd": moved.folder, "entrypoint": "cli", "message": { "content": "please" } });
    fs::write(lined.place.base.join(format!("config/projects/any/{id}.jsonl")), said.to_string()).unwrap();
    let s = until("its record is known", || hub.session_in(moved.id).filter(|s| s.record.is_some()));
    let goes_on = call(&lined.window, "open_here", json!({ "what": { "continue": { "key": s.key, "shown": s.account } }, "cols": 90, "rows": 30, "output": "__CHANNEL__:7" }));
    assert!(goes_on.is_ok(), "{goes_on:?}");
    ended(moved.id);

    lined.rests(&works);
    let entries = until("it is in the log", || Some(lined.log("ended")).filter(|log| !log.is_empty()));
    assert_eq!(entries, [entry("sign-in", "not signed in")]);
    assert_eq!(lined.log("started"), [entry("sign-in", "queue")]);
    lined.end();
}

#[test]
fn last_words_are_the_last_rows_with_something_in_them_and_not_too_long() {
    let rows = |rows: &[&str]| rows.iter().map(|row| row.to_string()).collect::<Vec<_>>();
    assert_eq!(last_words(&rows(&["", "a", "", "  b", "", ""])), "a\n  b");
    let many: Vec<String> = (1..=30).map(|n| if n % 5 == 0 { String::new() } else { format!("row {n}") }).collect();
    assert_eq!(last_words(&many), "row 16\nrow 17\nrow 18\nrow 19\nrow 21\nrow 22\nrow 23\nrow 24\nrow 26\nrow 27\nrow 28\nrow 29");
    let long = last_words(&vec!["一".repeat(100); 30]);
    assert_eq!((long.chars().count(), long.lines().count()), (1_000, 10), "the end of it, and no half of a character");
    assert_eq!(last_words(&rows(&["", ""])), "");
}

/// The user's message goes first, and the agent works on it when the turn of the other one comes. That is known only
/// after another look at the board: such a tool says something new under its input when a text is typed then.
#[test]
fn a_first_message_behind_another_one_is_sent_to_an_agent_that_works_by_then() {
    let (place, app, window) = typing();
    let hub = app.state::<Hub>();
    let agent = Agent::new(&window, &place, "claude", "queues", None);
    let key = agent.key(Lamp::Idle);
    call(&window, "set_settings", json!({ "patch": { "refreshMs": 5000 } })).unwrap();
    // Right after a look, so that the next one is the one that the user's message asks for.
    let looked = || lock(&hub.latest).1.filter(|beat| beat.every_ms == 5000).map(|beat| beat.at);
    let before = looked();
    until("the board looks", || looked().filter(|at| Some(*at) != before));
    // It has been idle for long enough: whether its screen stands still is another matter.
    let idle = Instant::now().checked_sub(STILL_LONGEST);
    lock(&hub.terminals).open.get_mut(&agent.id).unwrap().first = Some(First { text: "first".into(), since: Instant::now(), idle, typed: 0 });
    assert_eq!(agent.say(&key, "mine"), Ok(Value::Null));
    until("both are sent", || (agent.file("sent").lines().count() == 2).then_some(()));
    assert_eq!(agent.file("sent"), "mine\nfirst\n");
    agent.key(Lamp::Working);
    lock(&hub.terminals).open.values().for_each(|open| open.pty.close());
    until("all have ended", || lock(&hub.terminals).open.is_empty().then_some(()));
}

impl Lined {
    /// Two more accounts of Claude Code and one of Codex, each with an empty folder.
    fn with_accounts(&self) {
        for (tool, name) in [("claude", "work"), ("claude", "home"), ("codex", "work")] {
            assert_eq!(call(&self.window, "add_account", json!({ "tool": tool, "name": name })), Ok(json!(name)));
        }
    }
    fn rule(&self, tool: &str, folder: impl serde::Serialize, name: &str) -> Result<Value, Value> {
        call(&self.window, "rule_put", json!({ "tool": tool, "folder": folder, "name": name }))
    }
    /// The folder of the account that the agent in this folder was started with, as its program has seen it.
    fn account_in(&self, folder: &Path) -> String {
        let seen = until("it has written down its account", || fs::read_to_string(folder.join("account")).ok().filter(|text| text.ends_with('\n')));
        Path::new(seen.trim_end()).strip_prefix(&self.place.base).unwrap().to_str().unwrap().to_string()
    }
    /// An agent of this account has just written down that it has used up its five hours.
    fn fills(&self, id: &str) {
        let notes = self.place.base.join("data/usage").join(format!("{}.json", id.replace('@', "-")));
        fs::create_dir_all(notes.parent().unwrap()).unwrap();
        fs::write(notes, json!({ "at": now_ms(), "limits": { "five_hour": { "used_percentage": 99, "resets_at": now_ms() / 1000 + 3600 } } }).to_string()).unwrap();
        until("the board shows that it is full", || self.account(id).filter(|a| a["full"] == true));
    }
    fn account(&self, id: &str) -> Option<Value> {
        let state = call(&self.window, "get_state", json!({})).unwrap();
        state[0]["accounts"].as_array()?.iter().find(|a| a["id"] == id).cloned()
    }
}

#[test]
fn a_new_agent_gets_the_named_account_or_that_of_its_folder_or_the_chosen_one() {
    let lined = Lined::with(RESTING_STAND_IN, &[("ruled/plan", json!({})), ("ruled/plan-named", json!({ "account": "home" }))]);
    let no = |code: &str| Err(json!(code));
    lined.with_accounts();
    let ruled = lined.folder("ruled");
    assert_eq!(lined.rule("claude", "/nope", "work"), no("noFolder"), "it was typed wrong");
    assert_eq!((lined.rule("claude", &ruled, "nobody"), lined.rule("antigravity", &ruled, "")), (no("noAccount"), no("oneAccount")));
    for (tool, name) in [("claude", "work"), ("codex", "work")] {
        assert_eq!(lined.rule(tool, &ruled, name), Ok(Value::Null));
    }
    let rules = || call(&lined.window, "get_state", json!({})).unwrap()[0]["rules"].clone();
    until("the page has them with the board", || (rules() == json!([{ "tool": "claude", "folder": ruled, "name": "work" }, { "tool": "codex", "folder": ruled, "name": "work" }])).then_some(()));

    let gets = |name: &str, more: Value| {
        lined.ask(name, more, None).unwrap();
        lined.account_in(&lined.folder(name))
    };
    assert_eq!(gets("ruled/one", json!({})), "home/.claude-work");
    assert_eq!(gets("ruled/codex", json!({ "tool": "codex" })), "home/.codex-work", "each tool by its own rule");
    assert_eq!(gets("ruled/named", json!({ "account": "home" })), "home/.claude-home", "the user has said another one");
    assert_eq!(gets("ruled/usual", json!({ "account": "" })), "config", "or the usual one");
    assert_eq!(gets("free", json!({})), "config");
    call(&lined.window, "choose_account", json!({ "tool": "claude", "name": "home" })).unwrap();
    assert_eq!((gets("free/chosen", json!({})), gets("ruled/two", json!({}))), ("home/.claude-home".into(), "home/.claude-work".into()));

    // The page asks for the rule while the user types, and hears what counts at the start.
    let says = |typed: &str| call(&lined.window, "rule_for", json!({ "tool": "claude", "folder": typed })).unwrap()["name"].clone();
    fs::create_dir_all(lined.place.base.join("home/w/x")).unwrap();
    assert_eq!(lined.rule("claude", "~/w/", "work"), Ok(Value::Null));
    lined.ask("", json!({ "folder": "~/w/x" }), None).unwrap();
    assert_eq!((says("~/w/x"), lined.account_in(&lined.place.base.join("home/w/x"))), (json!("work"), "home/.claude-work".into()));
    let around = lined.folder("free/around").join("../../ruled/../free/around").display().to_string();
    lined.ask("", json!({ "folder": around }), None).unwrap();
    assert_eq!((says(&around), lined.account_in(&lined.folder("free/around"))), (Value::Null, "home/.claude-home".into()));
    assert_eq!((says(&format!("{}/not/there", ruled.display())), says("w"), says("")), (json!("work"), Value::Null, Value::Null), "nobody looks whether it is there");

    // Both are full and another one has room. The app says so, and changes nothing by itself: not for a click, and not
    // for a schedule.
    lined.fills("claude@home");
    lined.fills("claude@work");
    assert_eq!(until("it says who has room", || lined.account("claude@home").filter(|a| a["next"] == ""))["full"], true);
    assert_eq!((gets("free/full", json!({})), gets("ruled/full", json!({}))), ("home/.claude-home".into(), "home/.claude-work".into()));
    assert_eq!((lined.run(1), lined.run(2)), (Ok(Value::Null), Ok(Value::Null)));
    assert_eq!((lined.account_in(&lined.folder("ruled/plan")), lined.account_in(&lined.folder("ruled/plan-named"))), ("home/.claude-work".into(), "home/.claude-home".into()));

    assert_eq!(call(&lined.window, "rule_remove", json!({ "tool": "claude", "folder": ruled })), Ok(Value::Null));
    assert_eq!(gets("ruled/after", json!({})), "home/.claude-home");
    lined.end();
}

/// The user goes by what its row says. What is ruled, chosen or full while it waits changes nothing.
#[test]
fn whoever_waits_in_the_line_keeps_the_account_that_the_row_says() {
    let lined = Lined::with(RESTING_STAND_IN, &[("plan", json!({}))]);
    lined.with_accounts();
    let works = lined.full();
    lined.rule("claude", lined.folder("ruled"), "work").unwrap();
    for name in ["ruled", "free"] {
        assert_eq!(lined.ask(name, json!({}), Some(true)), Err(json!("queued")));
    }
    assert_eq!(lined.run(1), Ok(Value::Null));
    let accounts = || lined.auto()["queue"].as_array().unwrap().iter().map(|one| one["account"].clone()).collect::<Vec<_>>();
    let given = [json!("work"), Value::Null, Value::Null];
    assert_eq!(accounts(), given);

    lined.rule("claude", lined.folder("ruled"), "home").unwrap();
    for name in ["free", "plan"] {
        lined.rule("claude", lined.folder(name), "work").unwrap();
    }
    call(&lined.window, "choose_account", json!({ "tool": "claude", "name": "home" })).unwrap();
    lined.fills("claude@work");
    assert_eq!(accounts(), given);
    lined.set(json!({ "mostWorking": 0 }));
    lined.rests(&works);
    assert_eq!(["ruled", "free", "plan"].map(|name| lined.account_in(&lined.folder(name))), ["home/.claude-work", "config", "config"]);
    // Nor what the log says of them later.
    let log = || call(&lined.window, "activity", json!({})).unwrap();
    until("all of it is written down", || (log().as_array().unwrap().len() == 4).then_some(()));
    let said: Vec<_> = log().as_array().unwrap().iter().rev().map(|one| [&one["kind"], &one["account"]].map(|said| said.as_str().unwrap_or("nothing").to_string())).collect();
    assert_eq!(said, [["queued", ""], ["started", "work"], ["started", ""], ["started", ""]]);
    lined.end();
}

/// Each question to it leaves a file of its own, or a line for its version. Only the app of its own test counts: that one
/// asks for the account in the folder "config" beside it.
const ASKED_STAND_IN: &str = r#"#!/bin/sh
[ "$CLAUDE_CONFIG_DIR" = "${0%/*}/config" ] || exit 1
case "$1" in
agents) echo '[]' ;;
--version) echo >> "$0-versions"; cat "$0-version" ;;
auth) : > "$0-asked/$$"; echo '{"loggedIn":true,"email":"me@example.com"}' ;;
esac
"#;

#[test]
fn claude_code_is_asked_who_is_signed_in_once_in_a_pause_and_an_old_one_never() {
    let place = place(ASKED_STAND_IN);
    let file = |name: &str| place.base.join(format!("claude-{name}"));
    fs::create_dir(file("asked")).unwrap();
    fs::write(file("version"), "2.1.316 (Claude Code)\n").unwrap();
    // Nobody ends the app of a test before this one. While its folder is still there it asks the same stand-in, which it
    // finds through the environment, and it has pauses of its own.
    for (name, value) in [("CLAUDE_CONFIG_DIR", "before"), ("BELLBOARD_DATA_DIR", "data-before")] {
        std::env::set_var(name, place.base.join(value));
    }
    let _before = started();
    for (name, value) in [("CLAUDE_CONFIG_DIR", "config"), ("BELLBOARD_DATA_DIR", "data")] {
        std::env::set_var(name, place.base.join(value));
    }
    let (app, window) = started();
    let versions = || fs::read_to_string(file("versions")).unwrap_or_default().len();
    let asked = || {
        let mut times: Vec<_> = fs::read_dir(file("asked")).unwrap().map(|one| one.unwrap().metadata().unwrap().modified().unwrap()).collect();
        times.sort();
        times
    };
    let usual = || lock(&app.state::<Hub>().latest).0.as_ref().and_then(|board| board.accounts.iter().find(|a| a.id == CLAUDE).cloned());
    until("only its version is asked, and more than once", || (versions() >= 3).then_some(()));
    let old = until("the page can say so", || usual().filter(|a| a.usage.too_old));
    assert_eq!((old.usage.signed_in, asked().len()), (None, 0));
    let before = versions();
    assert_eq!(call(&window, "ask_accounts", json!({})), Ok(Value::Null));
    assert!(versions() > before, "the user has wanted to know it now");
    assert_eq!(asked().len(), 0, "and that is no reason to ask an old one either");

    fs::write(file("version"), "2.1.317 (Claude Code)\n").unwrap();
    let times = until("it is asked again and again", || Some(asked()).filter(|times| times.len() >= 3));
    // The pause begins when it has answered, so however slow this computer is they are at least so far apart.
    assert!(times.windows(2).all(|two| two[1].duration_since(two[0]).unwrap() >= Duration::from_secs(3)), "{times:?}");
    until("the page shows who it is", || usual().filter(|a| a.usage.email == "me@example.com" && !a.usage.too_old));
    let before = asked().len();
    assert_eq!(call(&window, "ask_accounts", json!({})), Ok(Value::Null));
    assert!(asked().len() > before, "at once when the user wants it");
}

#[test]
fn the_agents_of_claude_code_are_listed_less_often_while_nobody_looks() {
    let after = |seen: bool, seconds: u64| lists_again(seen, Duration::from_secs(seconds));
    assert_eq!([after(true, 29), after(true, 30), after(false, 30), after(false, 119), after(false, 120)], [false, true, false, false, true]);
}

/// Each question starts a whole program, and most accounts do nothing most of the time.
#[test]
fn an_account_is_asked_often_only_while_an_agent_works_with_it() {
    // Each question leaves a file of its own, with the folder of its account in the name. An app of a test before this one
    // can ask the same stand-in, and does not count.
    let place = place("#!/bin/sh\ncase \"$CLAUDE_CONFIG_DIR\" in \"${0%/*}\"/*) ;; *) exit 1 ;; esac\ncase \"$1\" in\nagents) echo '[]' ;;\n--version) echo '2.1.317 (Claude Code)' ;;\nauth) : > \"${0%/*}/asked/${CLAUDE_CONFIG_DIR##*/} $$\"; echo \"{\\\"loggedIn\\\":true,\\\"email\\\":\\\"${CLAUDE_CONFIG_DIR##*/}@example.com\\\"}\" ;;\nesac\n");
    let asked = place.base.join("asked");
    for folder in [&asked, &place.base.join("home/.claude-work")] {
        fs::create_dir(folder).unwrap();
    }
    fs::write(place.base.join("home/.claude-work/.claude.json"), "{}").unwrap();
    let busy = json!({ "pid": std::process::id(), "sessionId": "s-1", "cwd": place.base, "status": "busy" });
    fs::write(place.base.join(format!("config/sessions/{}.json", std::process::id())), busy.to_string()).unwrap();
    let (_app, _window) = started();
    let pauses = |account: &str| {
        let of_it = fs::read_dir(&asked).unwrap().flatten().filter(|one| one.file_name().to_string_lossy().starts_with(account));
        let mut times: Vec<_> = of_it.map(|one| one.metadata().unwrap().modified().unwrap()).collect();
        times.sort();
        times.windows(2).map(|two| two[1].duration_since(two[0]).unwrap()).collect::<Vec<_>>()
    };
    // However slow this computer is, the one that does nothing has its whole pause.
    let long = Duration::from_secs(3);
    until("the one that works is asked again soon", || pauses("config").iter().any(|pause| *pause < long).then_some(()));
    let idle = until("the other one is asked again too", || Some(pauses(".claude-work")).filter(|pauses| !pauses.is_empty()));
    assert!(idle.iter().all(|pause| *pause >= long), "{idle:?}");
}

/// It says how much is used when it is asked, and never that it was opened by this app.
const REPORTING_STAND_IN: &str = r#"#!/bin/sh
case "$CLAUDE_CONFIG_DIR" in */1-*) who=work used=2 ;; */2-*) who=me used=99 ;; *) who=me used=56 ;; esac
case "$1" in
agents) echo '[]' ;;
--version) echo '2.1.317 (Claude Code)' ;;
auth) echo "{\"loggedIn\":true,\"email\":\"$who@example.com\",\"orgId\":\"$who\"}"; echo "$CLAUDE_CONFIG_DIR" >> "$0-asked" ;;
-p) [ "$2" = /usage ] && echo "{\"type\":\"assistant\",\"usage_report\":{\"rate_limits\":{\"limits\":[{\"kind\":\"weekly_all\",\"percent\":$used,\"resets_at\":null},{\"kind\":\"weekly_scoped\",\"percent\":77,\"resets_at\":null,\"scope\":{\"model\":{\"display_name\":\"Fable\"}}}]}}}" ;;
esac
"#;

/// The user opens Claude Code in their own terminal, and a second account with `cswap run`. Nothing was opened here, and
/// what was written down here is days old.
#[test]
fn every_account_has_the_numbers_of_now_wherever_it_was_opened() {
    let place = place(REPORTING_STAND_IN);
    let cswap = place.base.join("home/.claude-swap-backup/sessions");
    for folder in ["1-work_example.com", "2-me_example.com"] {
        fs::create_dir_all(cswap.join(folder).join("sessions")).unwrap();
        fs::write(cswap.join(folder).join(".claude.json"), "{}").unwrap();
    }
    fs::create_dir_all(place.base.join("data/usage")).unwrap();
    fs::write(place.base.join("data/usage/claude.json"), r#"{"at":5,"limits":{"seven_day":{"used_percentage":12,"resets_at":null}}}"#).unwrap();
    let (_app, window) = started();
    let state = || call(&window, "get_state", json!({})).unwrap()[0].clone();
    let accounts = || state()["accounts"].as_array().cloned().unwrap_or_default().into_iter().filter(|a| a["tool"] == "claude").collect::<Vec<_>>();
    let used = |a: &Value| a["limits"].as_array().unwrap().iter().map(|l| (l["models"].as_str().unwrap_or("").to_string(), l["percent"].as_f64().unwrap())).collect::<Vec<_>>();
    let week = |percent: f64| vec![(String::new(), percent), ("Fable".to_string(), 77.0)];
    until("the usual one has the numbers of now", || accounts().first().filter(|a| used(a) == week(56.0)).cloned());

    // Nobody has the second one open. It is there, and it is not asked. The third is the usual one once more.
    let two = until("the one of cswap is there", || Some(accounts()).filter(|all| all.len() == 2));
    assert_eq!((&two[1]["id"], &two[1]["email"], &two[1]["watched"], used(&two[1])), (&json!("claude@cswap-1"), &json!("work_example.com"), &json!(true), vec![]));
    assert_eq!(call(&window, "ask_accounts", json!({})), Ok(Value::Null));
    let asked = || fs::read_to_string(place.base.join("claude-asked")).unwrap();
    assert!(!asked().contains("claude-swap-backup"), "its sign-in can be an old copy");

    // Now it is. Its agent is on the board, and its numbers are those of its own plan.
    let mut agent = std::process::Command::new("/bin/sleep").arg("60").spawn().unwrap();
    let status = json!({ "pid": agent.id(), "sessionId": "s-1", "cwd": place.base, "status": "idle" });
    fs::write(cswap.join(format!("1-work_example.com/sessions/{}.json", agent.id())), status.to_string()).unwrap();
    let board = || state()["groups"].as_array().into_iter().flatten().flat_map(|g| g["sessions"].as_array().cloned().unwrap_or_default()).find(|s| s["account"] == "cswap-1");
    until("its agent is on the board", board);
    let work = until("it is asked", || accounts().into_iter().find(|a| a["email"] == "work@example.com" && used(a) == week(2.0)));
    assert_eq!(work["id"], "claude@cswap-1");
    assert!(!asked().contains("/2-me"), "nobody has that one open");
    let folder = place.base.to_str().unwrap();
    assert_eq!(call(&window, "rule_put", json!({ "tool": "claude", "folder": folder, "name": "cswap-1" })), Err(json!("noAccount")), "cswap opens it, and not this app");
    let _ = agent.kill();
    let _ = agent.wait();

    // What was said last is still known when nobody has it open any more.
    until("its agent is gone", || board().is_none().then_some(()));
    assert_eq!(accounts().iter().find(|a| a["id"] == "claude@cswap-1").map(used), Some(week(2.0)));
    let kept = fs::read_to_string(place.base.join("data/usage/claude-cswap-1.json")).unwrap();
    assert!(kept.contains("Fable") && !kept.contains("example.com"), "{kept}");
}

/// Who is signed in to the account "slow" it says only once there is a file "go", or after two minutes. Before it ends
/// it saves something, as the real one does with a sign-in that it has renewed.
const SLOW_STAND_IN: &str = r#"#!/bin/sh
case "$1" in
agents) echo '[]' ;;
--version) echo '2.1.317 (Claude Code)' ;;
auth)
	case "$CLAUDE_CONFIG_DIR" in *-slow) ;; *) echo '{"loggedIn":true,"email":"usual@example.com"}'; exit ;; esac
	echo $$ >> "$0-asked"
	tries=0; while [ ! -e "$0-go" ] && [ $tries -lt 1200 ]; do tries=$((tries + 1)); sleep 0.1; done
	echo '{"loggedIn":true,"email":"slow@example.com"}' && echo saved >> "$0-saved" ;;
esac
"#;

/// One that is ended while it renews a sign-in can cost the user that sign-in.
#[test]
fn the_question_who_is_signed_in_is_never_ended_and_never_asked_twice_at_once() {
    let place = place(SLOW_STAND_IN);
    let file = |name: &str| fs::read_to_string(place.base.join(format!("claude-{name}"))).unwrap_or_default();
    let (_app, window) = started();
    let account = |id: &str| {
        let state = call(&window, "get_state", json!({})).unwrap();
        state[0]["accounts"].as_array().and_then(|all| all.iter().find(|a| a["id"] == id).cloned())
    };
    assert_eq!(call(&window, "add_account", json!({ "tool": "claude", "name": "slow" })), Ok(json!("slow")));
    let slow: u32 = until("it is asked", || file("asked").lines().next().and_then(|pid| pid.parse().ok()));
    let alone = || {
        assert!(running(&[slow]).contains_key(&slow), "nobody ends it");
        assert_eq!(file("asked").lines().count(), 1, "and nobody asks once more");
    };
    // The first time that the user wants it asked can come while it has only just begun.
    assert_eq!(call(&window, "ask_accounts", json!({})), Ok(Value::Null));
    alone();
    assert_eq!(until("the page can say so", || account("claude@slow").filter(|a| a["unanswered"] == true))["signedIn"], Value::Null);
    let began = Instant::now();
    assert_eq!(call(&window, "ask_accounts", json!({})), Ok(Value::Null));
    assert!(began.elapsed() < Duration::from_secs(10), "nor does anybody wait for it");
    assert_eq!(until("the others are asked", || account("claude").filter(|a| a["email"] != ""))["unanswered"], Value::Null);
    alone();
    // Without the switch nothing is asked. What has been asked before that still goes on.
    let switch = |on: bool| call(&window, "set_settings", json!({ "patch": { "usage": on } })).unwrap();
    switch(false);
    until("nothing is known any more", || account("claude").filter(|a| a["email"] == ""));
    switch(true);
    until("it is asked again", || account("claude").filter(|a| a["email"] != ""));
    until("and the slow one has still not answered", || account("claude@slow").filter(|a| a["unanswered"] == true));
    alone();

    fs::write(place.base.join("claude-go"), "").unwrap();
    let said = until("what it says at last counts", || account("claude@slow").filter(|a| a["email"] == "slow@example.com"));
    assert_eq!((&said["signedIn"], &said["unanswered"], file("saved").as_str()), (&json!(true), &Value::Null, "saved\n"));
    until("and it is asked again after its pause, as any other", || (file("asked").lines().count() == 2).then_some(()));
}

/// Two looks can go on at the same time, and the one that began first can end last. What it has seen is older then.
#[test]
fn an_older_look_does_not_take_the_place_of_a_newer_one() {
    let place = place(RESTING_STAND_IN);
    let (app, window) = started();
    let hub: &Hub = &app.state::<Hub>();
    until("the board has been drawn", || lock(&hub.latest).0.is_some().then_some(()));
    hub.find_accounts_with(|folders| {
        assert_eq!(call(&window, "add_account", json!({ "tool": "claude", "name": "work" })), Ok(json!("work")));
        folders.list()
    });
    assert_eq!(hub.account(CLAUDE, "work").map(|account| account.name), Ok("work".to_string()), "the page has just been told that it is there");

    let look = |history: &mut History, accounts: &[Account]| history.list(accounts, &antigravity_dir(&hub.home));
    let has = |list: &[Past]| list.iter().any(|one| one.key == "past:claude:new-1");
    let older = past_with(hub, |history, accounts| {
        let list = look(history, accounts);
        let record = place.base.join("config/projects/any/new-1.jsonl");
        fs::create_dir_all(record.parent().unwrap()).unwrap();
        fs::write(&record, json!({ "type": "user", "cwd": place.base, "entrypoint": "cli", "message": { "content": "please" } }).to_string()).unwrap();
        assert!(has(&past_with(hub, look)));
        list
    });
    assert!(hub.session_or_past("past:claude:new-1").is_some(), "the page has it in its list, and can go on with it");
    assert!(has(&older), "and whoever has asked before gets the newer one too");
}

/// The file with what the user has set up before the app starts: "work", and "never", which was added and not used yet, so
/// that only this file knows of it. Each has a rule for the folder of its name. A conversation that the usual account keeps
/// has gone on with "work".
fn set_up_accounts(place: &Place) -> PathBuf {
    let (base, work) = (&place.base, place.base.join("work"));
    for folder in ["home/.claude-work/sessions", "home/.claude-never/sessions", "config/projects/any", "data", "work/work", "work/never", "work/talk"] {
        fs::create_dir_all(base.join(folder)).unwrap();
    }
    fs::write(base.join("home/.claude-work/.claude.json"), "{}").unwrap();
    let said = json!({ "type": "user", "cwd": work.join("talk"), "entrypoint": "cli", "message": { "content": "please" } });
    fs::write(base.join("config/projects/any/old-1.jsonl"), said.to_string()).unwrap();
    let rule = |name: &str| json!({ "tool": "claude", "folder": work.join(name), "name": name });
    let saved = json!({ "added": ["claude@work", "claude@never"], "chosen": {}, "moved": [["old-1", "work"]], "rules": [rule("never"), rule("work")] });
    let file = base.join("data/accounts.json");
    fs::write(&file, saved.to_string()).unwrap();
    file
}

/// Another program holds this file for a moment: a link to a folder is in its place, which nobody can read as a file.
/// Whoever calls what comes back has the file again as it was, and knows that nobody has tried to write over it.
/// The file goes and comes back in one step each. With a moment in which nothing is there, a look of the app in that
/// moment took it for a first start: the choices in the file were never read then, and the test that waits for them
/// failed, on some computers every time.
fn out_of_reach(file: &Path) -> impl FnOnce() {
    let (file, aside, folder, link) = (file.to_path_buf(), file.with_extension("aside"), file.with_extension("held"), file.with_extension("link"));
    fs::copy(&file, &aside).unwrap();
    fs::create_dir(&folder).unwrap();
    std::os::unix::fs::symlink(&folder, &link).unwrap();
    fs::rename(&link, &file).unwrap();
    move || {
        let untouched = !file.with_extension("json.new").exists() && fs::symlink_metadata(&file).is_ok_and(|about| about.is_symlink());
        assert!(untouched, "nothing is written over what nobody could read");
        fs::rename(aside, file).unwrap();
        fs::remove_dir(folder).unwrap();
    }
}

/// The user may have said that nobody is asked anything.
#[test]
fn while_nobody_can_read_the_settings_neither_github_nor_a_tool_is_asked() {
    let place = place(ASKED_STAND_IN);
    let file = |name: &str| place.base.join(format!("claude-{name}"));
    fs::create_dir(file("asked")).unwrap();
    fs::write(file("version"), "2.1.317 (Claude Code)\n").unwrap();
    fs::create_dir(place.base.join("data")).unwrap();
    let settings = place.base.join("data/settings.json");
    fs::write(&settings, json!({ "lang": "zh", "mostWorking": 3 }).to_string()).unwrap();
    let again = out_of_reach(&settings);

    let (app, window) = started();
    let hub: &Hub = &app.state::<Hub>();
    let change = || call(&window, "set_settings", json!({ "patch": { "notify": "all" } }));
    let asked = || file("versions").exists() || fs::read_dir(file("asked")).unwrap().next().is_some();
    let shown = || call(&window, "get_state", json!({})).unwrap()[0]["settings"].clone();
    // This waits until the tools would have been asked.
    assert_eq!(call(&window, "ask_accounts", json!({})), Ok(Value::Null));
    assert!(!asked() && !update::is_due(hub, UNIX_EPOCH));
    let now = until("the board has been drawn", || Some(shown()).filter(Value::is_object));
    assert_eq!([&now["lang"], &now["updates"], &now["usage"]], [&json!("auto"), &json!(false), &json!(false)]);
    assert_eq!(change(), Err(json!("settingsUnread")));

    // The page has the user's choices with the next look at the board, and they ask for both.
    again();
    until("they are there", || Some(shown()).filter(|now| now["lang"] == "zh" && now["mostWorking"] == 3 && now["updates"] == true && now["usage"] == true));
    assert!(update::is_due(hub, UNIX_EPOCH));
    until("the tool is asked", || asked().then_some(()));
    let changed = change().unwrap();
    assert_eq!([&changed["lang"], &changed["notify"]], ["zh", "all"]);
}

/// Nobody knows then which account a folder has.
#[test]
fn while_nobody_knows_the_rules_no_account_is_chosen_silently() {
    let place = place(RESTING_STAND_IN);
    let (file, work, theirs) = (set_up_accounts(&place), place.base.join("work/work"), place.base.join("home/.claude-work"));
    let saved = fs::read_to_string(&file).unwrap();
    let again = out_of_reach(&file);

    let (app, window) = started();
    let hub: &Hub = &app.state::<Hub>();
    let board = |key: &str| call(&window, "get_state", json!({})).unwrap()[0][key].clone();
    until("the page can say so", || (board("accountsUnread") == true).then_some(()));
    let open = |more: Value| {
        let mut new = json!({ "tool": "claude", "folder": work });
        new.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        call(&window, "open_here", json!({ "what": { "new": new }, "cols": 90, "rows": 30, "output": "__CHANNEL__:7" }))
    };
    let unread = Err(json!("accountsUnread"));
    assert_eq!(open(json!({})), unread, "nobody has said which one");
    assert_eq!(open(json!({ "account": "never" })), unread, "it can be there: only the file says so");
    assert_eq!(hub.account(ANTIGRAVITY, "never").err(), Some("noAccount"), "of this tool there is only one, and no file says anything else");
    for (command, what) in [("rule_put", json!({ "tool": "claude", "folder": work, "name": "" })), ("rule_remove", json!({ "tool": "claude", "folder": work })), ("choose_account", json!({ "tool": "claude", "name": "work" })), ("add_account", json!({ "tool": "claude", "name": "lab" }))] {
        assert_eq!(call(&window, command, what), unread, "{command}");
    }
    assert!(!place.base.join("home/.claude-lab").exists(), "nothing of that has happened");
    // The menu of the icon has no room for a reason, so the window says it, beside the accounts.
    let (send, told) = channel();
    for event in ["settings-asked", "refused"] {
        let send = send.clone();
        app.listen_any(event, move |event| send.send(event.payload().to_string()).unwrap());
    }
    let refused = || {
        menu_chosen(app.handle(), "use:claude@work");
        [(); 2].map(|()| told.recv_timeout(Duration::from_secs(5)).unwrap_or_default())
    };
    assert_eq!(refused(), ["\"accounts\"", "\"accountsUnread\""]);
    assert_eq!(call(&window, "rule_for", json!({ "tool": "claude", "folder": work })), Ok(Value::Null));
    // What the user has picked is certain, and a tool with one account has no rules.
    let seen = || until("it starts", || fs::read_to_string(work.join("account")).ok().filter(|text| text.ends_with('\n')));
    open(json!({ "account": "work" })).unwrap();
    assert_eq!(seen(), format!("{}\n", theirs.display()));

    again();
    assert_eq!(fs::read_to_string(&file).unwrap(), saved);
    hub.find_accounts();
    hub.refresh_now();
    until("the board has them", || (board("rules")[1]["name"] == "work" && board("accountsUnread") == false).then_some(()));
    fs::remove_file(work.join("account")).unwrap();
    open(json!({})).unwrap();
    assert_eq!(seen(), format!("{}\n", theirs.display()), "and the rule counts again");
    menu_chosen(app.handle(), "use:claude");
    assert_eq!(told.recv_timeout(Duration::from_secs(5)).as_deref(), Ok("null"), "a choice that has worked ends what was said of the last one, and brings nothing up");
    fs::create_dir(file.with_extension("json.new")).unwrap(); // in the way of the draft, as when the disk is full
    assert_eq!(refused(), ["\"accounts\"", "\"failed\""]);
    lock(&hub.terminals).open.values().for_each(|open| open.pty.close());
    until("all have ended", || lock(&hub.terminals).open.is_empty().then_some(()));
}

#[test]
fn an_account_can_have_the_setup_of_the_usual_one() {
    let lined = Lined::with(RESTING_STAND_IN, &[]);
    let (config, work, own) = (lined.place.base.join("config"), lined.place.base.join("home/.claude-work"), lined.place.base.join("home/.claude-own"));
    fs::create_dir_all(config.join("skills/review")).unwrap();
    fs::write(config.join("settings.json"), "{}").unwrap();
    fs::write(config.join(".claude.json"), r#"{"oauthAccount":{},"mcpServers":{"demo":{"command":"demo"}}}"#).unwrap();
    let does = |command: &str, what: Value| call(&lined.window, command, what);
    assert_eq!(does("add_account", json!({ "tool": "claude", "name": "work", "share": true })), Ok(json!("work")));
    assert_eq!(does("add_account", json!({ "tool": "claude", "name": "own", "share": false })), Ok(json!("own")));
    assert_eq!((fs::read_link(work.join("settings.json")).ok(), work.join("skills/review").is_dir(), work.join(".claude.json").exists()), (Some(config.join("settings.json")), true, false));
    assert_eq!(fs::read_dir(&own).unwrap().count(), 0);

    // With the servers of the usual one, which are in no folder of settings. What the user has made since is there too.
    fs::create_dir(config.join("commands")).unwrap();
    let args = |folder: &str, account: &str| {
        lined.ask(folder, json!({ "account": account }), None).unwrap();
        lined.account_in(&lined.folder(folder));
        fs::read_to_string(lined.folder(folder).join("args")).unwrap()
    };
    let servers = format!("--mcp-config {} --settings ", config.join(".claude.json").display());
    assert!(args("one", "work").starts_with(&servers) && work.join("commands").is_dir());
    for (folder, account) in [("two", "own"), ("three", "")] {
        let args = args(folder, account);
        assert!(args.starts_with("--settings "), "{account}: {args}");
    }

    // The user wants it for an account that has something of its own by now. That stays, and they are told.
    fs::write(own.join("settings.json"), "its own").unwrap();
    assert_eq!(does("share_account", json!({ "tool": "claude", "name": "own" })), Ok(json!(["settings.json"])));
    assert_eq!((fs::read_to_string(own.join("settings.json")).unwrap().as_str(), own.join("skills").is_dir()), ("its own", true));
    assert!(args("four", "own").starts_with(&servers));
    until("the page knows", || lined.account("claude@own").filter(|a| a["shares"] == true));
    assert_eq!(does("share_account", json!({ "tool": "claude", "name": "" })), Err(json!("noAccount")), "it is the one that has it");
    lined.end();
}

/// Nothing is read of these. Which folder they have to use is said all the same, and with which words they open.
#[test]
fn an_agent_of_another_tool_works_with_the_account_that_was_chosen() {
    let place = place(RESTING_STAND_IN);
    for tool in ["grok", "openclaw"] {
        let file = place.base.join("bin").join(tool);
        fs::write(&file, "#!/bin/sh\necho \"$*\" > args\necho \"$GROK_HOME$OPENCLAW_STATE_DIR\" > account\nsleep 60\n").unwrap();
        std::process::Command::new("/bin/chmod").arg("+x").arg(&file).status().unwrap();
    }
    let (app, window) = started();
    let hub: &Hub = &app.state::<Hub>();
    until("the tools are found", || lock(&hub.latest).0.as_ref().filter(|board| board.tools.iter().any(|t| t.id == "grok" && t.installed)).map(|_| ()));
    let accounts = || lock(&hub.latest).0.as_ref().map_or(vec![], |board| board.accounts.iter().filter(|a| a.tool == "grok").map(|a| a.name.clone()).collect::<Vec<_>>());
    assert_eq!(accounts(), Vec::<String>::new());
    let gets = |tool: &str, account: &str| {
        let folder = place.base.join("work").join(format!("{tool}-{account}"));
        fs::create_dir_all(&folder).unwrap();
        let what = json!({ "new": { "tool": tool, "folder": folder, "account": account } });
        let id = open(app.handle(), serde_json::from_value(what).unwrap(), 100, 30, None, By::User, &|_| Ok(())).unwrap();
        let read = |name: &str| until("it has started", || fs::read_to_string(folder.join(name)).ok().filter(|text| text.ends_with('\n'))).trim_end().replace(&place.base.display().to_string(), "");
        let s = until("it is on the board", || hub.session_in(id));
        (read("args"), read("account"), s.account)
    };
    for tool in ["grok", "openclaw"] {
        assert_eq!(call(&window, "add_account", json!({ "tool": tool, "name": "work", "share": true })), Ok(json!("work")));
    }
    let says = |words: &str, folder: &str, account: &str| (words.to_string(), folder.to_string(), account.to_string());
    assert_eq!((gets("grok", ""), gets("grok", "work")), (says("", "", ""), says("", "/home/.grok-work", "work")));
    assert_eq!((gets("openclaw", ""), gets("openclaw", "work")), (says("tui", "", ""), says("chat", "/home/.openclaw-work", "work")));
    until("the page has both", || (accounts() == ["", "work"]).then_some(()));
    lock(&hub.terminals).open.values().for_each(|open| open.pty.close());
    until("all have ended", || lock(&hub.terminals).open.is_empty().then_some(()));
}

#[test]
fn an_account_can_be_renamed_and_taken_off_the_list_but_not_while_something_runs_with_it() {
    let lined = Lined::with(RESTING_STAND_IN, &[]);
    lined.with_accounts();
    let hub = lined.app.state::<Hub>();
    let does = |command: &str, what: Value| call(&lined.window, command, what);
    let work = json!({ "tool": "claude", "name": "work" });
    assert_eq!(does("rename_account", json!({ "tool": "claude", "name": "work", "label": "Company" })), Ok(Value::Null));
    until("the page knows", || lined.account("claude@work").filter(|a| a["label"] == "Company"));

    fs::create_dir(lined.place.base.join("home/.claude-work/sessions")).unwrap();
    lined.ask("busy", json!({ "account": "work" }), None).unwrap();
    until("it is on the board", || lined.account("claude@work").and_then(|_| hub.session_in(*lock(&hub.terminals).open.keys().next()?)));
    assert_eq!(does("forget_account", work.clone()), Err(json!("accountBusy")));
    assert_eq!(does("forget_account", json!({ "tool": "claude", "name": "home" })), Ok(Value::Null), "nothing runs with that one");
    lock(&hub.terminals).open.values().for_each(|open| open.pty.close());
    until("it is taken off", || does("forget_account", work.clone()).map_err(|code| assert_eq!(code, json!("accountBusy"))).ok());
    until("the page knows", || lined.account("claude@work").is_none().then_some(()));
    assert!(lined.place.base.join("home/.claude-work").is_dir());
    assert_eq!(does("forget_account", work), Err(json!("noAccount")));
    lined.end();
}

/// Its file is in the folder that both accounts share, so the folder does not say who it was with.
#[test]
fn a_conversation_that_began_with_an_added_account_goes_on_with_that_one() {
    let lined = Lined::with(RESTING_STAND_IN, &[]);
    let hub = lined.app.state::<Hub>();
    let (any, folder) = (lined.place.base.join("config/projects/any"), lined.folder("talk"));
    fs::create_dir_all(&any).unwrap();
    call(&lined.window, "add_account", json!({ "tool": "claude", "name": "work", "share": true })).unwrap();
    fs::create_dir_all(lined.place.base.join("home/.claude-work/sessions")).unwrap();
    lined.ask("talk", json!({ "account": "work" }), None).unwrap();
    assert_eq!(lined.account_in(&folder), "home/.claude-work");
    let id = until("it is on the board", || lock(&hub.terminals).open.keys().next().and_then(|id| hub.session_in(*id))).session_id.unwrap();
    let said = json!({ "type": "user", "cwd": folder, "entrypoint": "cli", "message": { "content": "please" } });
    fs::write(any.join(format!("{id}.jsonl")), said.to_string()).unwrap();
    until("it is kept with whom it goes on", || {
        let list = lock(&hub.shared).clone();
        lock(&hub.accounts).moved_to(&list, CLAUDE, &id).map(|a| assert_eq!(a.name, "work"))
    });
    lock(&hub.terminals).open.values().for_each(|open| open.pty.close());
    until("it has ended", || lock(&hub.terminals).open.is_empty().then_some(()));

    let key = format!("past:claude:{id}");
    let listed = call(&lined.window, "past", json!({})).unwrap();
    assert_eq!(listed.as_array().unwrap().iter().find(|p| p["key"] == key).expect("it is listed once")["account"], "work");
    fs::remove_file(folder.join("account")).unwrap();
    let goes_on = || call(&lined.window, "open_here", json!({ "what": { "continue": { "key": key, "shown": "work" } }, "cols": 90, "rows": 30, "output": "__CHANNEL__:7" }));
    until("its program is gone", || goes_on().map_err(|code| assert_eq!(code, json!("isOpen"))).ok());
    assert_eq!(lined.account_in(&folder), "home/.claude-work");
    let args = fs::read_to_string(folder.join("args")).unwrap();
    assert!(args.ends_with(&format!(" --resume {id}\n")), "it has it itself, so it finds it by its id: {args}");
    lined.end();
}

/// The file alone knows that it has gone on with another account than the one that keeps it.
#[test]
fn a_conversation_from_before_goes_on_only_once_it_is_known_with_which_account() {
    let place = place(RESTING_STAND_IN);
    let (file, talk) = (set_up_accounts(&place), place.base.join("work/talk"));
    let day = place.base.join("codex/sessions/2026/12/20");
    fs::create_dir_all(&day).unwrap();
    let meta = json!({ "timestamp": "2026-12-20T10:00:00Z", "type": "session_meta", "payload": { "id": "old-2", "session_id": "old-2", "timestamp": "2026-12-20T10:00:00Z", "cwd": talk, "source": "cli" } });
    let said = json!({ "type": "event_msg", "payload": { "type": "item_completed", "item": { "type": "UserMessage", "content": [{ "text": "hello" }] } } });
    fs::write(day.join("rollout-old-2.jsonl"), format!("{meta}\n{said}\n")).unwrap();
    let again = out_of_reach(&file);

    let (app, window) = started();
    let hub: &Hub = &app.state::<Hub>();
    until("the board has been drawn", || lock(&hub.latest).0.is_some().then_some(()));
    let listed = call(&window, "past", json!({})).unwrap();
    let one = |key: &str| listed.as_array().unwrap().iter().find(|p| p["key"] == key).cloned().expect("it is on the list");
    assert_eq!(one("past:claude:old-1")["account"], Value::Null, "nobody can say more than who keeps it");
    let goes_on = |key: &str, account: Option<&str>, shown: &str| call(&window, "open_here", json!({ "what": { "continue": { "key": key, "account": account, "shown": shown } }, "cols": 90, "rows": 30, "output": "__CHANNEL__:7" }));
    let all_end = || {
        lock(&hub.terminals).open.values().for_each(|open| open.pty.close());
        until("all have ended", || lock(&hub.terminals).open.is_empty().then_some(()));
    };
    assert_eq!(goes_on("past:claude:old-1", None, ""), Err(json!("accountsUnread")));
    assert!(lock(&hub.terminals).open.is_empty() && !talk.join("account").exists(), "nothing has begun");
    assert!(goes_on("past:codex:old-2", None, "").is_ok(), "one of Codex goes on with nobody else, so there is nothing to know");
    all_end();

    // With an account that the user names it goes on, and that is the first to read the file again.
    again();
    let seen = || until("it starts", || fs::read_to_string(talk.join("account")).ok().filter(|text| text.ends_with('\n')));
    goes_on("past:claude:old-1", Some("work"), "").unwrap();
    let theirs = format!("{}\n", place.base.join("home/.claude-work").display());
    assert_eq!(seen(), theirs);
    assert!(hub.account(CLAUDE, "never").is_ok(), "all that the file knows of is there at once");
    all_end();
    // The list is still the one from before. What is known now counts, and whoever has not seen that is told first.
    fs::remove_file(talk.join("account")).unwrap();
    until("its program is gone", || (goes_on("past:claude:old-1", None, "") == Err(json!("otherAccount"))).then_some(()));
    assert!(lock(&hub.terminals).open.is_empty() && !talk.join("account").exists(), "nothing has begun");
    goes_on("past:claude:old-1", None, "work").unwrap();
    assert_eq!(seen(), theirs);
    assert_eq!(serde_json::from_str::<Value>(&fs::read_to_string(&file).unwrap()).unwrap()["moved"], json!([["old-1", "work"]]));
    all_end();
}

/// The page can have asked for the list long ago. Whatever has happened since, "Continue" starts the account that the user
/// sees there, or nothing.
#[test]
fn a_conversation_from_before_never_goes_on_with_an_account_that_the_user_has_not_seen() {
    let place = place(RESTING_STAND_IN);
    let (file, talk) = (set_up_accounts(&place), place.base.join("work/talk"));
    let (app, window) = started();
    let hub: &Hub = &app.state::<Hub>();
    until("the board has been drawn", || lock(&hub.latest).0.is_some().then_some(()));
    let listed = || {
        let past = call(&window, "past", json!({})).unwrap();
        past.as_array().unwrap().iter().find(|p| p["key"] == "past:claude:old-1").expect("it is on the list")["account"].clone()
    };
    let goes_on = |account: Option<&str>, shown: &str| call(&window, "open_here", json!({ "what": { "continue": { "key": "past:claude:old-1", "account": account, "shown": shown } }, "cols": 90, "rows": 30, "output": "__CHANNEL__:7" }));
    let moved = || serde_json::from_str::<Value>(&fs::read_to_string(&file).unwrap()).unwrap()["moved"].clone();
    /// Until the program of the last one is gone: before that no other answer comes.
    fn at_last(ask: impl Fn() -> Result<Value, Value>) -> Result<Value, Value> {
        until("its program is gone", || Some(ask()).filter(|answer| *answer != Err(json!("isOpen"))))
    }
    // It goes on, and this is the folder of the account that it has got. Then it ends.
    let gets = |account: Option<&str>, shown: &str| {
        at_last(|| goes_on(account, shown)).unwrap();
        let seen = until("it starts", || fs::read_to_string(talk.join("account")).ok().filter(|text| text.ends_with('\n')));
        lock(&hub.terminals).open.values().for_each(|open| open.pty.close());
        until("it has ended", || lock(&hub.terminals).open.is_empty().then_some(()));
        fs::remove_file(talk.join("account")).unwrap();
        Path::new(seen.trim_end()).strip_prefix(&place.base).unwrap().to_str().unwrap().to_string()
    };
    let refused = |shown: &str| {
        let before = moved();
        assert_eq!(at_last(|| goes_on(None, shown)), Err(json!("otherAccount")), "shown: {shown}");
        assert!(lock(&hub.terminals).open.is_empty() && !talk.join("account").exists(), "nothing has begun");
        assert_eq!(moved(), before);
    };
    assert_eq!(listed(), "work", "the file says so");
    // The user picks the usual one. The page still has the list from before, and so has the app.
    assert_eq!(gets(Some(""), "work"), "config");
    assert_eq!(moved(), json!([]));
    refused("work");
    assert_eq!(gets(None, ""), "config", "also before anybody asks for the list again");
    assert_eq!((moved(), listed()), (json!([]), Value::Null));
    // And the other way round.
    assert_eq!(gets(Some("work"), ""), "home/.claude-work");
    refused("");
    assert_eq!(gets(None, "work"), "home/.claude-work");
    assert_eq!((moved(), listed()), (json!([["old-1", "work"]]), json!("work")));
}

/// An account that was only added is known to the file alone, and a rule for it must not wait for the next look.
#[test]
fn what_only_the_file_knows_counts_as_soon_as_a_change_has_read_it() {
    let place = place(RESTING_STAND_IN);
    let (file, talk) = (set_up_accounts(&place), place.base.join("work/talk"));
    let (app, window) = started();
    let hub: &Hub = &app.state::<Hub>();
    until("the board has been drawn", || lock(&hub.latest).0.is_some().then_some(()));
    let does = |command: &str, what: Value| assert_eq!(call(&window, command, what), Ok(Value::Null), "{command}");
    let changes: [(&str, &dyn Fn()); 4] = [
        ("a new rule", &|| does("rule_put", json!({ "tool": "claude", "folder": talk, "name": "" }))),
        ("one that goes", &|| does("rule_remove", json!({ "tool": "claude", "folder": talk }))),
        ("a choice", &|| does("choose_account", json!({ "tool": "claude", "name": "" }))),
        ("one in the icon's menu", &|| menu_chosen(app.handle(), "use:claude")),
    ];
    for (what, change) in changes {
        let again = out_of_reach(&file);
        *lock(&hub.accounts) = Accounts::open(file.clone(), &hub.home); // as if the app had just started
        hub.find_accounts();
        assert!(hub.account(CLAUDE, "never").is_err(), "{what}: nobody knows of it");
        again();
        change();
        assert_eq!(hub.account(CLAUDE, "never").map(|account| account.name), Ok("never".to_string()), "{what}");
    }
}

/// A disk that does not answer until the sender is dropped, or for two minutes. The accounts and the conversations from
/// before are looked for on it, and nobody waits for that but the one who looks.
#[test]
fn the_board_goes_on_while_a_disk_with_accounts_or_conversations_does_not_answer() {
    let place = place(COUNTING_STAND_IN);
    let record = place.base.join("config/projects/any/old-1.jsonl");
    fs::create_dir_all(record.parent().unwrap()).unwrap();
    fs::write(&record, json!({ "type": "user", "cwd": place.base, "entrypoint": "cli", "message": { "content": "please" } }).to_string()).unwrap();
    let (app, window) = started();
    let hub: &Hub = &app.state::<Hub>();
    until("the board has been drawn", || lock(&hub.latest).0.is_some().then_some(()));
    let listed = |past: &[Past]| past.iter().any(|one| one.key == "past:claude:old-1");
    assert!(listed(&past(app.state())));

    let hangs = |look: &(dyn Fn(&dyn Fn()) + Sync), goes_on: &dyn Fn()| {
        std::thread::scope(|scope| {
            let (go, held) = channel::<()>();
            let (begins, began) = channel();
            scope.spawn(move || {
                look(&|| {
                    begins.send(()).unwrap();
                    let _ = held.recv_timeout(Duration::from_secs(120));
                })
            });
            began.recv_timeout(Duration::from_secs(20)).expect("it looks");
            goes_on();
            drop(go);
        });
    };
    let accounts = |wait: &dyn Fn()| {
        hub.find_accounts_with(|folders| {
            wait();
            folders.list()
        });
    };
    hangs(&accounts, &|| {
        assert!(hub.look_now(Duration::from_secs(20)), "the board goes on");
        assert_eq!(call(&window, "choose_account", json!({ "tool": "claude", "name": "" })), Ok(Value::Null));
    });
    let conversations = |wait: &dyn Fn()| {
        let list = past_with(hub, |history, accounts| {
            wait();
            history.list(accounts, &antigravity_dir(&hub.home))
        });
        assert!(listed(&list));
    };
    hangs(&conversations, &|| {
        // In a thread of its own: if it has to wait, this says so and does not hang.
        std::thread::scope(|scope| {
            let (send, said) = channel();
            scope.spawn(move || send.send(hub.session_or_past("past:claude:old-1").is_some()));
            assert_eq!(said.recv_timeout(Duration::from_secs(20)), Ok(true), "one can still be read and gone on with");
        });
    });
    assert!(hub.session_or_past("past:claude:old-1").is_some());
}

/// The user has said yes to the end of an agent that has nothing to do, and what the page shows can be old.
#[test]
fn an_agent_is_closed_as_an_idle_one_only_while_it_is() {
    let place = place(RESTING_STAND_IN);
    let (app, window) = started();
    let hub = app.state::<Hub>();
    let says = |s: &Session, status: &str| says(&place, s, status);
    let close = |s: &Session, force: bool| call(&window, "stop", json!({ "key": s.key, "remove": false, "force": force, "window": false, "since": s.since }));
    let runs = |s: &Session| !running(&[s.pid.unwrap()]).is_empty();
    let listed = |id: u32| {
        until("it has been idle for long", || {
            hub.look_now(BOARD_LOOKS);
            hub.session_in(id).filter(|s| auto::idle_long(s, now_ms()).is_some())
        })
    };
    let changed = Err(json!("changed"));

    let agents = ["begins", "rests"].map(|name| Agent::new(&window, &place, "claude", name, None));
    // The slower setting: without being asked the board looks only every five seconds.
    call(&window, "set_settings", json!({ "patch": { "refreshMs": 5000 } })).unwrap();
    let [begins, rests] = agents.each_ref().map(|agent| listed(agent.id));
    says(&begins, "busy");
    assert_eq!(close(&begins, false), changed, "it works");
    says(&begins, "idle");
    assert_eq!(close(&begins, false), changed, "it has done something since then, and nobody has seen that yet");
    // The board goes by what it could read last while the file is half written. By then the agent can have begun to work.
    let file = place.base.join(format!("config/sessions/{}.json", rests.pid.unwrap()));
    let whole = fs::read(&file).unwrap();
    fs::write(&file, "{\"pid\":").unwrap();
    assert_eq!(close(&rests, false), changed, "nobody can tell what it does now");
    fs::write(&file, whole).unwrap();
    assert!(runs(&begins) && runs(&rests));
    assert_eq!(close(&rests, false), Ok(Value::Null));
    until("this one has ended", || (!runs(&rests)).then_some(()));
    until("its terminal too", || (lock(&hub.terminals).open.len() == 1).then_some(()));
    assert_eq!((close(&rests, false), close(&rests, true)), (changed.clone(), Ok(Value::Null)), "it is gone: only the second yes has got what it was for");

    // One in the user's own shell, which does not end when it is asked to. Minutes can go by before the second yes.
    let folder = place.base.join("work/stays");
    fs::create_dir_all(&folder).unwrap();
    let shell = call(&window, "open_here", json!({ "what": { "shell": { "folder": folder } }, "cols": 90, "rows": 30, "output": "__CHANNEL__:7" })).unwrap().as_u64().unwrap() as u32;
    call(&window, "terminal_type", json!({ "id": shell, "text": format!("CLAUDE_CONFIG_DIR='{0}/config' '{0}/claude'\n", place.base.display()) })).unwrap();
    let stays = listed(shell);
    assert_eq!(close(&stays, false), Err(json!("stillRunning")));
    says(&stays, "busy");
    assert_eq!(close(&stays, true), changed, "it has got something to do in between");
    assert!(runs(&stays));
    says(&stays, "idle");
    assert_eq!(close(&listed(shell), true), Ok(Value::Null));
    assert!(!runs(&stays));
    assert_eq!(lock(&hub.terminals).open.len(), 2, "the shell stays, and the one that has begun to work");
    lock(&hub.terminals).open.values().for_each(|open| open.pty.close());
    until("all have ended", || lock(&hub.terminals).open.is_empty().then_some(()));
}

/// The page gives the app what was pasted as bytes, and gets a file in the app's own folder to attach. Of what is
/// attached it gets a picture to draw and the names in a folder, and nothing that is in any other file: the user can
/// attach a file with a key in it, also one with the name of a picture.
#[test]
fn what_is_attached_is_told_and_only_a_picture_of_it_is_read() {
    let place = place(COUNTING_STAND_IN);
    let png = b"\x89PNG\r\n\x1a\n and the rest".to_vec();
    // What was pasted more than a week ago is gone when the app starts, also when nothing is ever pasted again.
    let store = place.base.join("data/pasted");
    fs::create_dir_all(&store).unwrap();
    for name in ["1-old.png", "2-new.png"] {
        fs::write(store.join(name), &png).unwrap();
    }
    let long_ago = std::time::SystemTime::now() - Duration::from_secs(8 * 24 * 3600);
    fs::File::options().write(true).open(store.join("1-old.png")).unwrap().set_modified(long_ago).unwrap();
    let (_app, window) = started();
    assert_eq!(fs::read_dir(&store).unwrap().map(|entry| entry.unwrap().file_name()).collect::<Vec<_>>(), ["2-new.png"]);
    let work = place.base.join("work");
    fs::create_dir_all(work.join("src")).unwrap();
    fs::write(work.join("notes.txt"), "four").unwrap();
    fs::write(work.join("key.png"), "-----BEGIN PRIVATE KEY-----").unwrap();
    let pasted = |bytes: Vec<u8>, name: &'static str| {
        let headers = [(tauri::http::header::HeaderName::from_static("name"), tauri::http::HeaderValue::from_static(name))].into_iter().collect();
        ask(&window, "keep_pasted", tauri::ipc::InvokeBody::Raw(bytes), headers).map(|kept| kept.deserialize::<Value>().unwrap())
    };

    // Dropped on the window: what is there, in the order in which it came.
    let dropped = call(&window, "attached", json!({ "paths": [work.join("src"), work.join("gone"), work.join("notes.txt")] })).unwrap();
    let told = json!([{ "path": work.join("src"), "name": "src", "kind": "folder", "size": null }, { "path": work.join("notes.txt"), "name": "notes.txt", "kind": "file", "size": 4 }]);
    assert_eq!(dropped, told);
    let names = json!([{ "name": "src", "folder": true }, { "name": "key.png", "folder": false }, { "name": "notes.txt", "folder": false }]);
    assert_eq!(call(&window, "inside", json!({ "path": work })), Ok(json!({ "names": names, "more": 0 })));
    assert_eq!(call(&window, "inside", json!({ "path": work.join("notes.txt") })), Ok(Value::Null), "a file has no names in it");

    // Pasted: a new file in the app's own folder, with a name that can be typed.
    let kept = pasted(png.clone(), "Screen Shot.png").unwrap();
    let path = PathBuf::from(kept["path"].as_str().unwrap());
    assert_eq!(path.parent(), Some(store.as_path()));
    assert!(kept["name"].as_str().unwrap().ends_with("-Screen-Shot.png"), "{kept}");
    assert_eq!((&kept["kind"], &kept["size"]), (&json!("picture"), &json!(png.len())));
    assert_eq!(fs::read(&path).unwrap(), png);
    assert_eq!(pasted(Vec::new(), "nothing.png"), Err(json!("unkept")));
    assert_eq!(call(&window, "keep_pasted", json!({})), Err(json!("unkept")), "words are no bytes");
    assert_eq!(fs::read_dir(&store).unwrap().count(), 2, "nothing of what was refused is left");

    // A picture comes back as it is, for the page to draw. What is no picture does not come at all.
    match ask(&window, "picture", json!({ "path": path }).into(), Default::default()) {
        Ok(InvokeResponseBody::Raw(bytes)) => assert_eq!(bytes, png),
        other => panic!("no picture came: {other:?}"),
    }
    for (name, why) in [("key.png", "noPicture"), ("notes.txt", "noPicture"), ("src", "noPicture"), ("gone.png", "noPicture")] {
        assert_eq!(call(&window, "picture", json!({ "path": work.join(name) })), Err(json!(why)), "{name}");
    }
}
