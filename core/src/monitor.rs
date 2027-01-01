//! Puts every source together into one snapshot for the window.

use crate::accounts::{see_limits, Rule};
use crate::procs::{ancestors, Vitals};
use crate::project::{find_project_root, project_name};
use crate::signals::{Listener, Says};
use crate::status::State;
use crate::tools::{by_id, CLAUDE, SHELL};
use crate::attention::{Attention, Event, SETTLE_MS};
use crate::usage::Limit;
use crate::types::{AccountInfo, Beat, Counts, Lamp, ProjectGroup, Session, Settings, Snapshot, Source, Status, ToolInfo, DESKTOP};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// Nobody is looking at the window, but a question should still be heard soon.
pub const HIDDEN_REFRESH_MS: u64 = 3_000;
/// How long the project of a folder is remembered. Looking it up can be slow on a network drive.
const ROOT_MS: i64 = 60_000;

#[derive(Clone, Debug, PartialEq)]
pub struct Health {
    pub source: Source,
    pub last_error: Option<String>,
}

/// A way of finding sessions: one for Claude Code, one for all the other tools.
pub trait AgentAdapter: Send {
    /// The terminals of this app. What runs in them is certain, and need not be guessed.
    fn see_terminals(&mut self, _: &[Terminal]) {}
    fn list_sessions(&mut self, now: i64) -> Vec<Session>;
    fn health(&self) -> Health;
    /// Limits that a tool wrote down by itself: the id of the account, when, and what.
    fn limits(&self) -> Vec<(String, i64, Vec<Limit>)> {
        vec![]
    }
}

/// A terminal inside this app.
#[derive(Clone, Debug)]
pub struct Terminal {
    pub id: u32,
    pub pid: u32,
    /// The account that it was opened for.
    pub account: Option<String>,
    /// The session it was opened to go on with.
    pub key: Option<String>,
    /// Hears what its program says about itself.
    pub listening: Arc<Mutex<Listener>>,
    /// What it is for, when that is the user's own business and no agent.
    pub plain: Option<Plain>,
    /// The agent that the user has added and opened here, by its id, and its folder.
    pub own: Option<(String, PathBuf)>,
}

/// A plain terminal: the user's own shell, or a tool to which they sign in. This app types nothing there by itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plain {
    pub folder: PathBuf,
    /// The command that runs there in place of the shell.
    pub runs: Option<String>,
}

/// So long after its terminal was opened, an agent that the user has added is on the board also when no process has its
/// name. Until then the search for processes finds most of them, and one agent is not shown as two, one after the other.
const NAMELESS_MS: i64 = 7_000;

/// The row of a terminal as such. It says nothing about itself, so all that is known is that it is open.
fn open_row(tool: &'static str, terminal: &Terminal, folder: &Path, runs: Option<&str>, opened: i64) -> Session {
    let cwd = folder.to_string_lossy().into_owned();
    let place = || folder.file_name().map_or_else(|| cwd.clone(), |name| name.to_string_lossy().into_owned());
    Session {
        tool,
        account: String::new(),
        key: format!("{tool}:{}", terminal.id),
        pid: Some(terminal.pid),
        session_id: None,
        name: runs.map_or_else(place, String::from),
        cwd,
        kind: "interactive".into(),
        status: Status::Open,
        waiting_for: None,
        started_at: Some(opened),
        since: None,
        doing: None,
        subagents: vec![],
        subagent_total: 0,
        subagent_running: 0,
        source: Source::Files,
        job: None,
        ask: None,
        says: None,
        meter: None,
        terminal: Some(terminal.id),
        record: None,
    }
}

/// Claude Code writes down what it is doing, and asks. For the others, their own word counts
/// more than what their records let us guess.
fn believe(s: &mut Session, says: &Says) {
    if s.tool == CLAUDE {
        return;
    }
    s.status = match says.state {
        State::Blocked => Status::Waiting,
        State::Working => Status::Busy,
        State::Idle | State::Done | State::Error => Status::Idle,
    };
    s.says = Some(says.clone());
}

pub fn count_states(sessions: &[Session]) -> Counts {
    let mut counts = Counts::default();
    for s in sessions {
        match s.lamp() {
            Lamp::Working => counts.working += 1,
            Lamp::Waiting => counts.waiting += 1,
            Lamp::Stalled => counts.stalled += 1,
            Lamp::Idle => counts.idle += 1,
            Lamp::Open => counts.open += 1,
            Lamp::Unknown => {}
        }
    }
    counts
}

