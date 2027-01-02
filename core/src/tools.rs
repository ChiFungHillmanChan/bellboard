//! The coding agents this app knows. Every one is the maker's own command-line program:
//! this app finds, watches and opens them, and never talks to a model itself.

use crate::accounts::{can_have_several, folder_of};
use crate::setup::can_share;
use crate::types::ToolInfo;
use std::path::{Path, PathBuf};
use std::sync::{PoisonError, RwLock};

#[derive(Debug, PartialEq, Eq)]
pub struct Tool {
    pub id: &'static str,
    pub name: &'static str,
    /// The command people type.
    pub program: &'static str,
    /// Only of one that the user has added (see `own`): what they type after the command to sign in.
    pub own: Option<&'static [&'static str]>,
}

const fn tool(id: &'static str, name: &'static str, program: &'static str) -> Tool {
    Tool { id, name, program, own: None }
}

pub const CLAUDE: &str = "claude";
pub const CODEX: &str = "codex";
pub const ANTIGRAVITY: &str = "antigravity";
pub const OPENCLAW: &str = "openclaw";
/// A plain terminal of this app: the user's own shell in a folder, and no agent. It is not one of `TOOLS`,
/// so nobody looks for shells on this computer.
pub const SHELL: &str = "shell";

/// Those that this app knows by itself. `all` has those of the user too.
pub const TOOLS: &[Tool] = &[
    tool(CLAUDE, "Claude Code", "claude"),
    tool(CODEX, "Codex", "codex"),
    tool(ANTIGRAVITY, "Antigravity", "agy"),
    tool("grok", "Grok Build", "grok"),
    tool("gemini", "Gemini CLI", "gemini"),
    tool("copilot", "GitHub Copilot", "copilot"),
    tool("cursor", "Cursor", "cursor-agent"),
    tool("muse", "Muse Code", "muse"),
    tool("opencode", "OpenCode", "opencode"),
    tool("qwen", "Qwen Code", "qwen"),
    tool("kimi", "Kimi Code", "kimi"),
    tool(OPENCLAW, "OpenClaw", "openclaw"),
    tool("amp", "Amp", "amp"),
    tool("droid", "Droid", "droid"),
    tool("kiro", "Kiro", "kiro-cli"),
    tool("crush", "Crush", "crush"),
    tool("goose", "Goose", "goose"),
    tool("aider", "Aider", "aider"),
];

/// Tools whose state, questions, conversation and use this app reads. Of the others it knows that they are open.
pub const IS_READ: &[&str] = &[CLAUDE, CODEX, ANTIGRAVITY];
/// Tools that can be started with a way for their makers' own phone app. This app opens no way in itself.
pub const HAS_PHONE: &[&str] = &[CLAUDE, ANTIGRAVITY];
/// What the user types in a session that is open to have it on their phone, as the tool's maker says.
const REMOTE: &[(&str, &str)] = &[(CLAUDE, "/remote-control"), (ANTIGRAVITY, "/remote-control"), ("copilot", "/remote on")];

/// See `REMOTE`.
pub fn remote(id: &str) -> Option<&'static str> {
    REMOTE.iter().find(|(tool, _)| *tool == id).map(|(_, command)| *command)
}

/// What follows the command to sign in to it, as its maker says or as the program itself says in its help. Nothing: the
/// program asks when it is opened. A tool for which nobody has seen that said is not here, and gets no button.
const LOGIN: &[(&str, &[&str])] = &[
    (CLAUDE, &["auth", "login"]),
    (CODEX, &["login"]),
    (ANTIGRAVITY, &["login"]),
    ("grok", &["login"]),
    ("gemini", &[]),
    ("copilot", &["login"]),
    ("cursor", &["login"]),
    ("muse", &[]),
    ("opencode", &["auth", "login"]),
    ("amp", &["login"]),
    ("qwen", &[]),
    ("kimi", &[]),
    (OPENCLAW, &["onboard"]),
    ("droid", &[]),
    ("crush", &["login"]),
    ("goose", &["configure"]),
];

