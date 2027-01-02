#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use bellboard_core::accounts::{variables, Account, Accounts, Shared};
use bellboard_core::activity::{Activities, Kind};
use bellboard_core::attention::{Event, EventKind};
use bellboard_core::claude::{asks_now, idle_now, waits_now, ClaudeAccounts};
use bellboard_core::cli::{login_shell, run_claude_agents, Clis, NOT_INSTALLED};
use bellboard_core::control::{background, end, place_of, Background};
use bellboard_core::history::{History, Past};
use bellboard_core::launch::open_in_terminal;
use bellboard_core::monitor::{stirs, Monitor, Plain, Terminal};
use bellboard_core::others::{stamp, OtherTools, Stamp};
use bellboard_core::procs::{as_reported, running, AgentScanner};
use bellboard_core::project::typed_folder;
use bellboard_core::pty::{Pty, Start};
use bellboard_core::queries::{self, Queries};
use bellboard_core::screen::{self, Screen};
use bellboard_core::scroll::Scroll;
use bellboard_core::settings::SettingsStore;
use bellboard_core::signals::Listener;
use bellboard_core::single;
use bellboard_core::status::State as Said;
use bellboard_core::status_line;
use bellboard_core::subagents::record_of;
use bellboard_core::talk::{read_sub_talk, read_talk, Turn};
use bellboard_core::own::Owns;
use bellboard_core::tools::{all, by_id, remote, Programs, ANTIGRAVITY, CLAUDE, CODEX, HAS_PHONE, IS_READ, SHELL};
use bellboard_core::types::{AskKind, Beat, Lamp, Notify, OnClose, Session, Settings, Snapshot, ToolInfo, DESKTOP};
use bellboard_core::usage::Usage;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::cell::Cell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::env;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tauri::ipc::{Channel, InvokeResponseBody};
use tauri::{App, AppHandle, Builder, Config, Emitter, Manager, RunEvent, Runtime, State, UserAttentionType, Window, WindowEvent};

#[cfg(target_os = "macos")]
mod mac;
#[cfg(windows)]
mod win;
mod accounts;
mod attach;
mod auto;
mod own;
mod tray;
mod update;
mod words;

#[cfg(target_os = "macos")]
use mac as system;
#[cfg(windows)]
use win as system;
use auto::By;
use words::Words;

/// Other systems have no notifications yet.
#[cfg(not(any(target_os = "macos", windows)))]
mod system {
    pub fn listen(_: impl Fn(String) + Send + Sync + 'static) {}
    pub fn notify(_: &str, _: &str, _: &str) {}
    pub fn withdraw(_: &str) {}
    pub fn copied_paths() -> Vec<std::path::PathBuf> {
        Vec::new()
    }
}

/// `claude agents`, which tools are installed, and which agents here have been idle for long.
const SLOW_REFRESH: Duration = Duration::from_secs(30);
/// `claude agents` while the window is closed. Each time a whole program starts, for every account, and that was the most
/// that this app cost by the day. An agent in the background that begins to wait is heard of so much later then.
const UNSEEN_REFRESH: Duration = Duration::from_secs(120);

/// Whether the agents of Claude Code are to be listed again so long after the last time.
fn lists_again(seen: bool, since: Duration) -> bool {
    since >= if seen { SLOW_REFRESH } else { UNSEEN_REFRESH }
}
/// For the tools to be found before the first look at the board. That takes some milliseconds, but a folder in PATH
/// can be on a disk that never answers.
const SEARCH_LONGEST: Duration = Duration::from_secs(2);
/// A living page answers at once, also when it is busy or hidden.
const PAGE_ANSWERS: Duration = Duration::from_secs(4);
/// A question that is still there this long after an answer did not get it, and may be answered again.
const ANSWER_AGAIN: Duration = Duration::from_secs(3);

/// For a tool to see that its terminal has another size, before it gets the old one back.
const REDRAW: Duration = Duration::from_millis(100);
/// For a tool to show what was typed into it, and how often its screen is looked at in that time.
const SHOWS_TEXT: Duration = Duration::from_millis(2500);
const LOOK_AT_TEXT: Duration = Duration::from_millis(60);
/// For a tool to draw its screen for another size.
const DRAWS_FOR_SIZE: Duration = Duration::from_millis(500);
/// For the board to look at the sessions when it is asked to.
const BOARD_LOOKS: Duration = Duration::from_secs(1);
/// The same where nothing may be done without that look.
const BOARD_MUST_LOOK: Duration = Duration::from_secs(10);
/// For a tool to draw its screen again, and how seldom it is asked to: the user sees it jump. A test has a
/// tool that is slow on purpose, and may run on a machine that is slow too.
const DRAWS_AGAIN: Duration = Duration::from_secs(if cfg!(test) { 3 } else { 1 });
const DRAW_AGAIN_AFTER: Duration = Duration::from_secs(10);
/// For the page to look whether the command for the phone stands alone, and to say what is to be done.
const PHONE_DECIDES: Duration = Duration::from_secs(6);
/// For a new agent to wait for its first message. The user may have to trust the folder before.
const FIRST_WAITS: Duration = Duration::from_secs(if cfg!(test) { 25 } else { 90 });
/// A tool draws more by itself a moment after its first prompt, such as a notice or its status line. A message that is
/// typed in between is not sent, as those rows could be a list that it has opened. So the first one waits until the tool
/// has written nothing for this long, in milliseconds, but not longer than `STILL_LONGEST` while the agent is idle: there
/// are screens that never stand still.
const STANDS_STILL: i64 = 1_000;
const STILL_LONGEST: Duration = Duration::from_secs(if cfg!(test) { 4 } else { 15 });
/// No time is long enough for that: under load a row of a plugin came 8 seconds after the prompt. When something has come
/// between the typing and Enter, a first message is taken back and typed again, but not more often than this in all.
const TYPED_MOST: u8 = 3;

/// For the last output of a program that has ended to be read.
const LAST_ARRIVES: Duration = Duration::from_secs(2);
/// How many of the terminals that have ended keep their last words: those that ended last.
const LAST_WORDS: usize = 8;

/// A terminal is read no faster than the page draws it. The reader waits when the page has got more than this and
/// has not drawn it yet, and goes on at `AHEAD_GO` or less. Each piece counts as its bytes and `PIECE` more, in what
/// has gone to the page and in what it has drawn. However short a piece is, the page needs memory of its own for it
/// until it is drawn: a program that writes short lines makes some 80,000 pieces of its first MiB, and those would
/// take hundreds of MB there.
const AHEAD_MOST: usize = 1 << 20;
const AHEAD_GO: usize = 256 << 10;
/// As `PIECE` in `web/term.js`: both have to count the same.
const PIECE: usize = 256;
/// For the page to say that it has drawn something, while the reader waits for it. A test looks after one
/// second whether the reader waits, on a machine that may be slow.
const BEHIND_LONGEST: Duration = Duration::from_millis(if cfg!(test) { 2500 } else { 3000 });

/// A page that shows a terminal, and how many pieces of the output have gone to it.
struct Page {
    output: Channel<InvokeResponseBody>,
    sent: u32,
    /// How much that was, and how much of it the page has drawn, as it says. What is counted: see `AHEAD_MOST`.
    got: u64,
    drawn: u64,
    /// While the reader waits for it: since when, or when it last said that it has drawn something.
    behind: Option<Instant>,
}

impl Page {
    fn new(output: Channel<InvokeResponseBody>) -> Self {
        Page { output, sent: 0, got: 0, drawn: 0, behind: None }
    }

    fn send(&mut self, bytes: Vec<u8>) {
        let more = bytes.len() + PIECE;
        if self.output.send(InvokeResponseBody::Raw(bytes)).is_ok() {
            self.sent += 1;
            self.got += more as u64;
        }
        if self.ahead() > AHEAD_MOST {
            self.behind = Some(Instant::now());
        }
    }

    /// How much it has still to draw.
    fn ahead(&self) -> usize {
        (self.got - self.drawn) as usize
    }
}

/// What a terminal has written, what it shows now, and the page while it shows it. One lock for all: a
/// page that begins to look gets everything once, first what was there and then what comes. It also
/// decides who answers a question of the tool to its terminal.
struct Written {
    scroll: Scroll,
    screen: Screen,
    queries: Queries,
    page: Option<Page>,
    /// When its last piece came, in milliseconds since 1970: the time that its reader takes for the listener anyway.
    wrote: i64,
    /// When the terminal last got another size. The tool draws its screen again then.
    sized: Option<Instant>,
    /// It is being closed. Its reader waits for no page any more: a program has to get rid of its output before
    /// it can end.
    closing: bool,
    /// The page was behind while it was being closed, and has not got what came after that.
    missed: bool,
    /// Tells the reader that it does not have to wait any more.
    go: Arc<Condvar>,
}

impl Written {
    fn new(screen: Screen, page: Option<Page>) -> Self {
        Written { scroll: Scroll::default(), screen, queries: Queries::default(), page, wrote: 0, sized: None, closing: false, missed: false, go: Arc::default() }
    }

    /// From now on this page shows it, and first gets all that is kept.
    fn show(&mut self, mut page: Page) {
        page.send(self.scroll.copy());
        self.page = Some(page);
        self.go.notify_all();
    }

    /// No page shows it any more. Returns the one that did.
    fn leave(&mut self) -> Option<Page> {
        self.go.notify_all();
        self.page.take()
    }

    /// The page has drawn so much of all that it has got. What cannot be true changes nothing.
    fn drawn(&mut self, drawn: u64) {
        let Some(page) = self.page.as_mut().filter(|page| (page.drawn..=page.got).contains(&drawn)) else { return };
        page.drawn = drawn;
        if page.behind.is_some() {
            page.behind = (page.ahead() > AHEAD_GO).then(Instant::now);
            if page.behind.is_none() {
                self.go.notify_all();
            }
        }
    }

    /// Takes in a piece of the output, which came `now`. Returns what the app answers to it: nothing while a page is
    /// there, as the page's own terminal does.
    fn take(&mut self, bytes: &[u8], now: i64) -> Vec<u8> {
        self.wrote = now;
        let (asked, mut answers, mut fed) = (self.queries.hear(bytes), vec![], 0);
        self.scroll.push(bytes);
        if let Some(page) = &mut self.page {
            page.send(bytes.to_vec());
        } else {
            for (end, query) in asked {
                // It asks where the cursor is now, and not after what comes behind the question.
                self.screen.feed(&bytes[fed..end]);
                fed = end;
                answers.extend(queries::answer(query, self.screen.cursor()));
            }
        }
        self.screen.feed(&bytes[fed..]);
        answers
    }