/// The order never depends on status, so rows do not jump around while you read. `opened`: when each plain
/// terminal was. It keeps that place whatever begins or ends in it.
pub fn group_by_project(mut sessions: Vec<Session>, opened: &HashMap<u32, i64>, home: &Path, mut root_of: impl FnMut(&str) -> String) -> Vec<ProjectGroup> {
    sessions.sort_by_cached_key(|s| match s.terminal.and_then(|id| Some((*opened.get(&id)?, id))) {
        Some((at, id)) => (at, id, String::new()),
        None => (s.started_at.unwrap_or(i64::MAX), 0, s.key.clone()),
    });
    let mut groups: Vec<ProjectGroup> = vec![];
    for session in sessions {
        let root = root_of(&session.cwd);
        match groups.iter_mut().find(|g| g.root == root) {
            Some(group) => group.sessions.push(session),
            None => groups.push(ProjectGroup { project: project_name(&root, home), root, sessions: vec![session] }),
        }
    }
    groups.sort_by_cached_key(|g| (g.project.to_lowercase(), g.root.clone()));
    groups
}

/// Two live processes can say they are the same session. The window needs one key per row.
fn make_keys_unique(sessions: &mut [Session]) {
    let mut seen = HashSet::new();
    for s in sessions {
        if !seen.insert(s.key.clone()) {
            s.key = format!("{}#{}", s.key, s.pid.unwrap_or(0));
        }
    }
}

pub struct Monitor {
    adapters: Vec<Box<dyn AgentAdapter>>,
    home: PathBuf,
    /// Where Claude Code of the usual account keeps its files, for a board without any agents.
    pub folder: String,
    /// Which account new agents use in which folder.
    pub rules: Vec<Rule>,
    /// Nobody could read them yet.
    pub accounts_unread: bool,
    roots: HashMap<String, (String, i64)>,
    /// The terminal that a process runs in, and how far below it. Looked up once.
    owners: HashMap<u32, Option<(u32, usize)>>,
    terminals: Vec<Terminal>,
    /// When each plain terminal was first seen.
    opened: HashMap<u32, i64>,
    vitals: Vitals,
    attention: Attention,
    /// What the last refresh found out, for notifications.
    pub news: Vec<Event>,
    snapshot: Option<Snapshot>,
}

impl Monitor {
    pub fn new(adapters: Vec<Box<dyn AgentAdapter>>, home: PathBuf, folder: &Path) -> Self {
        let folder = folder.to_string_lossy().into_owned();
        Monitor { adapters, home, folder, rules: vec![], accounts_unread: false, roots: HashMap::new(), owners: HashMap::new(), terminals: vec![], opened: HashMap::new(), vitals: Vitals::default(), attention: Attention::default(), news: vec![], snapshot: None }
    }

    fn find_terminals(&mut self, now: i64, sessions: &mut [Session], terminals: &[Terminal]) {
        self.opened.retain(|id, _| terminals.iter().any(|t| t.id == *id));
        for t in terminals.iter().filter(|t| t.plain.is_some() || t.own.is_some()) {
            self.opened.entry(t.id).or_insert(now);
        }
        let place = |t: &Terminal| (t.id, t.pid);
        if !self.terminals.iter().map(place).eq(terminals.iter().map(place)) {
            self.terminals = terminals.to_vec();
            self.owners.clear();
        }
        self.owners.retain(|pid, _| sessions.iter().any(|s| s.pid == Some(*pid)));
        // An agent can start another one. The terminal belongs to the first: stopping the second
        // must not close it.
        let mut nearest: HashMap<u32, (usize, usize)> = HashMap::new();
        for (i, s) in sessions.iter().enumerate().filter(|_| !terminals.is_empty()) {
            let Some(pid) = s.pid else { continue };
            // On Windows an npm install is a child of the cmd.exe that the terminal started.
            let owner = *self.owners.entry(pid).or_insert_with(|| {
                let above = ancestors(pid);
                terminals.iter().find_map(|t| Some((t.id, above.iter().position(|(p, _)| *p == t.pid)?)))
            });
            if let Some((id, depth)) = owner.filter(|(id, depth)| nearest.get(id).is_none_or(|(d, _)| depth < d)) {
                nearest.insert(id, (depth, i));
            }
        }
        for terminal in terminals {
            let agent = nearest.get(&terminal.id).map(|(_, i)| &mut sessions[*i]);
            let mut listening = terminal.listening.lock().unwrap_or_else(|e| e.into_inner());
            if terminal.plain.is_some() {
                // First this: what is left of the agent before must not be shown for one moment.
                listening.runs(now, agent.as_ref().and_then(|s| Some((s.pid?, s.started_at.unwrap_or(0)))));
            }
            let Some(agent) = agent else { continue };
            agent.terminal = Some(terminal.id);
            if let Some(account) = &terminal.account {
                agent.account.clone_from(account);
            }
            if let Some(says) = listening.says() {
                believe(agent, &says);
            }
        }
        // `claude attach` shows a background session, whose program runs somewhere else.
        for t in terminals.iter().filter(|t| !nearest.contains_key(&t.id)) {
            if let Some(s) = sessions.iter_mut().find(|s| s.job.is_some() && t.key.as_ref() == Some(&s.key)) {
                s.terminal = Some(t.id);
            }
        }
    }