/// What the user types in the program itself to sign in, as its maker says, where that is not asked for by itself.
const LOGIN_INSIDE: &[(&str, &str)] = &[("kimi", "/login"), ("qwen", "/auth")];
/// Tools that keep several sign-ins by themselves, all in one place, and what the user types to change to another one. This
/// app only says so: which one they work with is between the user and them.
const CHANGES: &[(&str, &str)] =
    &[("opencode", "opencode auth switch <provider> <name>"), ("copilot", "/user switch"), ("amp", "amp account switch <email>")];
/// Programs that are an agent only with one of these words, as they do much else. The first is for the usual account: it
/// goes to the program of that tool that runs all the time. The second needs none. With the first another account would be
/// led to the one that runs, which is the usual one's.
const TALKS: &[(&str, &[&str])] = &[(OPENCLAW, &["tui", "chat", "terminal"])];

impl Tool {
    /// What follows the command to open it. `usual`: with the usual account.
    pub fn opens(&self, usual: bool) -> &'static [&'static str] {
        let words = TALKS.iter().find(|(id, _)| *id == self.id).map_or(&[][..], |(_, words)| words);
        words.get(if usual { 0..1 } else { 1..2 }).unwrap_or(&[])
    }

    /// What follows the command to sign in, if that is known.
    pub fn login(&self) -> Option<&'static [&'static str]> {
        self.own.or_else(|| LOGIN.iter().find(|(id, _)| *id == self.id).map(|(_, words)| *words))
    }

    /// For the window. `path`: where its program was found.
    pub fn info(&self, path: Option<PathBuf>) -> ToolInfo {
        let has = |list: &[&str]| list.contains(&self.id);
        let of = |list: &[(&str, &'static str)]| list.iter().find(|(id, _)| *id == self.id).map(|(_, words)| *words);
        ToolInfo {
            id: self.id,
            name: self.name,
            installed: path.is_some(),
            path: path.map(|path| path.to_string_lossy().into_owned()),
            full: has(IS_READ),
            phone: has(HAS_PHONE),
            remote: remote(self.id),
            accounts: can_have_several(self.id),
            home: folder_of(self.id),
            login: self.login().map(|words| [&[self.program], words].concat().join(" ")),
            login_inside: of(LOGIN_INSIDE),
            changes: of(CHANGES),
            shares: can_share(self.id),
            own: self.own.is_some(),
        }
    }
}

/// The agents that the user has added. The whole app asks here what a tool is, and a tool is named by a word that lasts as
/// long as the app, so an added one is never given back: there are a few of them, and each is some bytes.
static OWN: RwLock<Vec<&'static Tool>> = RwLock::new(vec![]);

/// From now on these are the agents that the user has added.
pub(crate) fn set_own(own: Vec<&'static Tool>) {
    *OWN.write().unwrap_or_else(PoisonError::into_inner) = own;
}

/// Every agent that can be found and opened: those that this app knows, and then those that the user has added.
pub fn all() -> Vec<&'static Tool> {
    TOOLS.iter().chain(OWN.read().unwrap_or_else(PoisonError::into_inner).iter().copied()).collect()
}

fn find(is: impl Fn(&Tool) -> bool) -> Option<&'static Tool> {
    TOOLS.iter().find(|t| is(t)).or_else(|| OWN.read().unwrap_or_else(PoisonError::into_inner).iter().copied().find(|t| is(t)))
}

pub fn by_id(id: &str) -> Option<&'static Tool> {
    find(|t| t.id == id)
}

/// Programs that run other programs: the agent's name is then in the arguments.
const RUNTIMES: &[&str] = &["node", "bun", "deno", "python", "python3", "Python", "uv", "bash", "sh", "zsh"];

/// npm on Windows starts these through a file whose name says nothing, such as `index.js`.
const PACKAGES: &[(&str, &str)] =
    &[("@google/gemini-cli/", "gemini"), ("@github/copilot/", "copilot"), ("@qwen-code/qwen-code/", "qwen"), ("@sourcegraph/amp/", "amp")];

fn by_package(script: &str) -> Option<&'static Tool> {
    let script = script.replace('\\', "/");
    let (_, inside) = script.rsplit_once("/node_modules/")?;
    by_id(PACKAGES.iter().find(|(package, _)| inside.starts_with(package))?.1)
}