    /// Whether the rows that it shows now can be compared with those of an earlier look. In a terminal with
    /// another size a tool shows older rows, or fewer, a moment later.
    fn compares_with(&self, look: Instant) -> bool {
        self.sized.is_none_or(|at| at + DRAWS_FOR_SIZE <= look)
    }
}

/// Waits while the page has too much to draw. The program that writes is held back then by its own terminal, as
/// nobody reads it. Answers whether the page was given up, as it has said nothing for too long: it does not show
/// this terminal any more, and no program waits longer than that for it. The lock is free all the time.
///
/// What the app knows of the terminal waits too: its own picture, and what its listener hears for the board, end
/// with the piece that was read last. So what the board shows of a question can be older than the terminal, and with
/// it an answer from the board or the phone: for `BEHIND_LONGEST` at most with a page that says nothing, and longer
/// with one that draws slowly. `say_to` types a message on the strength of that picture too: if a menu has opened
/// since, the text reaches the menu. A tool that asked for it gets it as a paste, any other as keys, and a digit
/// among them can choose. Enter is pressed only when the text was seen on the input line.
fn wait_for_page(written: &Mutex<Written>) -> bool {
    let mut written = lock(written);
    while let Some(since) = written.page.as_ref().and_then(|page| page.behind) {
        // Not told now: it would come back, and be behind again, for as long as the program does not end.
        if written.closing {
            written.missed = written.leave().is_some();
            return false;
        }
        let left = BEHIND_LONGEST.saturating_sub(since.elapsed());
        if left.is_zero() {
            return written.leave().is_some();
        }
        let go = written.go.clone();
        written = go.wait_timeout(written, left).unwrap_or_else(|e| e.into_inner()).0;
    }
    false
}

/// One terminal of this app. It goes on when the page does not show it, or is loaded again.
struct Open {
    pty: Pty,
    terminal: Terminal,
    written: Arc<Mutex<Written>>,
    size: (u16, u16),
    tool: String,
    folder: PathBuf,
    /// The message that waits until the agent does.
    first: Option<First>,
    /// Held while something is typed on its input line from here: the next one waits until this one is
    /// sent. In it: since when the command for the phone stands there, until the page has decided about it.
    saying: Arc<Mutex<Option<Instant>>>,
    /// The last that was typed here is a first message: no key of the user's came after it, and no other text of the app's.
    /// The screen cannot tell that, as the tool may not have drawn it yet. (An answer from a card is not looked at, as
    /// nothing is taken back while the tool asks.) Only for who holds the lock of the terminals.
    untouched: Cell<bool>,
    /// When its tool was last asked to draw its screen again: see `draw_again`.
    redrawn: Option<Instant>,
    since: Instant,
    /// Who has asked for it.
    by: By,
    /// An agent that the app has opened by itself, and that no page has shown yet. Should it end like that, the user
    /// hears what stood in it: see `last_words`.
    unseen: bool,
}

struct First {
    text: String,
    since: Instant,
    /// Since when the agent has been idle, as long as it is and nothing stands in the way of the message.
    idle: Option<Instant>,
    /// How often it was typed. Each time but the last it was taken back again.
    typed: u8,
}

/// What the page hears when nobody has got a first message.
#[derive(Clone, Serialize)]
struct Unsent {
    key: Option<String>,
    id: u32,
    why: &'static str,
    /// The page does not know it when the agent comes from the line.
    text: String,
}

/// Every terminal of this app has a number, and none is given twice.
#[derive(Default)]
struct Terminals {
    /// The last number given.
    last: u32,
    /// What runs under each number.
    open: HashMap<u32, Open>,
    /// The conversations that are being opened now, and are on no list yet: two programs must not write one.
    coming: Vec<String>,
    /// What is left of those that ended last, the newest at the end: their scroll, and their picture with
    /// its size and its rows.
    ended: VecDeque<(u32, Arc<Mutex<Written>>)>,
}

/// What the page has to know to show a terminal that it did not ask for.
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct TerminalView {
    id: u32,
    /// The session that it goes on with.
    key: Option<String>,
    tool: String,
    folder: String,
    /// What it wrote is only right in a picture of the same size.
    cols: u16,
    rows: u16,
    /// The number of the schedule that has opened it. The page shows it at once when the user has just asked for that.
    #[serde(skip_serializing_if = "Option::is_none")]
    schedule: Option<u64>,
}

impl Terminals {
    /// What a terminal has written, also of one that has ended.
    fn written(&self, id: u32) -> Option<&Arc<Mutex<Written>>> {
        let ended = || self.ended.iter().find(|(ended, _)| *ended == id).map(|(_, written)| written);
        self.open.get(&id).map(|open| &open.written).or_else(ended)
    }
}

impl Open {
    /// Ends what runs in it.
    fn close(&self) {
        let mut written = lock(&self.written);
        written.closing = true;
        written.go.notify_all();
        drop(written);
        self.pty.close();
    }

    fn view(&self) -> TerminalView {
        let ((cols, rows), folder) = (self.size, self.folder.to_string_lossy().into_owned());
        let schedule = match self.by {
            By::Schedule(id) => Some(id),
            By::User => None,
        };
        TerminalView { id: self.terminal.id, key: self.terminal.key.clone(), tool: self.tool.clone(), folder, cols, rows, schedule }
    }

    /// Whether it was opened for the user's shell. An agent that was started in it can end, or be put aside,
    /// at any moment, and then the shell or another agent has the keys: see `for_typing`.
    fn is_plain(&self) -> bool {
        self.terminal.plain.is_some()
    }

    /// In a plain terminal the app types nothing by itself, no message and no answer: with Enter it would be a
    /// command, and one key can already be the answer to another question.
    fn for_typing(&self) -> Result<&Self, &'static str> {
        if self.is_plain() { Err("inShell") } else { Ok(self) }
    }

    /// The rows that it shows now.
    fn shows(&self) -> Vec<String> {
        lock(&self.written).screen.rows()
    }

    /// Gives it another size. The picture has it first: what the tool draws for that size comes after.
    fn fit(&self, cols: u16, rows: u16) {
        lock(&self.written).screen.resize(cols, rows);
        self.resize(cols, rows);
    }

    /// The same without the picture, only for the tool to draw again.
    fn resize(&self, cols: u16, rows: u16) {
        lock(&self.written).sized = Some(Instant::now());
        self.pty.resize(cols, rows);
    }
}

struct Hub {
    settings: Mutex<SettingsStore>,
    latest: Mutex<(Option<Snapshot>, Option<Beat>)>,
    /// When the look began that `latest` is from, and who waits for a newer one.
    looked: (Mutex<Option<Instant>>, Condvar),
    programs: Arc<Mutex<Programs>>,
    tools: Mutex<Vec<ToolInfo>>,
    /// The agents that the user has added.
    owns: Mutex<Owns>,
    /// For the small scripts that open a terminal window.
    scratch: PathBuf,
    /// For what the user pastes into a message and is no file yet.
    pasted: PathBuf,
    home: PathBuf,
    accounts: Mutex<Accounts>,
    /// The accounts that were there at the last look.
    shared: Shared,
    /// The looks that `shared` comes from. It is held while that is changed.
    found: Mutex<accounts::Looks>,
    /// What the tools have said about their accounts, by the id of the account.
    usages: Mutex<HashMap<String, Usage>>,
    /// The user wants them asked now.
    again: accounts::Again,
    clis: Arc<Clis>,
    /// Conversations from before, as they were last listed, and the looks that they come from.
    past: Mutex<(History, Vec<Past>, accounts::Looks)>,
    /// The terminals inside this window, by their number.
    terminals: Mutex<Terminals>,
    /// The language of the page. Nothing until the page has started.
    page: Mutex<Option<Words>>,
    /// How many questions went to the page, and how many of them it has heard.
    asked: AtomicU64,
    heard: AtomicU64,
    /// A newer version, once one is out.
    newer: Mutex<Option<update::Newer>>,
    /// This app ends, because the user quits or because a new version is being put in place. Only the second can be over
    /// again. See `leaves`.
    quits: AtomicBool,
    updates: AtomicBool,
    /// What the icon's menu shows now.
    menu: Mutex<Option<tray::Shown>>,
    /// Agents with a notification that is still on the screen.
    told: Mutex<HashSet<String>>,
    /// Questions that were answered from here, and when: a second click must not answer the next.
    answered: Mutex<HashMap<String, Instant>>,
    /// Ends the wait between two refreshes early.
    wake: Mutex<Sender<()>>,
    /// The window was open at the last refresh, and who hears that it has been opened.
    seen: AtomicBool,
    opened: Mutex<Sender<()>>,
    /// Something has happened, so new agents are looked for at the usual pace again.
    stirred: Arc<AtomicBool>,
    /// What the app did by itself. Its file is written while this is held, so nobody waits for it who holds
    /// something else, or who draws the window.
    activities: Mutex<Activities>,
    /// What `auto` has found, and the new agents that wait for a place. The last lock of all: see `auto::Line`. One lock
    /// is not here: `claude_settings` has it while it writes the settings that a Claude Code of this app starts with. It is
    /// taken while no other one is held, and no other one is taken under it.
    line: Mutex<auto::Line>,
    /// How full the computer is. There only while the user wants to be warned of that.
    meter: Mutex<Option<auto::Meter>>,
    /// The schedules, with locks of their own: see `auto::Planned`.
    planned: auto::Planned,
    around: auto::Around,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

impl Hub {
    fn refresh_now(&self) {
        self.stirred.store(true, Ordering::SeqCst);
        let _ = lock(&self.wake).send(());
    }

    /// Has the sessions looked at now, and waits for that: what the board shows can be five seconds old.
    /// Goes on without it after `longest`, and says whether there was a new look. Never in the thread that looks.
    fn look_now(&self, longest: Duration) -> bool {
        let asked = Instant::now();
        self.refresh_now();
        let (looked, done) = &self.looked;
        let old = |began: &mut Option<Instant>| began.is_none_or(|began| began < asked);
        !done.wait_timeout_while(lock(looked), longest, old).unwrap_or_else(|e| e.into_inner()).1.timed_out()
    }

    fn words(&self) -> Words {
        lock(&self.page).unwrap_or(Words { zh: false })
    }

    /// A second click must not answer whatever comes next.
    fn answer_once(&self, question: String) -> Result<(), &'static str> {
        let mut answered = lock(&self.answered);
        answered.retain(|_, at| at.elapsed() < ANSWER_AGAIN);
        if answered.insert(question, Instant::now()).is_some() { Err("gone") } else { Ok(()) }
    }

    /// The page names a session by its key; everything else about it is looked up here.
    fn session(&self, key: &str) -> Option<Session> {
        let latest = lock(&self.latest);
        latest.0.iter().flat_map(|s| &s.groups).flat_map(|g| &g.sessions).find(|s| s.key == key).cloned()
    }

    /// The session that the board shows for one of the terminals here.
    fn session_in(&self, terminal: u32) -> Option<Session> {
        let latest = lock(&self.latest);
        latest.0.iter().flat_map(|s| &s.groups).flat_map(|g| &g.sessions).find(|s| s.terminal == Some(terminal)).cloned()
    }