    /// One terminal is one row: while an agent runs in a plain one, the row of the agent stands for it.
    fn add_plain(&self, now: i64, sessions: &mut Vec<Session>, terminals: &[Terminal]) {
        for t in terminals {
            let Some(plain) = &t.plain else { continue };
            if sessions.iter().all(|s| s.terminal != Some(t.id)) {
                sessions.push(open_row(SHELL, t, &plain.folder, plain.runs.as_deref(), self.opened.get(&t.id).copied().unwrap_or(now)));
            }
        }
    }

    /// Nobody knows how a tool that the user has added is made: its command can start a program with another name. In a
    /// terminal of this app it is on the board all the same, and its own word counts.
    fn add_own(&self, now: i64, sessions: &mut Vec<Session>, terminals: &[Terminal]) {
        for t in terminals {
            let Some((tool, folder)) = t.own.as_ref().and_then(|(id, folder)| Some((by_id(id)?.id, folder))) else { continue };
            let opened = self.opened.get(&t.id).copied().unwrap_or(now);
            if now - opened >= NAMELESS_MS && sessions.iter().all(|s| s.terminal != Some(t.id)) {
                let mut row = open_row(tool, t, folder, None, opened);
                if let Some(says) = t.listening.lock().unwrap_or_else(|e| e.into_inner()).says() {
                    believe(&mut row, &says);
                }
                sessions.push(row);
            }
        }
    }

    /// Returns the new snapshot only when something visible changed.
    pub fn refresh(&mut self, now: i64, settings: Settings, tools: &[ToolInfo], accounts: Vec<AccountInfo>, terminals: &[Terminal]) -> Option<Snapshot> {
        self.adapters.iter_mut().for_each(|a| a.see_terminals(terminals));
        let mut sessions: Vec<Session> = self.adapters.iter_mut().flat_map(|a| a.list_sessions(now)).collect();
        make_keys_unique(&mut sessions);
        self.find_terminals(now, &mut sessions, terminals);
        self.add_own(now, &mut sessions, terminals);
        self.news = self.attention.observe(now, &mut sessions);
        // Only now: nobody waits in a plain terminal, and that one was closed is no news either.
        self.add_plain(now, &mut sessions, terminals);
        let (home, roots) = (&self.home, &mut self.roots);
        roots.retain(|cwd, (_, at)| (now - *at).abs() < ROOT_MS && sessions.iter().any(|s| s.cwd == *cwd));
        let mut root_of = |cwd: &str| match roots.get(cwd) {
            Some((root, _)) => root.clone(),
            None => {
                let root = find_project_root(cwd, home);
                roots.insert(cwd.to_string(), (root.clone(), now));
                root
            }
        };
        let worst = self.adapters.iter().map(|a| a.health()).max_by_key(|h| h.source);
        let next = Snapshot {
            home: self.home.to_string_lossy().into_owned(),
            folder: self.folder.clone(),
            counts: count_states(&sessions),
            groups: group_by_project(sessions, &self.opened, &self.home, &mut root_of),
            settings,
            tools: tools.to_vec(),
            accounts: self.newest_limits(accounts, now),
            rules: self.rules.clone(),
            accounts_unread: self.accounts_unread,
            events: self.attention.events().cloned().collect(),
            source: worst.as_ref().map_or(Source::None, |h| h.source),
            last_error: worst.and_then(|h| h.last_error),
        };
        if self.snapshot.as_ref() == Some(&next) {
            return None;
        }
        self.snapshot = Some(next.clone());
        Some(next)
    }