/// First arguments that mean "a command that ends by itself", not an agent at work.
const ERRANDS: &[&str] = &[
    "account", "agents", "auth", "login", "logout", "update", "upgrade", "install", "config", "configure", "doctor", "completion", "--version", "-v", "-V", "--help", "-h",
];
/// Words that turn the program into a helper of some other program, also after other options.
const HELPERS: &[&str] =
    &["app-server", "mcp-server", "mcp", "exec-server", "daemon", "server", "serve", "lsp", "acp", "web", "--acp", "--experimental-acp"];

/// "/usr/bin/codex.js" and "C:\x\codex.exe" are both "codex".
pub(crate) fn stem(path: &str) -> &str {
    let file = path.rsplit(['/', '\\']).next().unwrap_or(path);
    [".exe", ".cmd", ".js", ".mjs", ".cjs", ".py"].iter().find_map(|end| file.strip_suffix(end)).unwrap_or(file)
}

pub(crate) fn is_runtime(name: &str) -> bool {
    RUNTIMES.contains(&stem(name)) || stem(name).starts_with("python3.")
}

pub(crate) fn by_program(name: &str) -> Option<&'static Tool> {
    // Exact case on purpose: "Codex" is the desktop app, "codex" is the agent.
    let program = stem(name);
    find(|t| t.program == program)
}

/// The agent that node, python or a shell was started for.
fn by_script(runtime: &str, args: &[String]) -> Option<(&'static Tool, usize)> {
    let shell = ["bash", "sh", "zsh"].contains(&stem(runtime));
    if shell && args.iter().skip(1).any(|a| a.starts_with('-') && !a.starts_with("--") && a.contains('c')) {
        return None; // `sh -c "tail /var/log/goose"` is a line of text, not a program's path
    }
    let at = args.iter().skip(1).position(|a| !a.starts_with('-'))? + 1;
    let script = args[at].replace('\\', "/");
    let file = script.rsplit('/').next()?;
    // An installed command has no ending. A file such as `gemini.py` is someone's own script,
    // unless it is inside an installed package.
    let installed = script.contains('/') && (!file.contains('.') || script.contains("/node_modules/"));
    let tool = by_program(&script).filter(|_| installed).or_else(|| by_package(&script))?;
    Some((tool, at))
}

/// Which agent a process is, from its name and its full command line.
pub fn which_tool(name: &str, args: &[String]) -> Option<&'static Tool> {
    let command = args.first().map(String::as_str).unwrap_or("");
    let cursor = || by_id("cursor").filter(|_| stem(command) == "agent" && args.iter().any(|a| a.contains("cursor-agent")));
    let (tool, at) = match by_program(name).or(by_program(command)).or_else(cursor) {
        Some(tool) => (tool, 0),
        None if is_runtime(name) => by_script(name, args)?,
        None if is_runtime(command) => by_script(command, args)?,
        None => return None,
    };
    let rest = args.get(at + 1..).unwrap_or(&[]);
    let is = |list: &[&str], a: &String| list.contains(&a.as_str());
    let signs_in = |a: &String| tool.login().and_then(<[_]>::first).is_some_and(|word| a == word);
    let other = rest.first().is_some_and(|a| is(ERRANDS, a) || signs_in(a)) || rest.iter().take(8).any(|a| is(HELPERS, a));
    // Before that word there can be an option with its value.
    let talks = TALKS.iter().find(|(id, _)| *id == tool.id).is_none_or(|(_, words)| rest.is_empty() && args.is_empty() || rest.iter().take(3).any(|a| is(words, a)));
    (!other && talks).then_some(tool)
}

/// Whether this is the helper of Codex that works for an app with windows of its own. The conversations of that app run in
/// it, many in one program, so it is no agent on the board itself.
pub fn serves_codex_app(name: &str, args: &[String]) -> bool {
    by_program(name).is_some_and(|t| t.id == CODEX) && args.iter().skip(1).any(|a| a == "app-server")
}

/// What starts this shell as a login shell that somebody types in, so that it reads all of the user's settings.
/// `tcsh` and `csh` know `-l` only when it stands alone. They ask for a line by themselves in a terminal.
fn as_login(shell: &Path) -> &'static str {
    if ["tcsh", "csh"].iter().any(|name| shell.file_name().is_some_and(|own| own == *name)) { "-l" } else { "-il" }
}