    /// Looked up every time: a terminal can end, and get another size, while something waits for it.
    fn with_terminal<T>(&self, id: u32, look: impl FnOnce(&Open) -> T) -> Result<T, &'static str> {
        lock(&self.terminals).open.get(&id).map(look).ok_or("gone")
    }

    /// What is held while the app types on the input line of this terminal. There is none in a plain one.
    fn saying(&self, id: u32) -> Result<Arc<Mutex<Option<Instant>>>, &'static str> {
        self.with_terminal(id, |open| Ok(open.for_typing()?.saying.clone()))?
    }

    /// Whether this app ends: no agent may start here now.
    fn leaves(&self) -> bool {
        self.quits.load(Ordering::SeqCst) || self.updates.load(Ordering::SeqCst)
    }

    /// Whether what runs in this terminal is about to end, because the user closes it or the app. It can still read keys.
    fn ends(&self, open: &Open) -> bool {
        self.leaves() || lock(&open.written).closing
    }

    /// Whether the agent in a terminal asks something now, for the moment in which the terminal is locked.
    /// The board can be some seconds behind, so this looks where the tool itself tells of it. One that
    /// nothing is known about may ask something.
    fn asks(&self, terminal: u32) -> impl Fn(&Open) -> bool {
        let s = self.session_in(terminal);
        let account = s.as_ref().and_then(|s| self.account(s.tool, &s.account).ok());
        move |open| match (&s, &account) {
            (Some(s), Some(account)) if s.tool == CLAUDE => waits_now(&account.folder, s),
            (Some(s), _) if s.tool != CLAUDE => lock(&open.terminal.listening).says().is_some_and(|says| says.state == Said::Blocked),
            _ => true,
        }
    }

    /// A session on the board, or a conversation from before.
    fn session_or_past(&self, key: &str) -> Option<Session> {
        self.session(key).or_else(|| lock(&self.past).1.iter().find(|p| p.key == key).map(Past::session))
    }

    /// Whether another program than this one has the same conversation open.
    fn is_open_elsewhere(&self, tool: &str, id: &str, pid: u32) -> bool {
        let latest = lock(&self.latest);
        let mut sessions = latest.0.iter().flat_map(|s| &s.groups).flat_map(|g| &g.sessions);
        sessions.any(|s| s.tool == tool && s.session_id.as_deref() == Some(id) && s.pid.is_some_and(|other| other != pid))
    }

    /// Whether this conversation is open somewhere now, with any account.
    fn is_open(&self, tool: &str, id: &str) -> bool {
        let same = |key: &String| accounts::is_conversation(key, tool, id);
        // One that was just started here may not be on the board yet, or not by its own id.
        let here: Vec<u32> = {
            let terminals = lock(&self.terminals);
            if terminals.coming.iter().any(same) {
                return true;
            }
            terminals.open.values().map(|open| &open.terminal).filter(|t| t.key.as_ref().is_some_and(same)).map(|t| t.id).collect()
        };
        let latest = lock(&self.latest);
        let sessions: Vec<_> = latest.0.iter().flat_map(|s| &s.groups).flat_map(|g| &g.sessions).filter(|s| s.tool == tool && s.session_id.is_some()).collect();
        // It has gone on to another conversation since.
        let left = |terminal: &u32| sessions.iter().any(|s| s.terminal == Some(*terminal) && s.session_id.as_deref() != Some(id));
        sessions.iter().any(|s| s.session_id.as_deref() == Some(id)) || here.iter().any(|terminal| !left(terminal))
    }

    fn program(&self, tool: &str) -> Option<PathBuf> {
        let ours = env_path("BELLBOARD_CLAUDE").filter(|_| tool == CLAUDE);
        ours.or_else(|| self.programs().find(by_id(tool)?.program))
    }

    /// A copy: a search can take for ever, and nobody else may have to wait for it.
    fn programs(&self) -> Programs {
        lock(&self.programs).clone()
    }

    /// What the user typed as a folder. `~` is their home.
    fn folder(&self, typed: &str) -> Result<PathBuf, &'static str> {
        let folder = typed_folder(&self.home, typed);
        if folder.is_absolute() && (self.around.is_dir)(&folder) { Ok(folder) } else { Err("noFolder") }
    }
}

#[tauri::command]
fn get_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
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
fn launch(hub: State<Hub>, tool: &str, folder: &str, account: Option<&str>) -> Result<(), &'static str> {
    let folder = hub.folder(folder)?;
    let program = hub.program(tool).ok_or("notInstalled")?;
    let account = hub.account_for(tool, account, &folder)?;
    let programs = hub.programs();
    hub.prepare(&account);
    let words = by_id(tool).map_or(&[][..], |tool| tool.opens(account.name.is_empty()));
    open_in_terminal(&program, words, &programs, &folder, &account, &hub.scratch).map_err(|_| "failed")?;
    hub.refresh_now();
    Ok(())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
enum What {
    New {
        tool: String,
        folder: String,
        /// The name of the account. Without one it is that of the folder's rule, or the one that the user has chosen.
        account: Option<String>,
        /// Also on the maker's own phone app. When nothing is said the setting decides.
        phone: Option<bool>,
        /// Typed and sent once the agent waits for the user.
        #[serde(default)]
        first: Option<String>,
    },
    /// Go on with a session here, in the tool's own way. If it is open somewhere else it is
    /// ended there first: two programs must not write one conversation. `account`: with another
    /// account of the same tool. `shown`: the one that the user sees there. Without a named one it goes on with that, or not
    /// at all: what the page has can be older than what is known here. `first`: as for a new one. What is wrong with it is
    /// said before anything is ended.
    Continue {
        key: String,
        account: Option<String>,
        shown: String,
        #[serde(default)]
        first: Option<String>,
    },
    /// A plain terminal: the user's own shell in this folder.
    Shell { folder: String },
    /// The tool's own way to sign in, in the user's home folder. It is a plain terminal too: what the user types there, and
    /// what stands there, is between them and the tool's maker. This app types nothing there, and writes nothing of it down.
    SignIn { tool: String, account: Option<String> },
}

/// Opens a terminal inside the window and returns its number. A new agent that is over the user's limit, or that would
/// start while the computer is nearly full, is `held`: the user is asked, and nothing has happened. `line` is the answer:
/// `true` puts it in the line, and it is `queued`; `false` starts it all the same.
#[tauri::command(async)]
fn open_here<R: Runtime>(app: AppHandle<R>, what: What, cols: u16, rows: u16, output: Channel<InvokeResponseBody>, line: Option<bool>) -> Result<u32, &'static str> {
    let what = match what {
        What::New { tool, folder, account, phone, first } if line != Some(false) => {
            let hub = app.state::<Hub>();
            let phone = phone.unwrap_or_else(|| lock(&hub.settings).get().phone_new);
            let new = auto::New { tool, folder, account, phone, first };
            if let Err(why) = auto::room(&app) {
                // What is wrong with it is said first: nobody is asked about an agent that cannot start.
                let new = new.certain(&hub)?;
                if line.is_none() {
                    return Err("held");
                }
                auto::wait(&app, new, why, None)?;
                return Err("queued");
            }
            new.into()
        }
        what => what,
    };
    open(&app, what, cols, rows, Some(output), By::User, &|_| Ok(()))
}