    /// The tool may have written down more than it said when it was last asked.
    fn newest_limits(&self, mut accounts: Vec<AccountInfo>, now: i64) -> Vec<AccountInfo> {
        for (id, at, limits) in self.adapters.iter().flat_map(|a| a.limits()) {
            if let Some(account) = accounts.iter_mut().find(|a| a.id == id && a.usage.at.is_none_or(|before| before < at)) {
                (account.usage.at, account.usage.limits) = (Some(at), limits);
            }
        }
        see_limits(&mut accounts, now);
        for account in &mut accounts {
            account.usage = std::mem::take(&mut account.usage).at_this_moment(now);
        }
        accounts
    }

    pub fn beat(&mut self, now: i64, started: Instant, visible: bool, front: bool, settings: Settings) -> Beat {
        let (rss_mb, cpu_pct) = self.vitals.read();
        let every_ms = match visible {
            _ if self.attention.unsettled() => SETTLE_MS as u64,
            true => settings.refresh_ms,
            false => HIDDEN_REFRESH_MS,
        };
        Beat { at: now, ms: started.elapsed().as_secs_f64() * 1000.0, every_ms, rss_mb, cpu_pct, visible, front }
    }
}

/// Whether the board says that programs may have come or gone, so that the next look at all of them should not wait. The
/// conversations of a desktop app say nothing of that: all of them run in the one program that is open all day.
pub fn stirs(before: Option<&Snapshot>, next: &Snapshot) -> bool {
    fn rows(board: &Snapshot) -> HashMap<&str, &Session> {
        board.groups.iter().flat_map(|g| &g.sessions).filter(|s| s.kind != DESKTOP).map(|s| (s.key.as_str(), s)).collect()
    }
    before.is_none_or(|before| rows(before) != rows(next))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sessions::session_from;
    use crate::usage::Usage;
    use serde_json::json;

    fn s(id: &str, cwd: &str, status: &str, pid: Option<u32>, started: Option<i64>) -> Session {
        session_from(&json!({ "sessionId": id, "cwd": cwd, "pid": pid, "startedAt": started }), status, Source::Files)
    }

    /// Else a conversation that works there for hours has every process on the computer looked at three times as often.
    #[test]
    fn what_goes_on_in_a_desktop_app_is_no_sign_of_a_new_program() {
        let in_app = |name: &str| Session { key: "codex:desktop-1".into(), kind: DESKTOP.into(), name: name.into(), ..s("app", "/w/shop", "busy", None, Some(1)) };
        let agent = |status: &str| s("own", "/w/blog", status, Some(7), Some(2));
        let list = Arc::new(Mutex::new(vec![in_app("one"), agent("busy")]));
        let mut m = Monitor::new(vec![Box::new(Fake(list.clone(), Health { source: Source::Files, last_error: None }))], "/h".into(), Path::new("/h/.claude"));
        let mut before: Option<Snapshot> = None;
        let mut see = |rows: Vec<Session>, now: i64| {
            *list.lock().unwrap() = rows;
            let next = m.refresh(now, Settings::default(), &[], vec![], &[]).expect("the board is another one");
            let says = stirs(before.as_ref(), &next);
            before = Some(next);
            says
        };
        assert!(see(vec![in_app("one"), agent("busy")], 1_000), "the first look");
        assert!(!see(vec![in_app("two"), agent("busy")], 2_000));
        assert!(!see(vec![agent("busy")], 3_000), "the conversation has ended, and its program has not");
        assert!(see(vec![agent("idle")], 4_000));
        assert!(see(vec![], 5_000));
    }

    struct Fake(Arc<Mutex<Vec<Session>>>, Health);
    impl AgentAdapter for Fake {
        fn list_sessions(&mut self, _now: i64) -> Vec<Session> {
            self.0.lock().unwrap().clone()
        }
        fn health(&self) -> Health {
            self.1.clone()
        }
    }

    #[test]
    fn counts() {
        let list = [("busy", Some(1)), ("shell", Some(1)), ("waiting", Some(1)), ("blocked", Some(1)), ("blocked", None), ("idle", Some(1)), ("dreaming", Some(1))]
            .map(|(status, pid)| s("x", "/a", status, pid, None));
        assert_eq!(count_states(&list), Counts { working: 2, waiting: 2, stalled: 1, idle: 1, open: 0 });
    }

    #[test]
    fn one_repository_is_one_group_in_a_stable_order() {
        let tmp = tempfile::tempdir().unwrap();
        for dir in ["Alpha/.git", "Alpha/src", "zeta"] {
            std::fs::create_dir_all(tmp.path().join(dir)).unwrap();
        }
        let at = |dir: &str| tmp.path().join(dir).to_str().unwrap().to_string();
        let list = vec![
            s("2", &at("zeta"), "busy", Some(1), Some(5)),
            s("3", &at("Alpha"), "idle", Some(1), None),
            s("1", &at("Alpha/src"), "idle", Some(1), Some(9)),
            s("0", &at("Alpha"), "busy", Some(1), Some(3)),
        ];
        let groups = group_by_project(list, &HashMap::new(), tmp.path(), |cwd| find_project_root(cwd, tmp.path()));
        let seen: Vec<(&str, Vec<&str>)> = groups
            .iter()
            .map(|g| (g.project.as_str(), g.sessions.iter().map(|s| s.session_id.as_deref().unwrap()).collect()))
            .collect();
        assert_eq!(seen, [("Alpha", vec!["0", "1", "3"]), ("zeta", vec!["2"])]);
    }

    #[test]
    fn refresh_reports_only_visible_changes_and_the_worst_source() {
        let list = Arc::new(Mutex::new(vec![s("1", "/a", "idle", Some(1), None)]));
        let good = Fake(list.clone(), Health { source: Source::Files, last_error: None });
        let bad = Fake(Arc::default(), Health { source: Source::None, last_error: Some("not found".into()) });
        let mut m = Monitor::new(vec![Box::new(good), Box::new(bad)], "/h".into(), Path::new("/h/.claude"));
        let settings = Settings::default();
        let first = m.refresh(1, settings, &[], vec![], &[]).unwrap();
        assert_eq!((first.source, first.last_error.as_deref(), first.groups.len()), (Source::None, Some("not found"), 1));
        assert!(m.refresh(2, settings, &[], vec![], &[]).is_none());
        list.lock().unwrap()[0].status = Status::Busy;
        assert_eq!(m.refresh(3, settings, &[], vec![], &[]).unwrap().counts.working, 1);
        assert!(m.refresh(4, Settings { refresh_ms: 5000, ..settings }, &[], vec![], &[]).is_some(), "a settings change is visible");
    }

    /// What an adapter has read later than the tool was asked decides too, and the time does.
    #[test]
    fn an_account_is_full_by_the_newest_that_is_known() {
        struct Notes;
        impl AgentAdapter for Notes {
            fn list_sessions(&mut self, _now: i64) -> Vec<Session> {
                vec![]
            }
            fn health(&self) -> Health {
                Health { source: Source::Files, last_error: None }
            }
            fn limits(&self) -> Vec<(String, i64, Vec<Limit>)> {
                vec![("codex".into(), 20_000, vec![Limit { models: String::new(), minutes: 300, percent: 99.0, resets_at: Some(60) }])]
            }
        }
        let infos = || ["", "work"].map(|name| AccountInfo { id: crate::accounts::id("codex", name), tool: "codex", name: name.into(), ..AccountInfo::default() }).to_vec();
        let mut m = Monitor::new(vec![Box::new(Notes)], "/h".into(), Path::new("/h/.claude"));
        m.rules = vec![Rule { tool: "codex".into(), folder: "/w".into(), name: "work".into() }];
        let mut look = |now| m.refresh(now, Settings::default(), &[], infos(), &[]);
        let board = look(30_000).unwrap();
        let seen = |board: &Snapshot| board.accounts.iter().map(|a| (a.full, a.until, a.next.clone())).collect::<Vec<_>>();
        assert_eq!(seen(&board), [(true, Some(60), Some("work".into())), (false, None, None)]);
        assert_eq!(board.rules.len(), 1, "the page has the rules with it");
        assert_eq!(look(31_000), None);
        assert_eq!(seen(&look(60_000).unwrap()), [(false, None, Some("work".into())), (false, None, Some("".into()))], "it is free again");
    }

    /// The board shows no limit that has started again. That its kind of model has room is known all the same.
    #[test]
    fn a_kind_of_model_whose_limits_are_over_has_room() {
        let limit = |models: &str, resets_at| Limit { models: models.into(), minutes: 300, percent: 99.0, resets_at: Some(resets_at) };
        let usage = Usage { at: Some(10_000), limits: vec![limit("Claude and GPT", 90), limit("Gemini", 40)], ..Usage::default() };
        let info = AccountInfo { id: "antigravity".into(), tool: "antigravity", usage, ..AccountInfo::default() };
        let mut m = Monitor::new(vec![], "/h".into(), Path::new("/h/.claude"));
        let mut look = |now| m.refresh(now, Settings::default(), &[], vec![info.clone()], &[]).unwrap().accounts[0].clone();
        let full = look(30_000);
        assert_eq!((full.full, full.until, full.usage.limits.len()), (true, Some(40), 2));
        let free = look(40_000);
        assert_eq!((free.full, free.until, free.usage.limits.len()), (false, None, 1));
    }

    #[cfg(unix)]
    #[test]
    fn a_terminal_belongs_to_one_session() {
        use std::io::{BufRead, BufReader};
        let mut outer = std::process::Command::new("/bin/sh").args(["-c", "sleep 30 & echo $!; wait"]).stdout(std::process::Stdio::piped()).spawn().unwrap();
        let mut line = String::new();
        BufReader::new(outer.stdout.take().unwrap()).read_line(&mut line).unwrap();
        let inner: u32 = line.trim().parse().unwrap();
        let mut job = s("job", "/a", "busy", None, None);
        job.job = Some("ab12".into());
        let list = vec![s("inner", "/a", "busy", Some(inner), Some(1)), s("outer", "/a", "busy", Some(outer.id()), Some(2)), s("moved", "/a", "idle", Some(1), Some(3)), job];
        let terminals = [(1, outer.id(), "claude:x"), (2, 99_999_998, "claude:moved"), (3, 99_999_999, "claude:job")];
        let terminals = terminals.map(|(id, pid, key)| Terminal { id, pid, account: None, key: Some(key.into()), listening: Arc::default(), plain: None, own: None });
        let mut m = Monitor::new(vec![Box::new(Fake(Arc::new(Mutex::new(list)), Health { source: Source::Files, last_error: None }))], "/h".into(), Path::new("/h/.claude"));
        let seen = m.refresh(1, Settings::default(), &[], vec![], &terminals).unwrap();
        crate::control::end(inner, None, true);
        let _ = (outer.kill(), outer.wait());
        let seen: Vec<_> = seen.groups[0].sessions.iter().map(|s| (s.session_id.as_deref().unwrap(), s.terminal)).collect();
        assert_eq!(seen, [("inner", None), ("outer", Some(1)), ("moved", None), ("job", Some(3))]);
    }

    /// The number, the pid and the folder of a plain terminal, or one that was opened for an agent.
    fn terminal(id: u32, pid: u32, plain: Option<&str>) -> Terminal {
        Terminal { id, pid, account: None, key: None, listening: Arc::default(), plain: plain.map(|folder| Plain { folder: folder.into(), runs: None }), own: None }
    }

    #[test]
    fn a_terminal_in_which_somebody_signs_in_is_named_after_its_command() {
        let mut m = Monitor::new(vec![], "/h".into(), Path::new("/h/.claude"));
        let signs_in = Terminal { plain: Some(Plain { folder: "/h".into(), runs: Some("codex login".into()) }), ..terminal(4, 99_999_998, None) };
        let seen = m.refresh(1_000, Settings::default(), &[], vec![], &[signs_in]).unwrap();
        let row = &seen.groups[0].sessions[0];
        assert_eq!((row.tool, row.name.as_str(), row.cwd.as_str(), row.status), (SHELL, "codex login", "/h", Status::Open));
    }

    /// Its process has another name than its command. The id is one that this app knows, as the list of the tools is one for
    /// the whole program and other tests look at it.
    #[test]
    fn an_added_agent_that_no_process_shows_is_on_the_board_and_believed() {
        let mut m = Monitor::new(vec![], "/h".into(), Path::new("/h/.claude"));
        let mine = Terminal { own: Some(("goose".into(), "/w/shop".into())), ..terminal(4, 99_999_998, None) };
        let mut look = |now, terminals: &[Terminal]| {
            m.refresh(now, Settings::default(), &[], vec![], terminals);
            let rows: Vec<_> = m.snapshot.iter().flat_map(|s| &s.groups).flat_map(|g| &g.sessions).map(|s| (s.tool, s.key.clone(), s.status, s.terminal)).collect();
            (rows, m.news.iter().map(|event| event.kind).collect::<Vec<_>>())
        };
        let mine = [mine];
        assert_eq!(look(1_000, &mine), (vec![], vec![]), "the search for processes comes first");
        assert_eq!(look(14_000, &mine), (vec![("goose", "goose:4".to_string(), Status::Open, Some(4))], vec![]));
        mine[0].listening.lock().unwrap().hear(b"\x07", 15_000);
        assert_eq!(look(16_000, &mine).0[0].2, Status::Waiting);
        assert!(look(30_000, &mine).0.len() == 1 && look(60_000, &[]).0.is_empty());
    }

    #[test]
    fn a_plain_terminal_is_open_and_never_news() {
        let mut m = Monitor::new(vec![], "/h".into(), Path::new("/h/.claude"));
        let terminals = vec![terminal(4, 99_999_998, Some("/w/shop")), terminal(5, 99_999_999, None)];
        let mut refresh = |now, terminals: &[Terminal]| {
            let seen = m.refresh(now, Settings::default(), &[], vec![], terminals);
            assert_eq!(m.news, [], "nobody waits in one");
            seen
        };
        let seen = refresh(1_000, &terminals).unwrap();
        assert_eq!(seen.counts, Counts { open: 1, ..Counts::default() }, "one that was opened for an agent gets no row");
        assert_eq!(seen.groups.iter().map(|g| (g.project.as_str(), g.sessions.len())).collect::<Vec<_>>(), [("shop", 1)]);
        let row = &seen.groups[0].sessions[0];
        assert_eq!((row.tool, row.key.as_str(), row.name.as_str(), row.cwd.as_str()), (SHELL, "shell:4", "shop", "/w/shop"));
        assert_eq!((row.status, row.terminal, row.pid, row.started_at), (Status::Open, Some(4), Some(99_999_998), Some(1_000)));
        terminals[0].listening.lock().unwrap().hear(b"\x07", 59_000);
        assert!(refresh(60_000, &terminals).is_none(), "a bell in it changes nothing, and neither does the time");
        let gone = refresh(61_000, &[]).unwrap();
        assert!(gone.groups.is_empty() && gone.events.is_empty());
    }

    /// The user types `claude` in it.
    #[test]
    fn an_agent_in_a_plain_terminal_stands_for_it() {
        let me = std::process::id();
        let list = Arc::new(Mutex::new(vec![]));
        let mut m = Monitor::new(vec![Box::new(Fake(list.clone(), Health { source: Source::Files, last_error: None }))], "/h".into(), Path::new("/h/.claude"));
        let terminals = [terminal(4, me, Some("/w/shop"))];
        let mut refresh = |now| {
            let seen = m.refresh(now, Settings::default(), &[], vec![], &terminals).unwrap();
            seen.groups.into_iter().flat_map(|g| g.sessions).map(|s| (s.key, s.terminal, s.started_at)).collect::<Vec<_>>()
        };
        assert_eq!(refresh(1), [("shell:4".to_string(), Some(4), Some(1))]);
        list.lock().unwrap().push(s("1", "/w/shop", "busy", Some(me), Some(2)));
        assert_eq!(refresh(3), [("claude:1".to_string(), Some(4), Some(2))], "one terminal is one row");
        list.lock().unwrap().clear();
        assert_eq!(refresh(5), [("shell:4".to_string(), Some(4), Some(1))], "and it is there again, in its old place");
    }

    /// The strip follows this order, and the shortcuts count along it.
    #[test]
    fn a_plain_terminal_keeps_its_place_whatever_runs_in_it() {
        let me = std::process::id();
        let list = Arc::new(Mutex::new(vec![]));
        let mut m = Monitor::new(vec![Box::new(Fake(list.clone(), Health { source: Source::Files, last_error: None }))], "/h".into(), Path::new("/h/.claude"));
        let terminals = [(7, me), (8, 99_999_997), (9, 99_999_998), (10, 99_999_999)].map(|(id, pid)| terminal(id, pid, Some("/w/shop")));
        let mut order = |now, open: usize| {
            let seen = m.refresh(now, Settings::default(), &[], vec![], &terminals[..open]).unwrap();
            seen.groups.into_iter().flat_map(|g| g.sessions).map(|s| (s.terminal.unwrap(), s.started_at.unwrap())).collect::<Vec<_>>()
        };
        assert_eq!(order(1, 1), [(7, 1)]);
        assert_eq!(order(2, 2), [(7, 1), (8, 2)]);
        list.lock().unwrap().push(s("1", "/w/shop", "busy", Some(me), Some(3)));
        assert_eq!(order(4, 2), [(7, 3), (8, 2)], "an agent begins in the first one, and its own time is shown");
        list.lock().unwrap().clear();
        assert_eq!(order(5, 2), [(7, 1), (8, 2)], "and ends");
        assert_eq!(order(6, 4), [(7, 1), (8, 2), (9, 6), (10, 6)], "two that were opened between two looks");
    }

    #[cfg(unix)]
    #[test]
    fn what_one_agent_said_in_a_plain_terminal_does_not_count_for_the_next() {
        let me = std::process::id();
        let mut other = std::process::Command::new("/bin/sleep").arg("30").spawn().unwrap();
        let list = Arc::new(Mutex::new(vec![]));
        let mut m = Monitor::new(vec![Box::new(Fake(list.clone(), Health { source: Source::Files, last_error: None }))], "/h".into(), Path::new("/h/.claude"));
        let terminals = [terminal(4, me, Some("/w/shop"))];
        let hear = |text: &str, now| drop(terminals[0].listening.lock().unwrap().hear(text.as_bytes(), now));
        let agent = |tool, pid, began| Session { tool, status: Status::Open, ..s(tool, "/w/shop", "idle", Some(pid), Some(began)) };
        let mut look = |now, agent: Option<Session>| {
            *list.lock().unwrap() = agent.into_iter().collect();
            m.refresh(now, Settings::default(), &[], vec![], &terminals);
            let row = m.snapshot.as_ref().unwrap().groups[0].sessions[0].clone();
            let questions = m.news.iter().filter(|event| event.kind == crate::attention::EventKind::Waiting);
            (row.status, row.says.map(|says| says.number), questions.count())
        };
        let codex = |began| Some(agent("codex", other.id(), began));
        let gemini = |began| Some(agent("gemini", me, began));

        // It is stopped in the middle of its question, and the next one asks nothing.
        hear("\x1b]7501;state=blocked:app=codex:kind=permission\x1b\\", 5_000);
        let (status, first, _) = look(6_000, codex(2_000));
        assert_eq!(status, Status::Waiting);
        look(7_000, None);
        assert_eq!(look(9_000, gemini(8_000)), (Status::Open, None, 0));
        assert_eq!(look(60_000, gemini(8_000)), (Status::Open, None, 0), "and no news of a question");

        // This one takes back all that it has reported, and the next one only rings its bell.
        hear("\x1b]7501;state=working:app=codex\x1b\\", 63_000);
        assert_eq!(look(64_000, codex(62_000)).0, Status::Busy);
        hear("\x1b]7501;state=clear\x1b\\", 65_000);
        look(66_000, None);
        hear("\x07", 69_000);
        let (status, next, _) = look(70_000, gemini(68_000));
        let _ = (other.kill(), other.wait());
        assert_eq!(status, Status::Waiting);
        assert!(next > first, "another question has another number");
    }

    #[test]
    fn a_program_is_believed_about_itself() {
        let says = |state| Says { state, need: None, text: String::new(), number: 1 };
        let mut codex = Session { tool: "codex", ..s("1", "/a", "busy", Some(1), None) };
        believe(&mut codex, &says(State::Blocked));
        assert_eq!((codex.status, codex.says.is_some()), (Status::Waiting, true));
        believe(&mut codex, &says(State::Done));
        assert_eq!(codex.status, Status::Idle);
        let mut claude = s("1", "/a", "busy", Some(1), None);
        believe(&mut claude, &says(State::Blocked));
        assert_eq!((claude.status, claude.says), (Status::Busy, None), "its own file says more");
    }

    #[test]
    fn hidden_windows_refresh_less_often() {
        let mut m = Monitor::new(vec![], "/h".into(), Path::new("/h/.claude"));
        let settings = Settings { refresh_ms: 5000, ..Settings::default() };
        assert_eq!(m.beat(1, Instant::now(), true, true, settings).every_ms, 5000);
        assert_eq!(m.beat(1, Instant::now(), true, false, settings).every_ms, 5000, "it can still be seen beside another one");
        assert_eq!(m.beat(1, Instant::now(), false, false, settings).every_ms, HIDDEN_REFRESH_MS);
    }

    #[test]
    fn the_beat_tells_the_page_whether_it_is_seen() {
        let mut m = Monitor::new(vec![], "/h".into(), Path::new("/h/.claude"));
        for (visible, front) in [(true, true), (true, false), (false, false)] {
            let beat = serde_json::to_value(m.beat(1, Instant::now(), visible, front, Settings::default())).unwrap();
            assert_eq!((&beat["visible"], &beat["front"]), (&json!(visible), &json!(front)));
        }
    }

    #[test]
    fn two_processes_with_one_session_id_get_different_keys() {
        let list = Arc::new(Mutex::new(vec![s("1", "/a", "idle", Some(7), None), s("1", "/a", "busy", Some(8), None)]));
        let mut m = Monitor::new(vec![Box::new(Fake(list, Health { source: Source::Files, last_error: None }))], "/h".into(), Path::new("/h/.claude"));
        let keys: Vec<String> = m.refresh(1, Settings::default(), &[], vec![], &[]).unwrap().groups[0].sessions.iter().map(|s| s.key.clone()).collect();
        assert_eq!(keys, ["claude:1", "claude:1#8"]);
    }
}