/// Where programs are looked for. An app opened from the Dock does not get the PATH that a
/// terminal has, so the login shell is asked for it, and the usual places are added.
#[derive(Clone, Debug, Default)]
pub struct Programs {
    dirs: Vec<PathBuf>,
}

impl Programs {
    pub fn new(home: &Path, shell_path: Option<String>) -> Self {
        let own = std::env::var_os("PATH").unwrap_or_default();
        let mut dirs: Vec<PathBuf> = shell_path.iter().flat_map(std::env::split_paths).collect();
        dirs.extend(std::env::split_paths(&own));
        dirs.extend([".local/bin", ".claude/local", ".grok/bin", ".bun/bin", ".volta/bin", ".npm-global/bin", ".cargo/bin"].map(|d| home.join(d)));
        if cfg!(windows) {
            dirs.push(home.join("AppData").join("Roaming").join("npm"));
        } else {
            dirs.extend(["/opt/homebrew/bin", "/usr/local/bin"].map(PathBuf::from));
        }
        Self::from_dirs(dirs)
    }

    pub fn from_dirs(dirs: Vec<PathBuf>) -> Self {
        let mut unique: Vec<PathBuf> = vec![];
        // A relative entry would depend on where the app was started from.
        for dir in dirs.into_iter().filter(|d| d.is_absolute()) {
            if !unique.contains(&dir) {
                unique.push(dir);
            }
        }
        Programs { dirs: unique }
    }

    pub fn find(&self, program: &str) -> Option<PathBuf> {
        let endings: &[&str] = if cfg!(windows) { &[".exe", ".cmd"] } else { &[""] };
        self.dirs.iter().flat_map(|dir| endings.iter().map(move |end| dir.join(format!("{program}{end}")))).find(|p| p.is_file())
    }

    /// The user's own shell, and the arguments with which it reads their settings as in any other terminal.
    /// This is all that differs between the systems.
    pub fn shell(&self) -> Option<(PathBuf, Vec<String>)> {
        if cfg!(windows) {
            return Some((self.find("pwsh").or_else(|| self.find("powershell"))?, vec![]));
        }
        let own = std::env::var_os("SHELL").map(PathBuf::from).filter(|shell| shell.is_absolute() && shell.is_file());
        let shell = own.unwrap_or_else(|| "/bin/zsh".into());
        let args = vec![as_login(&shell).into()];
        Some((shell, args))
    }

    /// The PATH for starting `program`: the user's own order, and the program's folder last,
    /// because an npm install is a script that needs the `node` beside it.
    pub fn path_for(&self, program: &Path) -> std::ffi::OsString {
        let own = program.parent().map(Path::to_path_buf).filter(|dir| !self.dirs.contains(dir));
        std::env::join_paths(self.dirs.iter().cloned().chain(own)).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn which(name: &str, line: &str) -> Option<&'static str> {
        let args: Vec<String> = line.split('|').filter(|a| !a.is_empty()).map(str::to_string).collect();
        which_tool(name, &args).map(|t| t.id)
    }

    #[test]
    fn recognises_agents_however_they_are_installed() {
        assert_eq!(which("codex", "codex"), Some("codex"));
        assert_eq!(which("codex", "/opt/homebrew/bin/codex|exec|fix the bug"), Some("codex"));
        assert_eq!(which("node", "node|/Users/me/.nvm/versions/node/v24/bin/codex|resume"), Some("codex"));
        assert_eq!(which("node", "/usr/bin/node|--no-warnings|/usr/local/bin/gemini"), Some("gemini"));
        assert_eq!(which("node", "/Users/me/.local/bin/cursor-agent|--use-system-ca|/x/index.js"), Some("cursor"));
        assert_eq!(which("python3.12", "/usr/bin/python3.12|/Users/me/.local/bin/aider"), Some("aider"));
        assert_eq!(which("agy", "agy|-p|hello"), Some("antigravity"));
        assert_eq!(which("node", "/Users/me/.local/bin/agent|--use-system-ca|/Users/me/.local/share/cursor-agent/versions/1/index.js"), Some("cursor"));
        assert_eq!(which("grok.exe", "C:\\Users\\me\\.grok\\bin\\grok.exe"), Some("grok"));
        assert_eq!(which("node.exe", "node|C:\\Users\\me\\AppData\\Roaming\\npm\\node_modules\\@openai\\codex\\bin\\codex.js"), Some("codex"));
        assert_eq!(which("node.exe", "node|C:\\Users\\me\\AppData\\Roaming\\npm\\node_modules\\@google\\gemini-cli\\dist\\index.js"), Some("gemini"));
        assert_eq!(which("codex", ""), Some("codex"), "a command line we may not read");
        assert_eq!(which("node", "node|/opt/homebrew/bin/openclaw|chat"), Some("openclaw"));
        assert_eq!(which("openclaw", "openclaw|--profile|work|tui"), Some("openclaw"));
    }