/// Opens a terminal of this app and returns its number. `output`: the page that asked for it and
/// shows it. Without one the app opens it by itself, and the page is told that it is there. No limit holds it here:
/// see `auto::room`. `ready`: whether it may still start: see `auto::Ready`. A program, a folder and the start itself can
/// be on a disk that takes hours to answer, so nothing is locked while one of them is waited for.
fn open<R: Runtime>(app: &AppHandle<R>, what: What, cols: u16, rows: u16, output: Option<Channel<InvokeResponseBody>>, by: By, ready: auto::Ready) -> Result<u32, &'static str> {
    let hub = app.state::<Hub>();
    let find = |tool: &str| hub.program(tool).ok_or("notInstalled");
    let (mut conversation, mut first, mut runs) = (None, None, None);
    // `ours`: this app starts Claude Code itself, so its questions can come up here.
    // `record`: the file of a conversation that began with another account.
    let (tool, program, folder, args, record, key, ours, account) = match what {
        What::New { tool, folder, account, phone, first: text } => {
            first = first_message(text)?;
            let phone = phone.unwrap_or_else(|| lock(&hub.settings).get().phone_new);
            let args = if phone && HAS_PHONE.contains(&tool.as_str()) { vec!["--remote-control".to_string()] } else { vec![] };
            let (program, folder) = (find(&tool)?, hub.folder(&folder)?);
            let account = hub.account_for(&tool, account.as_deref(), &folder)?;
            let opens = by_id(&tool).map_or(&[][..], |tool| tool.opens(account.name.is_empty()));
            let args = opens.iter().map(|word| word.to_string()).chain(args).collect();
            let ours = tool == CLAUDE;
            (tool, program, folder, args, None, None, ours, Some(account))
        }
        What::Shell { folder } => {
            let folder = as_reported(&hub.folder(&folder)?);
            let (program, args) = hub.programs().shell().ok_or("notInstalled")?;
            (SHELL.to_string(), program, folder, args, None, None, false, None)
        }
        What::SignIn { tool, account } => {
            let its = by_id(&tool).ok_or("notInstalled")?;
            let words = its.login().ok_or("noLogin")?;
            let program = find(&tool)?;
            let account = hub.account_for(&tool, account.as_deref(), &hub.home)?;
            runs = its.info(None).login;
            (SHELL.to_string(), program, as_reported(&hub.home), words.iter().map(|word| word.to_string()).collect(), None, None, false, Some(account))
        }
        What::Continue { key, account, shown, first: text } => {
            first = first_message(text)?;
            let mut s = hub.session_or_past(&key).ok_or("gone")?;
            let named = account.is_some();
            // One that is open somewhere goes on with the account that it has there.
            if !named && s.pid.is_none() && s.job.is_none() {
                s.account = hub.account_before(&s)?;
            }
            let other = account.filter(|name| *name != s.account);
            // Codex forbids going around its limits, and has no way to do this either.
            if other.is_some() && (s.tool != CLAUDE || s.job.is_some()) {
                return Err("cannotContinue");
            }
            let account = other.as_ref().map_or_else(|| hub.account(s.tool, &s.account), |name| hub.account_to_open(s.tool, name))?;
            if s.pid.is_none() && s.job.is_none() && s.session_id.as_deref().is_some_and(|id| hub.is_open(s.tool, id)) {
                return Err("isOpen");
            }
            if !named && shown != s.account {
                return Err("otherAccount");
            }
            // Everything that can be missing comes first: after that the other one is ended.
            let (program, folder) = (find(s.tool)?, hub.folder(&s.cwd)?);
            let mut record = None;
            let words = match (s.tool, s.job, s.session_id, s.record) {
                (CLAUDE, Some(job), ..) => vec!["attach".to_string(), job],
                (tool, None, Some(id), Some(file)) => {
                    conversation = (tool == CLAUDE).then(|| id.clone());
                    if s.pid.is_some_and(|pid| hub.is_open_elsewhere(tool, &id, pid)) {
                        return Err("isOpen");
                    }
                    let word = [(CLAUDE, "--resume"), (CODEX, "resume"), (ANTIGRAVITY, "--conversation")].into_iter().find(|(t, _)| *t == tool);
                    let word = word.ok_or("cannotContinue")?.1;
                    // The user ends it where it is, also when no page has shown it there: that is no news for the log.
                    if let Some(terminal) = s.terminal {
                        lock(&hub.terminals).open.entry(terminal).and_modify(|open| open.unseen = false);
                    }
                    if s.pid.is_some_and(|pid| !end(pid, s.started_at, false)) {
                        return Err("stillRunning");
                    }
                    // An account finds its own conversations by their id, and others by their file.
                    if tool == CLAUDE && !account.keeps(&file) {
                        record = Some(file);
                        vec![]
                    } else {
                        vec![word.to_string(), id]
                    }
                }
                _ => return Err("cannotContinue"),
            };
            let ours = s.tool == CLAUDE && words.first().is_none_or(|word| word != "attach");
            (s.tool.to_string(), program, folder, words, record, Some(key), ours, Some(account))
        }
    };
    let (programs, plain) = (hub.programs(), tool == SHELL);
    let servers = account.as_ref().and_then(|account| hub.prepare(account).1).filter(|_| ours);
    // The last that is read in the folder before the start.
    let settings = account.as_ref().filter(|_| ours).and_then(|account| hub.claude_settings(account, &folder));
    let files: Vec<(&str, &Path)> = [("--mcp-config", &servers), ("--settings", &settings), ("--resume", &record)].into_iter().filter_map(|(word, file)| Some((word, file.as_deref()?))).collect();
    let variable = account.as_ref().and_then(|account| account.variable());
    let without = account.as_ref().map_or(&[][..], |account| account.without());
    let start = Start { program: &program, shell: plain && runs.is_none(), files: &files, args: &args, variable, without, folder: &folder, cols, rows };
    let by_itself = output.is_none();
    let listening = Arc::new(Mutex::new(Listener::default()));
    let screen = if plain { Screen::none(cols, rows) } else { Screen::new(cols, rows) };
    let written = Arc::new(Mutex::new(Written::new(screen, output.map(Page::new))));
    let (listener, writes, handle) = (listening.clone(), written.clone(), app.clone());
    let (reads, read) = channel::<()>();
    let (told, known) = channel::<()>();
    let id = {
        let mut terminals = lock(&hub.terminals);
        if hub.leaves() {
            return Err("updating");
        }
        if key.as_ref().is_some_and(|key| terminals.coming.contains(key)) {
            return Err("isOpen");
        }
        // Only the start itself comes after this, and nothing else that can wait for a disk or a program.
        ready(false)?;
        terminals.coming.extend(key.clone());
        terminals.last += 1;
        terminals.last
    };
    let on_output = Box::new(move |bytes: &[u8], reply: &dyn Fn(Vec<u8>)| {
        let _ = &reads; // its reader has this, and drops it when there is nothing more to read
        let (mut listener, now) = (lock(&listener), now_ms());
        let before = listener.says();
        let mut answer = listener.hear(bytes, now);
        let changed = listener.says() != before;
        // A shell can ring with each key. While no agent runs there the board has nothing to show of it, but
        // one may just have been started.
        let shown = !plain || listener.has_agent();
        drop(listener);
        let mut written = lock(&writes);
        answer.extend(written.take(bytes, now));
        let behind = written.page.as_ref().is_some_and(|page| page.behind.is_some());
        drop(written);
        reply(answer);
        if changed {
            let hub = handle.state::<Hub>();
            if shown {
                hub.refresh_now();
            } else {
                hub.stirred.store(true, Ordering::SeqCst);
            }
        }
        if behind && wait_for_page(&writes) {
            let _ = handle.emit("terminal-behind", id);
        }
    });
    let (handle, signs_in) = (app.clone(), runs.is_some());
    let on_end = Box::new(move || {
        // Its end does not come before the terminal is on the list and the page is told. One that was closed again before
        // that was never there.
        if known.recv().is_err() {
            return;
        }
        let hub = handle.state::<Hub>();
        let mut terminals = lock(&hub.terminals);
        let (mut missed, mut alone, mut unsent) = (false, None, None);
        if let Some(open) = terminals.open.remove(&id) {
            let written = lock(&open.written);
            missed = written.missed;
            // One that was closed from here did not end by itself.
            if !written.closing {
                // Nobody has got its first message. A schedule that has opened it has done nothing then.
                if let Some(first) = open.first {
                    unsent = Some((first.text, open.by, open.tool.clone(), open.folder.clone(), open.terminal.account.clone()));
                }
                if open.unseen {
                    alone = Some((open.written.clone(), open.tool, open.folder, open.terminal.account));
                }
            }
            drop(written);
            terminals.ended.push_back((id, open.written));
            if terminals.ended.len() > LAST_WORDS {
                terminals.ended.pop_front();
            }
        }
        drop(terminals);
        if missed {
            let _ = handle.emit("terminal-behind", id); // now it gets the last words, and nothing comes after them
        }
        if let Some((text, ..)) = &unsent {
            // Before the end, so that the page has the text when it draws that.
            let _ = handle.emit("first-unsent", Unsent { key: hub.session_in(id).map(|s| s.key), id, why: "ended", text: text.clone() });
        }
        let _ = handle.emit("terminal-ended", id);
        hub.refresh_now();
        if signs_in {
            hub.again.want(); // somebody else may be signed in now
        }
        if let Some((_, by, tool, folder, account)) = unsent {
            auto::unsent(&handle, by, "ended");
            auto::note(&handle, Kind::Unsent, String::new(), tool, folder.to_string_lossy().into_owned(), account, "ended");
        }
        if let Some((written, tool, folder, account)) = alone {
            // The last of it can still be on its way. A program that it has left behind can keep the terminal open.
            let _ = read.recv_timeout(LAST_ARRIVES);
            let words = last_words(&lock(&written).screen.rows());
            auto::note(&handle, Kind::Ended, String::new(), tool, folder.to_string_lossy().into_owned(), account, &words);
        }
    });
    let pty = Pty::open(&start, &programs, on_output, on_end);
    // The program begins in the folder, and the system can have waited for that once more. Meanwhile it may have become too
    // late, or the user wants something else, or the app leaves: then it is closed as it begins, and nobody hears of it.
    let still = ready(true);
    let mut terminals = lock(&hub.terminals);
    terminals.coming.retain(|other| Some(other) != key.as_ref());
    let pty = pty.map_err(|_| "failed")?;
    if let Err(why) = if hub.leaves() { Err("updating") } else { still } {
        pty.close();
        return Err(why);
    }
    let own = by_id(&tool).filter(|tool| tool.own.is_some()).map(|tool| (tool.id.to_string(), folder.clone()));
    let terminal = Terminal { id, pid: pty.pid, account: account.as_ref().map(|account| account.name.clone()), key, listening, plain: plain.then(|| Plain { folder: folder.clone(), runs }), own };
    let first = first.map(|text| First { text, since: Instant::now(), idle: None, typed: 0 });
    // Never a plain terminal: what the user's shell shows is nobody else's, and goes into no log.
    let unseen = by_itself && !plain;
    let open = Open { pty, terminal, written, size: (cols, rows), tool, folder, first, saying: Arc::default(), untouched: Cell::default(), redrawn: None, since: Instant::now(), by, unseen };
    let view = open.view();
    terminals.open.insert(id, open);
    if by_itself {
        let _ = app.emit("terminal-opened", view);
    }
    drop(terminals);
    let _ = told.send(());
    if let (Some(conversation), Some(account)) = (conversation, account) {
        hub.with_accounts(|accounts| accounts.moved(&conversation, record.as_ref().map(|_| account.name.as_str())));
    }
    hub.refresh_now();
    Ok(id)
}

/// What stood at the end in the terminal of an agent that nobody has seen. The user reads it in the log.
fn last_words(rows: &[String]) -> String {
    let rows: Vec<&str> = rows.iter().map(String::as_str).filter(|row| !row.is_empty()).collect();
    let words = rows[rows.len().saturating_sub(12)..].join("\n");
    words.chars().skip(words.chars().count().saturating_sub(1_000)).collect()
}

/// Every terminal of this app, for a page that has just loaded.
#[tauri::command]
fn terminals(hub: State<Hub>) -> Vec<TerminalView> {
    let mut all: Vec<_> = lock(&hub.terminals).open.values().map(Open::view).collect();
    all.sort_by_key(|view| view.id);
    all
}

/// The page shows this terminal from now on: it gets all that is kept of what was written, as one
/// piece, and then what comes. This and `terminal_detach` run in the order in which they are asked for.
/// Of a terminal that has ended it gets the last words, and nothing comes after them but what its reader may
/// still have to read.
#[tauri::command]
fn terminal_attach<R: Runtime>(app: AppHandle<R>, hub: State<Hub>, id: u32, output: Channel<InvokeResponseBody>) -> Result<(), &'static str> {
    let mut terminals = lock(&hub.terminals);
    if let Some(open) = terminals.open.get_mut(&id) {
        open.unseen = false;
    }
    let mut written = lock(terminals.written(id).ok_or("gone")?);
    written.show(Page::new(output));
    let dropped = written.scroll.dropped();
    drop(written);
    if let Some(open) = terminals.open.get(&id).filter(|_| dropped) {
        // The beginning is lost, so the tool has to draw its screen again. It does when its size changes.
        open.resize(open.size.0.saturating_sub(1), open.size.1);
        std::thread::spawn(move || {
            std::thread::sleep(REDRAW);
            // Looked up again: the page may have given it another size by now.
            if let Some(open) = lock(&app.state::<Hub>().terminals).open.get(&id) {
                open.resize(open.size.0, open.size.1);
            }
        });
    }
    Ok(())
}

/// The page does not show this terminal any more: from now on the app answers it. Returns how many pieces
/// have gone to the page. A long one takes a longer way than this answer, and the page still answers what
/// is asked in it. Also of one that has ended: its reader may still have something to read, and waits for the page.
#[tauri::command]
fn terminal_detach(hub: State<Hub>, id: u32) -> u32 {
    let page = lock(&hub.terminals).written(id).and_then(|written| lock(written).leave());
    page.map_or(0, |page| page.sent)
}

/// The page has drawn so much of what came since its last `terminal_attach`, what that sent included: of each piece
/// its bytes, and `PIECE` more. It says so again and again, as the terminal is read no faster than that. This runs
/// in the order in which it is asked for too, so it is never about an older one.
#[tauri::command]
fn terminal_drawn(hub: State<Hub>, id: u32, drawn: u64) {
    if let Some(written) = lock(&hub.terminals).written(id) {
        lock(written).drawn(drawn);
    }
}

#[tauri::command]
fn terminal_type(hub: State<Hub>, id: u32, text: &str) {
    if let Some(open) = lock(&hub.terminals).open.get(&id) {
        let _ = open.pty.write(text.as_bytes());
        lock(&open.terminal.listening).typed(text);
        if !no_key(text) {
            open.untouched.set(false);
        }
    }
}

/// Whether the terminal of the page says this by itself, and the user has pressed nothing: whether it is in front, what its
/// tool has asked it, and that the mouse moves or its wheel turns. What is not known here counts as a key.
fn no_key(text: &str) -> bool {
    let Some(rest) = text.strip_prefix("\x1b[") else {
        return text.len() > 2 && (text.starts_with("\x1b]") || text.starts_with("\x1bP")); // no more than that is Alt with a key
    };
    match rest.strip_prefix('<') {
        Some(mouse) => mouse.split(';').next().and_then(|what| what.parse::<u8>().ok()).is_some_and(|what| what >= 32),
        None => matches!(rest.trim_start_matches(|c: char| c.is_ascii_digit() || "?>;$".contains(c)), "I" | "O" | "R" | "c" | "n" | "t" | "y"),
    }
}