    /// It runs all the time and answers on the user's phone. Nobody has an agent open for that.
    #[test]
    fn openclaw_is_an_agent_only_where_somebody_talks_to_it() {
        for line in ["openclaw|gateway|--port|18789", "openclaw|node|install", "openclaw|onboard", "openclaw|status", "openclaw"] {
            assert_eq!(which("openclaw", line), None, "{line}");
        }
        let tool = by_id(OPENCLAW).unwrap();
        assert_eq!((tool.opens(true), tool.opens(false)), (&["tui"][..], &["chat"][..]), "another account does not go to the one that runs");
        assert!(TOOLS.iter().filter(|t| t.id != OPENCLAW).all(|t| t.opens(true).is_empty() && t.opens(false).is_empty()));
    }

    #[test]
    fn a_tool_that_keeps_several_sign_ins_itself_says_how_to_change() {
        let info = |id: &str| by_id(id).unwrap().info(None);
        assert_eq!(info("copilot").changes, Some("/user switch"));
        assert_eq!((info("kimi").login_inside, info("kimi").login), (Some("/login"), Some("kimi".into())));
        assert!(CHANGES.iter().all(|(id, _)| by_id(id).is_some_and(|t| t.login().is_some()) && !can_have_several(id)));
        assert!(LOGIN_INSIDE.iter().all(|(id, _)| by_id(id).is_some_and(|t| t.login().is_some_and(<[_]>::is_empty))));
    }

    #[test]
    fn ignores_helpers_desktop_apps_and_other_programs() {
        assert_eq!(which("codex", "codex|app-server"), None);
        let serves = |line: &str| serves_codex_app("codex", &line.split('|').map(String::from).collect::<Vec<_>>());
        assert!(serves("codex|-c|a=b|app-server|--analytics") && !serves("codex|app") && !serves("codex"));
        assert_eq!(which("node", "node|/x/bin/codex|mcp-server"), None);
        assert_eq!(which("codex", "codex|--version"), None);
        assert_eq!(which("Codex", "/Applications/Codex.app/Contents/MacOS/Codex"), None);
        assert_eq!(which("node", "node|/Users/me/goose/server.js"), None);
        assert_eq!(which("vim", "vim|codex"), None);
        assert_eq!(which("python3", "python3|gemini.py"), None, "somebody's own script");
        assert_eq!(which("python3", "python3|/Users/me/gemini.py"), None);
        assert_eq!(which("zsh", "zsh|-c|tail -f /var/log/goose"), None);
        assert_eq!(which("codex", "codex|-c|model=x|mcp-server"), None);
        assert_eq!(which("node", "node|/usr/local/bin/gemini|--experimental-acp"), None);
        assert_eq!(which("node", "/Users/me/.local/bin/cursor-agent|--use-system-ca|/x/index.js|mcp"), None);
        assert_eq!(which("agent", "/usr/bin/agent|start"), None, "many programs are called agent");
        assert_eq!(which("cmd.exe", "cmd.exe|/K|codex"), None, "this window stays open after the agent has ended");
        assert_eq!(which("node", "node|/x/node_modules/@google/other/index.js"), None);
        assert_eq!(which("node", "node"), None);
        assert_eq!(which("", ""), None);
    }