#[tauri::command]
fn terminal_size(hub: State<Hub>, id: u32, cols: u16, rows: u16) {
    // The size that it has already is no change, and the tool hears nothing of it.
    if let Some(open) = lock(&hub.terminals).open.get_mut(&id).filter(|open| open.size != (cols, rows)) {
        open.size = (cols, rows);
        open.fit(cols, rows);
    }
}

/// Closes a terminal, or forgets the last words of one that has ended.
#[tauri::command]
fn terminal_close(hub: State<Hub>, id: u32) {
    let mut terminals = lock(&hub.terminals);
    match terminals.open.get(&id) {
        Some(open) => open.close(),
        None => terminals.ended.retain(|(ended, _)| *ended != id),
    }
}

/// Ends a session, or takes one that ended long ago off Claude's list: `remove`, which is what
/// the user agreed to. `window`: close the terminal window that it leaves empty as well. A plain terminal
/// is closed, but an agent that was started in one leaves the user's shell there. `since`: only an agent that has
/// been idle for all the time since then, as `auto` has listed it. The user has said yes to the end of that one, and
/// not of one that has got something to do in between, however long the yes has taken.
#[tauri::command(async)]
fn stop(hub: State<Hub>, key: &str, remove: bool, force: bool, window: bool, since: Option<i64>) -> Result<(), String> {
    if since.is_some() && !hub.look_now(BOARD_MUST_LOOK) {
        return Err("failed".into());
    }
    let Some(s) = hub.session(key) else {
        // Before the second yes it was asked to end once already.
        return if since.is_none() || force { Ok(()) } else { Err("changed".into()) };
    };
    if since.is_some_and(|since| auto::idle_long(&s, now_ms()).is_none_or(|(now, _)| now != since)) {
        return Err("changed".into());
    }
    // The board can still show what its status file said before.
    if since.is_some() && s.tool == CLAUDE && !idle_now(&hub.account(s.tool, &s.account)?.folder, &s) {
        return Err("changed".into());
    }
    if remove && (s.job.is_none() || s.pid.is_some()) {
        return Err("changed".into());
    }
    if s.kind == DESKTOP {
        return Err("inApp".into());
    }
    if let Some(job) = &s.job {
        let claude = hub.program(CLAUDE).ok_or("notInstalled")?;
        let programs = hub.programs();
        let account = hub.account(s.tool, &s.account)?;
        background(if remove { Background::Remove } else { Background::Stop }, &claude, &programs, &hub.home, &account, job)?;
        hub.clis.of(&account).refresh();
    } else if let Some(id) = s.terminal.filter(|id| s.tool == SHELL || !hub.with_terminal(*id, Open::is_plain).unwrap_or(false)) {
        terminal_close(hub.clone(), id);
    } else if let Some(pid) = s.pid {
        // The plain terminal that it runs in is the user's, and stays.
        let place = place_of(pid).filter(|_| window && s.terminal.is_none());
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

/// The file with the conversation of a session, or of one of its subagents.
fn record_for(s: &Session, sub: Option<&str>) -> Option<PathBuf> {
    match sub {
        None => s.record.clone(),
        Some(id) if s.tool == CLAUDE => record_of(s.record.as_deref()?, id),
        Some(id) => s.subagents.iter().find(|a| a.id == id)?.record.clone(),
    }
}

/// The conversation, or nothing when it is still as it was at `seen`. `sub`: that of this subagent.
#[tauri::command(async)]
fn talk(hub: State<Hub>, key: &str, seen: Option<Stamp>, sub: Option<&str>) -> Option<(Stamp, Vec<Turn>)> {
    let s = hub.session_or_past(key)?;
    let path = record_for(&s, sub)?;
    let now = stamp(&path).filter(|now| Some(*now) != seen)?;
    let read = if sub.is_some() { read_sub_talk } else { read_talk };
    Some((now, read(s.tool, &path)))
}

/// The conversations from before, newest first, each with the account that it goes on with. `Hub::past` has the one that
/// keeps it: where the user has moved it to can be another one by the time that it goes on.
#[tauri::command(async)]
fn past(hub: State<Hub>) -> Vec<Past> {
    past_with(&hub, |history, accounts| history.list(accounts, &antigravity_dir(&hub.home)))
}

/// `look` is `History::list`, except in a test: that has one that it can hold, as a disk does that does not answer. Nothing
/// is locked meanwhile, and the conversations of the last look can still be read. One who looks at the same time begins
/// without what this one remembers of the files, and reads them all once more. Whoever began first and ends last gets what
/// the newer one has seen.
fn past_with(hub: &Hub, look: impl FnOnce(&mut History, &[Account]) -> Vec<Past>) -> Vec<Past> {
    let (mine, accounts, mut history) = {
        let mut past = lock(&hub.past);
        (past.2.begins(), lock(&hub.shared).clone(), std::mem::take(&mut past.0))
    };
    let list = look(&mut history, &accounts);
    let mut list = {
        let mut past = lock(&hub.past);
        if past.2.ends(mine) {
            (past.0, past.1) = (history, list);
        }
        past.1.clone()
    };
    let known = lock(&hub.accounts);
    for one in &mut list {
        if let Some(account) = known.moved_to(&accounts, one.tool, &one.session_id) {
            one.account.clone_from(&account.name);
        }
    }
    list
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
enum Step {
    Type,
    /// The page has seen that the command stands alone in the line.
    Enter,
    /// Something of the user's was there already. It stays.
    Undo,
}

/// Types the tool's own command for its phone app. Only when it waits for the user to type: in
/// the middle of a question it would be an answer.
///
/// Of a tool that this app does not read nobody knows that. The command is typed there only because the user has looked and
/// said so, and only they press Enter.
#[tauri::command(async)]
fn to_phone(hub: State<Hub>, key: &str, step: Step) -> Result<(), &'static str> {
    let find = || hub.session(key).and_then(|s| Some((remote(s.tool)?, s))).ok_or("gone");
    let (command, s) = find()?;
    let (id, is_read) = (s.terminal.ok_or("gone")?, IS_READ.contains(&s.tool));
    let saying = hub.saying(id)?;
    let mut stands = lock(&saying);
    // The board can be some seconds old; what the program reports itself is not.
    let ((_, s), says) = (find()?, hub.with_terminal(id, |open| lock(&open.terminal.listening).says())?);
    let busy = !(s.lamp() == Lamp::Idle || (!is_read && s.lamp() == Lamp::Open)) || says.is_some_and(|says| !matches!(says.state, Said::Idle | Said::Done)) || hub.with_terminal(id, hub.asks(id))?;
    // The page took too long: a message may have been typed behind it since.
    let late = stands.is_none_or(|since| since.elapsed() >= PHONE_DECIDES);
    match step {
        Step::Enter | Step::Type if busy => return Err("notIdle"),
        Step::Enter | Step::Undo if !is_read => return Err("notAlone"),
        Step::Enter | Step::Undo if late => return Err("notAlone"),
        Step::Type => terminal_type(hub, id, command),
        Step::Undo => terminal_type(hub, id, &"\x7f".repeat(command.len())),
        Step::Enter => {
            terminal_type(hub.clone(), id, "\r");
            until_taken(&hub, id, command);
        }
    }
    *stands = (is_read && matches!(step, Step::Type)).then(Instant::now);
    Ok(())
}

/// Answers with the one key that the agent's own menu takes: a number, or Esc for "no". Only in
/// a terminal of this window, and only while the agent still asks the same thing.
#[tauri::command(async)]
fn answer(hub: State<Hub>, key: &str, ask: &str, choice: u8) -> Result<(), &'static str> {
    let s = hub.session(key).ok_or("gone")?;
    let account = hub.account(s.tool, &s.account)?;
    let now = asks_now(&account.folder, &s).filter(|now| s.ask.as_ref() == Some(now) && now.id == ask && now.simple).ok_or("gone")?;
    let keys = match (now.kind, choice) {
        (AskKind::Permission, 0) => "\x1b".to_string(),
        (AskKind::Permission, 1) => "1".to_string(),
        (AskKind::Question, 1..) if now.questions.first().is_some_and(|q| usize::from(choice) <= q.choices.len()) => choice.to_string(),
        _ => return Err("gone"),
    };
    let terminals = lock(&hub.terminals);
    let open = s.terminal.and_then(|id| terminals.open.get(&id)).ok_or("gone")?.for_typing()?;
    hub.answer_once(ask.to_string())?;
    open.pty.write(keys.as_bytes()).map_err(|_| "failed")?;
    hub.refresh_now();
    Ok(())
}

/// Presses a number in a menu that the page has read from the terminal's screen. Only while the
/// program still reports the very same stop.
#[tauri::command(async)]
fn pick(hub: State<Hub>, key: &str, number: u64, choice: u8) -> Result<(), &'static str> {
    let s = hub.session(key).filter(|s| s.tool == CODEX && (1..=9).contains(&choice)).ok_or("gone")?;
    let terminals = lock(&hub.terminals);
    let (id, open) = s.terminal.and_then(|id| Some((id, terminals.open.get(&id)?))).ok_or("gone")?;
    open.for_typing()?;
    if !lock(&open.terminal.listening).says().is_some_and(|says| says.state == Said::Blocked && says.number == number) {
        return Err("gone");
    }
    hub.answer_once(format!("{id}:{number}"))?;
    let key = choice.to_string();
    open.pty.write(key.as_bytes()).map_err(|_| "failed")?;
    lock(&open.terminal.listening).typed(&key);
    hub.refresh_now();
    Ok(())
}

/// Sends a message to an agent: see `say_to`.
#[tauri::command(async)]
fn say(hub: State<Hub>, key: &str, text: &str) -> Result<(), &'static str> {
    let s = hub.session(key).ok_or("gone")?;
    say_to(&hub, s.terminal.ok_or("notHere")?, text, None)
}

/// The message as it is typed.
fn message(text: &str) -> Result<String, &'static str> {
    match screen::clean(text) {
        text if text.is_empty() => Err("empty"),
        text if text.chars().count() > screen::LONGEST => Err("tooLong"),
        text => Ok(text),
    }
}

/// The message that an agent is opened with. An empty box is none.
fn first_message(text: Option<String>) -> Result<Option<String>, &'static str> {
    text.filter(|text| !text.trim().is_empty()).map(|text| message(&text)).transpose()
}

/// Asks the tool in this terminal to draw its screen again when the app's picture of it is lost, and waits
/// for that. It does when its width changes, so it gets one column less for a moment. Tells whether it was
/// asked: what is there then can still be a part of its screen, as it can pause in the middle of drawing.
fn draw_again(hub: &Hub, id: u32, text: &str) -> Result<bool, &'static str> {
    if let Some(open) = lock(&hub.terminals).open.get_mut(&id) {
        if !lock(&open.written).screen.is_lost() || open.redrawn.is_some_and(|at| at.elapsed() < DRAW_AGAIN_AFTER) {
            return Ok(false);
        }
        open.redrawn = Some(Instant::now());
        open.fit(open.size.0.saturating_sub(1), open.size.1);
    }
    std::thread::sleep(REDRAW);
    // The page may have given it another size by now.
    hub.with_terminal(id, |open| open.fit(open.size.0, open.size.1))?;
    let has_line = |rows: &[String]| screen::refuses(rows, text) != Some("noLine");
    let (asked, mut last) = (Instant::now(), Vec::new());
    while asked.elapsed() < DRAWS_AGAIN {
        std::thread::sleep(LOOK_AT_TEXT);
        let rows = hub.with_terminal(id, Open::shows)?;
        // The same twice, as it can draw in several pieces.
        if has_line(&rows) && rows == last {
            return Ok(true);
        }
        last = rows;
    }
    hub.with_terminal(id, |open| {
        let mut written = lock(&open.written);
        if !has_line(&written.screen.rows()) {
            // It may have drawn nothing, and what it changes later is not all that there is.
            written.screen.lose();
        }
        true
    })
}

/// Waits until the tool has taken an Enter: the text does not stand on its input line any more. What is
/// typed before that can reach the tool in one piece with the Enter, and then it is one text with two lines.
/// The same for the keys that take the text back. Tells whether it is gone.
fn until_taken(hub: &Hub, id: u32, text: &str) -> bool {
    until_seen_twice(|| !hub.with_terminal(id, |open| screen::typed_alone(&open.shows(), text)).unwrap_or(false))
}

/// Looks again and again until two looks in a row see it, but not for ever. One look can come in the middle
/// of a drawing, when a text that is still there is not on the screen.
fn until_seen_twice(mut look: impl FnMut() -> bool) -> bool {
    let (began, mut seen) = (Instant::now(), false);
    while began.elapsed() < SHOWS_TEXT {
        let last = std::mem::replace(&mut seen, look());
        if last && seen {
            return true;
        }
        std::thread::sleep(LOOK_AT_TEXT);
    }
    false
}

/// Writes these keys into a terminal once two looks in a row find it `right`, or says that this has not happened. One look
/// can come in the middle of a drawing. The second look, the question and the keys are one: the terminal is locked for
/// all of them. `first`: for a first message, see `say_to`.
fn press(hub: &Hub, id: u32, keys: &[u8], first: bool, mut right: impl FnMut(&Open) -> bool) -> Result<(), &'static str> {
    let (began, mut good) = (Instant::now(), false);
    loop {
        let asks = hub.asks(id);
        let pressed = hub.with_terminal(id, |open| {
            if asks(open) || first && hub.ends(open) {
                return Err("unsent");
            }
            let last = std::mem::replace(&mut good, right(open));
            if last && good {
                open.pty.write(keys).map_err(|_| "gone")?;
            }
            Ok(last && good)
        })??;
        if pressed {
            return Ok(());
        }
        if began.elapsed() >= SHOWS_TEXT {
            return Err("unsent");
        }
        std::thread::sleep(LOOK_AT_TEXT);
    }
}

/// Types a message on the input line of the tool in this terminal, and presses Enter there. Not while
/// the tool asks something, and Enter only when its screen shows exactly this text alone on that line,
/// and nothing that typing it has opened. `unsent`: the text stands in the terminal, and the user has to
/// judge. After every other code nothing of it does.
///
/// `first`: this is a first message, which the app sends by itself: how often it was typed, and when the tool had written
/// last, if its screen was seen to stand still. It is not typed when the tool has written since: its screen changes then.
/// Nothing is typed either while the terminal or the app ends. The board has looked at the sessions just now, so it need
/// not do it again. Both are different when another message goes first: the agent works on that one then.
///
/// Besides the text and Enter there is only one key that the app ever presses for a message: the one that takes the app's
/// own text back, only for a first message, and only while the screen shows exactly that text alone on the input line.
/// See `take_back`.
fn say_to(hub: &Hub, id: u32, text: &str, first: Option<(&mut u8, Option<i64>)>) -> Result<(), &'static str> {
    let text = message(text)?;
    let saying = hub.saying(id)?;
    // One that is free is taken at once. Were it only looked at, another message could still come first.
    let free = saying.try_lock().ok();
    let waits = free.is_none();
    let phone = free.unwrap_or_else(|| lock(&saying));
    if phone.is_some_and(|since| since.elapsed() < PHONE_DECIDES) {
        return Err("taken");
    }
    let asks = hub.asks(id);
    if hub.with_terminal(id, asks)? {
        return Err("asking");
    }
    // First this, as it can take a while: nothing may wait between the new drawing and the look before typing.
    let by_itself = first.is_some();
    if !by_itself || waits {
        hub.look_now(BOARD_LOOKS);
    }
    let drawn = draw_again(hub, id, &text)?;
    let (asks, works) = (hub.asks(id), hub.session_in(id).is_some_and(|s| s.lamp() == Lamp::Working));
    // The rows before typing, unless nothing can be told from a new row: the screen of a tool that is known
    // to work changes by itself, and one that has just been drawn again may not have been whole yet.
    let (look, before) = hub.with_terminal(id, |open| {
        if asks(open) {
            return Err("asking");
        }
        if by_itself && hub.ends(open) {
            return Err("ending");
        }
        let says = lock(&open.terminal.listening).says();
        let works = works || says.as_ref().is_some_and(|says| says.state == Said::Working);
        let look = Instant::now();
        let (before, certain) = {
            let written = lock(&open.written);
            if !drawn && !waits && first.as_ref().is_some_and(|(_, last)| last.is_some_and(|last| last != written.wrote)) {
                return Err("noLine");
            }
            (written.screen.rows(), written.screen.has_certain_line())
        };
        // Also when the same text stands there. Typed once more it would be there twice, and until the
        // tool has drawn that, its screen would look right.
        if let Some(why) = screen::refuses(&before, &text) {
            return Err(why);
        }
        // Whether this tool asks something, nobody has said: see `asks`. Claude Code writes it into a file.
        if says.is_none() && open.tool != CLAUDE && !certain {
            return Err("noLine");
        }
        let keys = screen::keys(&text, lock(&open.terminal.listening).pastes())?;
        open.pty.write(&keys).map_err(|_| "gone")?;
        open.untouched.set(by_itself);
        first.into_iter().for_each(|(typed, _)| *typed += 1);
        Ok((look, (!works && !drawn).then_some(before)))
    })??;
    press(hub, id, b"\r", by_itself, |open| {
        let rows = open.shows();
        // Nor can anything be told from a new row once the terminal has another size.
        match before.as_ref().filter(|_| lock(&open.written).compares_with(look)) {
            Some(before) => screen::enter_sends(before, &rows, &text),
            None => screen::typed_alone(&rows, &text),
        }
    })?;
    hub.refresh_now();
    until_taken(hub, id, &text);
    Ok(())
}

/// Takes a first message back that `say_to` has typed and could not send. Without it one can see what has come onto the
/// screen since: a list that the text has opened is gone then, and a row of the tool's own is still there. The key goes
/// only where Enter could go, so not into a question, and only while exactly this text stands alone on the input line and
/// nothing was typed since: nothing of the user's is lost, and a text that they have sent themselves is not sent once more.
/// Tells whether the text is gone.
fn take_back(hub: &Hub, id: u32, text: &str) -> bool {
    const KEY: &str = "\x7f";
    let (Ok(text), Ok(saying)) = (message(text), hub.saying(id)) else { return false };
    let _alone = lock(&saying);
    // A tool can put several spaces in the place of a tab, Claude Code four, and each takes a key of its own. More keys
    // than there is text do nothing. `screen::keys` types a space behind it.
    let keys = KEY.repeat(text.chars().map(|c| if c == '\t' { 8 } else { 1 }).sum::<usize>() + 1);
    press(hub, id, keys.as_bytes(), true, |open| open.untouched.get() && screen::typed_alone(&open.shows(), &text)).is_ok() && until_taken(hub, id, &text)
}

/// Sends the first messages whose agents wait for the user now, once their screens stand still: see `STANDS_STILL`. An
/// agent in the background that was opened here need not wait: it has been at work for long, and takes a message meanwhile.
/// One that did not wait in all this time may be at a question of its own, or at a sign-in, and nothing is ever typed
/// blind: not the text, not Enter, and not the key that takes the text back, see `take_back`. While something else stands
/// in the way it is tried again: the user may answer a question or close a list. Nothing is typed once the user has said
/// that the terminal or the app may end. Only right after a look of the board, and that must not lead to another look: it
/// would try it again at once.
fn say_first<R: Runtime>(app: &AppHandle<R>) {
    let hub = app.state::<Hub>();
    let waiting: Vec<u32> = lock(&hub.terminals).open.iter().filter(|(_, open)| open.first.is_some()).map(|(id, _)| *id).collect();
    for id in waiting {
        let idle = hub.session_in(id).is_some_and(|s| s.lamp() == Lamp::Idle || s.job.is_some() && s.lamp() == Lamp::Working);
        let first = lock(&hub.terminals).open.get_mut(&id).and_then(|open| {
            if hub.ends(open) {
                return None; // it keeps it: a new version may still not come
            }
            let first = open.first.as_mut()?;
            first.idle = idle.then(|| first.idle.unwrap_or_else(Instant::now));
            let wrote = lock(&open.written).wrote;
            let (still, last_try) = (now_ms() - wrote >= STANDS_STILL, first.since.elapsed() >= FIRST_WAITS);
            let ready = first.idle.is_some_and(|since| still || since.elapsed() >= STILL_LONGEST);
            let first = open.first.take_if(|_| ready || last_try)?;
            // For the log: the terminal can be gone when it is known how this ends.
            Some((first, (still && !last_try).then_some(wrote), open.tool.clone(), open.folder.to_string_lossy().into_owned(), open.terminal.account.clone(), open.by))
        });
        let (Some((mut first, wrote, tool, folder, account, by)), app) = (first, app.clone()) else { continue };
        std::thread::spawn(move || {
            let (hub, before) = (app.state::<Hub>(), first.typed);
            let Err(why) = (if idle { say_to(&hub, id, &first.text, Some((&mut first.typed, wrote))) } else { Err("notIdle") }) else { return };
            let waits = first.since.elapsed() < FIRST_WAITS;
            let again = match why {
                "ending" => true,
                "asking" | "taken" | "noLine" => waits,
                // Not what stood there before: the same words can be the user's own.
                "unsent" => waits && (before + 1..TYPED_MOST).contains(&first.typed) && take_back(&hub, id, &first.text),
                _ => false,
            };
            if again {
                if let Some(open) = lock(&hub.terminals).open.get_mut(&id) {
                    // What stood in the way has changed the screen, or will.
                    open.first = Some(First { idle: None, ..first });
                    return;
                }
            }
            // It was about to end, and now it has.
            let why = if why == "ending" { "gone" } else { why };
            let (key, name) = hub.session_in(id).map(|s| (s.key, s.name)).unzip();
            auto::unsent(&app, by, why);
            auto::note(&app, Kind::Unsent, name.unwrap_or_default(), tool, folder, account, why);
            let _ = app.emit("first-unsent", Unsent { key, id, why, text: first.text });
        });
    }
}

/// The page has started, or changed its language.
#[tauri::command(async)]
fn page_language<R: Runtime>(app: AppHandle<R>, hub: State<Hub>, zh: bool) {
    let words = Words { zh };
    if lock(&hub.page).replace(words) != Some(words) {
        refresh_tray(&app);
    }
}