    #[test]
    fn who_signs_in_does_so_with_the_makers_own_command() {
        let login = |id: &str| by_id(id).unwrap().info(None).login;
        assert_eq!([login("claude"), login("codex"), login("muse")], [Some("claude auth login".into()), Some("codex login".into()), Some("muse".into())]);
        assert_eq!(login("aider"), None);
        for (id, words) in LOGIN {
            let tool = by_id(id).unwrap();
            let line: Vec<String> = [&[tool.program], *words].concat().iter().map(|word| word.to_string()).collect();
            // The one that asks by itself is an agent as soon as it is open.
            assert_eq!(which_tool(tool.program, &line).is_none(), !words.is_empty(), "{id}");
        }
    }

    #[test]
    fn the_shell_of_a_plain_terminal() {
        assert_eq!(by_id(SHELL), None, "nobody looks for shells");
        let dir = tempfile::tempdir().unwrap();
        let programs = Programs::from_dirs(vec![dir.path().into()]);
        if cfg!(windows) {
            assert_eq!(programs.shell(), None);
            for name in ["powershell.exe", "pwsh.exe"] {
                std::fs::write(dir.path().join(name), "").unwrap();
                assert_eq!(programs.shell(), Some((dir.path().join(name), vec![])), "the newer one when there are both");
            }
        } else {
            let (program, args) = programs.shell().unwrap();
            assert!(program.is_file(), "{}", program.display());
            assert_eq!(args, [as_login(&program)]);
        }
        let known = [("/bin/zsh", "-il"), ("/bin/bash", "-il"), ("/opt/homebrew/bin/fish", "-il"), ("/bin/tcsh", "-l"), ("/bin/csh", "-l")];
        assert_eq!(known.map(|(shell, _)| as_login(Path::new(shell))), known.map(|(_, args)| args));
    }

    /// In an empty home, so without the settings of whoever runs this test.
    #[cfg(target_os = "macos")]
    #[test]
    fn the_shells_of_the_system_take_these_arguments() {
        use std::fs::File;
        let home = tempfile::tempdir().unwrap();
        let (typed, errors) = (home.path().join("typed"), home.path().join("errors"));
        std::fs::write(&typed, "echo it-$0-runs\nexit\n").unwrap();
        for shell in ["/bin/zsh", "/bin/bash", "/bin/tcsh", "/bin/csh"] {
            let mut command = std::process::Command::new(shell);
            command.arg(as_login(Path::new(shell))).env_clear().env("HOME", home.path()).env("PATH", "/usr/bin:/bin");
            command.stdin(File::open(&typed).unwrap()).stdout(std::process::Stdio::piped()).stderr(File::create(&errors).unwrap());
            // Away from the terminal of whoever runs this test. zsh would wait there for them to type.
            crate::cli::behind(&mut command);
            let said = crate::cli::answer_within(command, std::time::Duration::from_secs(10));
            let runs = said.as_ref().is_ok_and(|(_, text)| text.contains(&format!("it-{shell}-runs")));
            assert!(runs, "{shell}: {said:?} {}", std::fs::read_to_string(&errors).unwrap_or_default());
        }
    }

    #[test]
    fn finds_the_first_real_file_and_ignores_relative_folders() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (dir.path().join("a"), dir.path().join("b"));
        let file = if cfg!(windows) { "codex.cmd" } else { "codex" };
        std::fs::create_dir_all(a.join(file)).unwrap(); // a folder with that name is not the program
        std::fs::create_dir_all(&b).unwrap();
        std::fs::write(b.join(file), "").unwrap();
        let programs = Programs::from_dirs(vec![PathBuf::from("."), a, b.clone(), b.clone()]);
        assert_eq!(programs.find("codex"), Some(b.join(file)));
        assert_eq!(programs.find("grok"), None);
        let elsewhere = dir.path().join("c").join(file);
        let path: Vec<PathBuf> = std::env::split_paths(&programs.path_for(&elsewhere)).collect();
        assert_eq!(path.last(), Some(&dir.path().join("c")), "the user's own folders keep their order");
        assert_eq!(std::env::split_paths(&programs.path_for(&b.join(file))).count(), 2);
    }
}