/// Something in the icon's menu has changed that is not on the board.
fn refresh_tray<R: Runtime>(app: &AppHandle<R>) {
    let hub = app.state::<Hub>();
    // Not while it is locked: the menu is made by the main thread, which may want it too.
    let snapshot = lock(&hub.latest).0.clone();
    if let Some(snapshot) = snapshot {
        tray::update(app, &hub.words(), &snapshot);
    }
}

/// Closes the window. The app and its agents go on, and the icon in the menu bar stays.
#[tauri::command(async)]
fn hide<R: Runtime>(window: Window<R>) {
    // A window that fills the screen would leave an empty black screen behind.
    if window.is_fullscreen().unwrap_or(false) {
        let _ = window.set_fullscreen(false);
        std::thread::sleep(Duration::from_millis(900));
    }
    let _ = window.hide();
}

/// Shows the window, and in it one agent if there is a key.
fn bring_up<R: Runtime>(app: &AppHandle<R>, key: Option<&str>) {
    #[cfg(target_os = "macos")]
    let _ = app.show();
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
        // The page stands still until it hears that it is seen, and the focus is not always given.
        app.state::<Hub>().refresh_now();
    }
    if let Some(key) = key {
        let _ = app.emit("go-to", key);
    }
}

/// Closes all terminals because the app ends, and waits for that. Whoever calls this has seen to it that none can open:
/// the next one of the line would take the first place that is free.
fn end_terminals<R: Runtime>(app: &AppHandle<R>) {
    let hub = app.state::<Hub>();
    lock(&hub.terminals).open.values().for_each(Open::close);
    for _ in 0..30 {
        if lock(&hub.terminals).open.is_empty() {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// The same because the user quits. A new version that cannot be put in place just then changes nothing about that.
fn end_all<R: Runtime>(app: &AppHandle<R>) {
    app.state::<Hub>().quits.store(true, Ordering::SeqCst);
    end_terminals(app);
}

/// Ends the app, and first the terminals inside it.
#[tauri::command(async)]
fn quit<R: Runtime>(app: AppHandle<R>) {
    end_all(&app);
    app.exit(0);
}

/// The page has got a question.
#[tauri::command(async)]
fn heard(hub: State<Hub>) {
    hub.heard.store(hub.asked.load(Ordering::SeqCst), Ordering::SeqCst);
}

/// Lets the page ask the user something. A page that has died hears nothing, and then the window
/// could never be closed: it is loaded again, and does not count until it has started.
fn ask_page<R: Runtime>(app: &AppHandle<R>, event: &str, about: impl serde::Serialize + Clone) {
    let number = app.state::<Hub>().asked.fetch_add(1, Ordering::SeqCst) + 1;
    let _ = app.emit(event, about);
    let app = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(PAGE_ANSWERS);
        let hub = app.state::<Hub>();
        if hub.heard.load(Ordering::SeqCst) < number {
            *lock(&hub.page) = None;
            // The new page asks for the terminal that it shows, and nobody reads what goes to the old one.
            lock(&hub.terminals).open.values().for_each(|open| drop(lock(&open.written).leave()));
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.reload();
            }
        }
    });
}

/// `true` when the app may close now. Otherwise the page asks first, because agents that run
/// inside this window end with it, and those that wait in the line would never start.
fn may_quit<R: Runtime>(app: &AppHandle<R>) -> bool {
    #[derive(Clone, Serialize)]
    struct Lost {
        open: usize,
        waiting: usize,
    }
    let hub = app.state::<Hub>();
    let lost = Lost { open: lock(&hub.terminals).open.len(), waiting: auto::waiting(&hub) };
    if lost.open + lost.waiting == 0 || lock(&hub.page).is_none() {
        return true;
    }
    bring_up(app, None);
    ask_page(app, "quit-asked", lost);
    false
}

/// The window's own close button.
fn close_asked<R: Runtime>(app: &AppHandle<R>) -> bool {
    let hub = app.state::<Hub>();
    let choice = lock(&hub.settings).get().on_close;
    match choice {
        // A page that did not start cannot ask, and must not keep the window open.
        _ if lock(&hub.page).is_none() => true,
        OnClose::Quit => may_quit(app),
        OnClose::Stay | OnClose::Ask => {
            ask_page(app, "close-asked", choice);
            false
        }
    }
}

/// Whether the window is in front, so that the user sees there what is new.
fn is_in_front<R: Runtime>(app: &AppHandle<R>) -> bool {
    app.get_webview_window("main").is_some_and(|w| w.is_focused().unwrap_or(false))
}

/// News that nobody has seen becomes a notification.
fn tell<R: Runtime>(app: &AppHandle<R>, news: &[Event], snapshot: &Snapshot, settings: Settings) {
    let hub = app.state::<Hub>();
    let lamp = |key: &str| snapshot.groups.iter().flat_map(|g| &g.sessions).find(|s| s.key == key).map(Session::lamp);
    let looking = is_in_front(app);
    for event in news {
        let wanted = match event.kind {
            EventKind::Waiting => settings.notify != Notify::Off && lamp(&event.key) == Some(Lamp::Waiting),
            EventKind::Finished => settings.notify == Notify::All,
            EventKind::Ended => false,
        };
        if wanted && !looking {
            let (title, text) = hub.words().news(event);
            system::notify(&event.key, &title, &text);
            lock(&hub.told).insert(event.key.clone());
        }
    }
    // An answered question, or an agent that works again, takes its notification back.
    lock(&hub.told).retain(|key| {
        let current = matches!(lamp(key), Some(Lamp::Waiting | Lamp::Idle));
        if !current {
            system::withdraw(key);
        }
        current
    });
}

/// What can be opened here: every tool, those of the user too, and a plain terminal as the last one. The page has its own
/// words for that.
fn installed(hub: &Hub) -> Vec<ToolInfo> {
    all().into_iter().map(|t| t.info(hub.program(t.id))).chain([plain_terminal()]).collect()
}

/// This one is there before anything has been looked for.
fn plain_terminal() -> ToolInfo {
    ToolInfo { id: SHELL, name: "Terminal", installed: true, ..Default::default() }
}

/// `BELLBOARD_OPEN=<file>`: agents to open at the start, without a click. `tests/cost.mjs` measures the
/// app like that. The file is a list of `{ "what": …, "show": true }`; the page shows one with `show`.
fn open_asked<R: Runtime>(app: &AppHandle<R>, file: &Path) {
    #[derive(Deserialize)]
    struct Asked {
        what: What,
        #[serde(default)]
        show: bool,
    }
    let list: Vec<Asked> = std::fs::read(file).ok().and_then(|text| serde_json::from_slice(&text).ok()).unwrap_or_default();
    for Asked { what, show } in list {
        let Some(id) = open(app, what, 100, 30, None, By::User, &|_| Ok(())).ok().filter(|_| show) else { continue };
        let app = app.clone();
        std::thread::spawn(move || {
            let hub = app.state::<Hub>();
            let key = || hub.session_in(id).map(|s| s.key);
            // The page has started, and hears of the new agent a moment later than this app.
            let ready = || lock(&hub.page).is_some() && key().is_some();
            for _ in 0..60 {
                let was_ready = ready();
                std::thread::sleep(Duration::from_millis(500));
                if let Some(key) = key().filter(|_| was_ready) {
                    let _ = app.emit("go-to", key);
                    return;
                }
            }
        });
    }
}

/// The slow, supported sources, away from the once-a-second refresh. `searched` hears each time that the tools are
/// known; the board waits for the first time only. `opened` hears that the window was opened: whoever looks at it must not
/// wait for the next time.
fn look_around<R: Runtime>(app: AppHandle<R>, search: impl Fn(&Hub) -> Vec<ToolInfo>, searched: Sender<()>, opened: Receiver<()>) {
    let hub = app.state::<Hub>();
    let look = |listed: &mut Option<Instant>| {
        lock(&hub.owns).look_again();
        loop {
            let before = all();
            let found = search(&hub);
            let mut tools = lock(&hub.tools);
            // The user can add one while the others are looked for: see `own::told`.
            if all() == before {
                *tools = found;
                break;
            }
        }
        let _ = searched.send(());
        hub.find_accounts();
        if listed.is_none_or(|at| lists_again(hub.seen.load(Ordering::SeqCst), at.elapsed())) {
            *listed = Some(Instant::now());
            let accounts = lock(&hub.shared).clone();
            accounts.iter().filter(|a| a.tool == CLAUDE && !a.of_cswap()).for_each(|a| hub.clis.of(a).refresh());
        }
        // Not `refresh_now`: that this was done again does not mean that anything has happened.
        let _ = lock(&hub.wake).send(());
    };
    let mut listed = None;
    look(&mut listed);
    let mut tries = 0;
    let mut ask_shell = || {
        tries += 1;
        let Some(shell) = (if tries <= 3 { login_shell() } else { None }) else { return false };
        tries = 3;
        *lock(&hub.programs) = Programs::new(&hub.home, Some(shell.path));
        let mut accounts = lock(&hub.accounts);
        shell.folders.into_iter().for_each(|(tool, folder)| accounts.told(tool, Some(folder)));
        true
    };
    if ask_shell() {
        // Claude Code can be found only now, or in another folder.
        look(&mut None);
    }
    if let Some(file) = env_path("BELLBOARD_OPEN") {
        open_asked(&app, &file);
    }
    // Not before it is known which folders the accounts have.
    let handle = app.clone();
    std::thread::spawn(move || accounts::watch(handle));
    loop {
        let _ = opened.recv_timeout(SLOW_REFRESH);
        while opened.try_recv().is_ok() {}
        if ask_shell() {
            listed = None;
        }
        look(&mut listed);
        auto::look(&app);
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

fn watch<R: Runtime>(app: AppHandle<R>, mut monitor: Monitor, woken: Receiver<()>, searched: Receiver<()>) {
    let hub = app.state::<Hub>();
    // The first look at the board is shown until something changes, and must not say that there are no tools. When
    // the search takes too long it says so all the same, and a later look has them.
    let _ = searched.recv_timeout(SEARCH_LONGEST);
    drop(searched);
    let (mut waiting, mut board) = (0, None);
    loop {
        let started = Instant::now();
        let settings = lock(&hub.settings).get();
        let changed = {
            let tools = lock(&hub.tools).clone();
            let mut terminals: Vec<Terminal> = lock(&hub.terminals).open.values().map(|open| open.terminal.clone()).collect();
            terminals.sort_by_key(|t| t.id);
            monitor.folder = hub.account(CLAUDE, "").map(|a| a.folder.to_string_lossy().into_owned()).unwrap_or_default();
            monitor.rules = hub.rules();
            monitor.accounts_unread = !lock(&hub.accounts).is_known();
            monitor.refresh(now_ms(), settings, &tools, hub.account_info(), &terminals)
        };
        let window = app.get_webview_window("main");
        let visible = window.as_ref().is_some_and(|w| w.is_visible().unwrap_or(true) && !w.is_minimized().unwrap_or(false));
        let before = hub.seen.swap(visible, Ordering::SeqCst);
        if visible && !before {
            let _ = lock(&hub.opened).send(());
        }
        let front = visible && window.is_some_and(|w| w.is_focused().unwrap_or(false));
        let beat = monitor.beat(now_ms(), started, visible, front, settings);
        {
            let mut latest = lock(&hub.latest);
            latest.1 = Some(beat);
            if changed.is_some() {
                latest.0.clone_from(&changed);
            }
        }
        *lock(&hub.looked.0) = Some(started);
        hub.looked.1.notify_all();
        if let Some(snapshot) = changed {
            hub.note_accounts(&snapshot);
            if stirs(board.as_ref(), &snapshot) {
                hub.stirred.store(true, Ordering::SeqCst);
            }
            let now = snapshot.counts.waiting;
            if let Some(window) = app.get_webview_window("main").filter(|_| now != waiting) {
                let _ = window.set_badge_count((now > 0).then_some(now as i64));
                if now > waiting && !window.is_focused().unwrap_or(true) {
                    let _ = window.request_user_attention(Some(UserAttentionType::Informational));
                }
            }
            waiting = now;
            tell(&app, &monitor.news, &snapshot, settings);
            tray::update(&app, &hub.words(), &snapshot);
            let _ = app.emit("state", &snapshot);
            board = Some(snapshot);
        }
        let _ = app.emit("beat", beat);
        say_first(&app);
        if let Some(board) = &board {
            auto::tick(&app, board, now_ms());
        }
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
    let settings = MenuItem::with_id(app, tray::SETTINGS, "Settings…", true, Some("Cmd+,"))?;
    let own = [&Item::about(app, None, None)? as &dyn tauri::menu::IsMenuItem<_>, &line()?, &settings, &line()?, &Item::hide(app, None)?, &Item::hide_others(app, None)?, &line()?, &quit];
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

/// Something in the icon's menu or in the app's own menu.
fn menu_chosen<R: Runtime>(app: &AppHandle<R>, id: &str) {
    // The page shows the settings, at one of its sections if there is a name.
    let settings = |section: Option<&str>| {
        bring_up(app, None);
        let _ = app.emit("settings-asked", section);
    };
    match id {
        "quit" if may_quit(app) => app.exit(0),
        "open" => bring_up(app, None),
        // The page asks first when agents run in the window.
        tray::UPDATE => {
            bring_up(app, None);
            let _ = app.emit("update-asked", ());
        }
        tray::SETTINGS => settings(None),
        tray::ACCOUNTS => settings(Some("accounts")),
        id => {
            if let Some(key) = id.strip_prefix(tray::GO) {
                bring_up(app, Some(key));
            } else if let Some(account) = id.strip_prefix(tray::USE) {
                // A menu has no room for a reason, so the page says it, beside the accounts as they are, and until a choice
                // here has worked: it hears of that too.
                let refused = accounts::choose_from_menu(&app.state::<Hub>(), account).err();
                if refused.is_some() {
                    settings(Some("accounts"));
                }
                let _ = app.emit("refused", refused);
                // The system has moved the mark itself already, also when nothing has changed.
                *lock(&app.state::<Hub>().menu) = None;
                refresh_tray(app);
            }
        }
    }
}

/// The app's own folder. A test run can have one of its own.
fn data_dir<R: Runtime>(app: &App<R>) -> tauri::Result<PathBuf> {
    env_path("BELLBOARD_DATA_DIR").map_or_else(|| app.path().app_data_dir(), Ok)
}

/// Finds the folders, and starts the two threads that watch. This one is the window's, so nothing here takes long.
fn start<R: Runtime>(app: &mut App<R>) -> Result<(), Box<dyn std::error::Error>> {
    start_with(app, installed, auto::Around::default())
}

/// `search` is `installed`, except in a test: that has one that it can hold, as a folder in PATH does that never
/// answers. So a test can say what comes before what, and needs no search that is slow by itself. `around`: the same
/// for what the line has to know of the computer.
fn start_with<R: Runtime>(app: &mut App<R>, search: impl Fn(&Hub) -> Vec<ToolInfo> + Send + 'static, around: auto::Around) -> Result<(), Box<dyn std::error::Error>> {
    let home = app.path().home_dir()?;
    let data_dir = data_dir(app)?;

    let programs = Arc::new(Mutex::new(Programs::new(&home, None)));
    let clis = {
        let (home, programs) = (home.clone(), programs.clone());
        Arc::new(Clis::new(move |account| {
            let (home, programs, account) = (home.clone(), programs.clone(), account.clone());
            Box::new(move || {
                let programs = lock(&programs).clone();
                let claude = env_path("BELLBOARD_CLAUDE").or_else(|| programs.find("claude")).ok_or(NOT_INSTALLED)?;
                run_claude_agents(&claude, &programs, &home, &account)
            })
        }))
    };
    let mut accounts = Accounts::open(data_dir.join("accounts.json"), &home);
    // The same variables that the tools themselves use for a different settings folder.
    variables().for_each(|(tool, name)| accounts.told(tool, env_path(name)));
    let list = accounts.list();
    let claude_dir = list.first().map(|a| a.folder.clone()).unwrap_or_default();
    let shared = Shared::new(Mutex::new(list));
    let stirred = Arc::new(AtomicBool::new(false));
    let others = {
        let (mut scanner, stirred) = (AgentScanner::default(), stirred.clone());
        OtherTools::new(Box::new(move || scanner.scan(stirred.swap(false, Ordering::SeqCst))), shared.clone(), &antigravity_dir(&home))
    };
    let claude = ClaudeAccounts::new(shared.clone(), clis.clone(), running);

    // What was pasted into a message long ago goes now, also when nothing is ever pasted again.
    bellboard_core::attach::forget_old(&data_dir.join("pasted"), std::time::SystemTime::now());
    let (wake, woken) = channel();
    let (open, opened) = channel();
    app.manage(Hub {
        settings: Mutex::new(SettingsStore::open(data_dir.join("settings.json"))),
        latest: Mutex::default(),
        looked: Default::default(),
        tools: Mutex::new(vec![plain_terminal()]),
        programs,
        owns: Mutex::new(Owns::open(data_dir.join("agents.json"))),
        scratch: data_dir.join("launch"),
        pasted: data_dir.join("pasted"),
        home: home.clone(),
        accounts: Mutex::new(accounts),
        shared,
        found: Mutex::default(),
        usages: Mutex::default(),
        again: Default::default(),
        clis,
        past: Mutex::default(),
        wake: Mutex::new(wake),
        seen: AtomicBool::new(true),
        opened: Mutex::new(open),
        stirred,
        terminals: Mutex::default(),
        page: Mutex::default(),
        asked: AtomicU64::new(0),
        heard: AtomicU64::new(0),
        newer: Mutex::default(),
        quits: AtomicBool::new(false),
        updates: AtomicBool::new(false),
        menu: Mutex::default(),
        told: Mutex::default(),
        answered: Mutex::default(),
        activities: Mutex::new(Activities::open(data_dir.join("activity.json"))),
        line: Mutex::default(),
        meter: Mutex::default(),
        planned: auto::Planned::open(data_dir.join("schedules.json"), &around),
        around,
    });
    let (searched, first) = channel();
    let handle = app.handle().clone();
    std::thread::spawn(move || look_around(handle, search, searched, opened));
    let handle = app.handle().clone();
    std::thread::spawn(move || watch(handle, Monitor::new(vec![Box::new(claude), Box::new(others)], home, &claude_dir), woken, first));
    Ok(())
}

fn with_hub<R: Runtime>(builder: Builder<R>) -> Builder<R> {
    builder
        .invoke_handler(tauri::generate_handler![
            get_version,
            get_state,
            set_settings,
            launch,
            open_here,
            terminals,
            terminal_attach,
            terminal_detach,
            terminal_drawn,
            terminal_type,
            terminal_size,
            terminal_close,
            stop,
            show,
            talk,
            answer,
            pick,
            say,
            past,
            to_phone,
            heard,
            page_language,
            hide,
            quit,
            accounts::choose_account,
            accounts::add_account,
            accounts::share_account,
            accounts::rename_account,
            accounts::forget_account,
            accounts::ask_accounts,
            accounts::rule_put,
            accounts::rule_remove,
            accounts::rule_for,
            attach::attached,
            attach::copied,
            attach::keep_pasted,
            attach::picture,
            attach::inside,
            own::own_add,
            own::own_remove,
            auto::activity,
            auto::get_auto,
            auto::queue_start,
            auto::queue_remove,
            auto::schedules,
            auto::schedule_put,
            auto::schedule_remove,
            auto::schedule_run,
            update::get_newer,
            update::update_now
        ])
        .on_menu_event(|app, event| menu_chosen(app, event.id().as_ref()))
        .on_window_event(|window, event| match event {
            // Coming back to the window must not show data from up to ten seconds ago.
            WindowEvent::Focused(true) => window.state::<Hub>().refresh_now(),
            WindowEvent::CloseRequested { api, .. } if !close_asked(window.app_handle()) => api.prevent_close(),
            _ => {}
        })
}

/// What belongs to the computer around the window: the icon, notifications, and being asked to end.
fn settle_in<R: Runtime>(app: &mut App<R>) -> Result<(), Box<dyn std::error::Error>> {
    tray::make(app.handle())?;
    let handle = app.handle().clone();
    system::listen(move |key| bring_up(&handle, Some(&key)));
    #[cfg(target_os = "macos")]
    {
        let handle = app.handle().clone();
        mac::ask_before_quit(move || may_quit(&handle));
    }
    Ok(())
}

/// `BELLBOARD_HIDDEN=1`: the window stays closed until someone opens it. `tests/cost.mjs` measures
/// the app like that.
fn hide_at_start(config: &mut Config, word: Option<&OsStr>) {
    if word.is_some_and(|word| word == "1") {
        config.app.windows.iter_mut().for_each(|window| window.visible = false);
    }
}

fn main() {
    // Claude Code runs this same program as a status line: see `status_line`.
    let mut args = env::args_os().skip(1);
    if args.next().is_some_and(|word| word == status_line::WORD) {
        std::process::exit(status_line::run(args, now_ms()));
    }
    let (send, opened_again) = channel();
    let again = move || {
        let _ = send.send(());
    };
    #[cfg(windows)]
    if !single::first("com.hillmanchan.bellboard", again) {
        return;
    }
    let builder = with_hub(Builder::default()).setup(move |app| {
        start(app)?;
        settle_in(app)?;
        if update::signed(app.handle()) {
            app.handle().plugin(tauri_plugin_updater::Builder::new().build())?;
            let handle = app.handle().clone();
            std::thread::spawn(move || update::watch(handle));
        }
        let handle = app.handle().clone();
        std::thread::spawn(move || opened_again.iter().for_each(|()| bring_up(&handle, None)));
        Ok(())
    });
    #[cfg(target_os = "macos")]
    let builder = builder.menu(menu);
    let mut context = tauri::generate_context!();
    hide_at_start(context.config_mut(), env::var_os("BELLBOARD_HIDDEN").as_deref());
    let app = builder.build(context).expect("Bellboard could not start");
    // Only the app knows where its folder is. Its window and all that `start` starts begin with `run`, so nothing has yet.
    #[cfg(unix)]
    if data_dir(&app).is_ok_and(|folder| !single::first(&folder, again)) {
        return;
    }
    app.run(|_app, _event| {
        // The Dock icon was clicked while the window was closed.
        #[cfg(target_os = "macos")]
        if let RunEvent::Reopen { has_visible_windows: false, .. } = _event {
            bring_up(_app, None);
        }
    });
}

#[cfg(all(test, unix))]
mod tests;
