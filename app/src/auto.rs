//! What the app does by itself and writes down for the user, and what it finds that the user may want to do: agents in
//! its terminals that have been idle for long. It ends none of them. The page has a button for that.
//!
//! And the line: new agents that wait until fewer others work, or until the computer is less full. The app starts them
//! one after the other, each as the user has asked for it. Nothing that runs is ever paused, slowed or stopped.

use crate::{lock, message, now_ms, open, Hub, What};
use bellboard_core::activity::{Activity, Kind};
use bellboard_core::load::{smooth, Load, LoadMeter};
use bellboard_core::procs::Processes;
use bellboard_core::queue::{full, may_start, Held};
use bellboard_core::screen;
use bellboard_core::tools::HAS_PHONE;
use bellboard_core::types::{Lamp, Session, Snapshot};
use serde::Serialize;
use std::sync::atomic::Ordering;
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, Runtime, State};

/// For this long an agent has to be idle before it is worth a line, in milliseconds.
pub const IDLE_LONG: i64 = if cfg!(test) { 2_000 } else { 10 * 60_000 };
/// The app starts no two of those that wait within this time, in milliseconds: how full the computer is shows a moment
/// after a start.
const BETWEEN: i64 = if cfg!(test) { 700 } else { 5_000 };
/// A new agent has nothing to do for its first seconds, and soon will have. For this long it counts as one that works.
const COUNTS_AS_WORKING: Duration = Duration::from_millis(if cfg!(test) { 1_500 } else { 15_000 });

/// What the page shows of all this.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Auto {
    /// The one that has been idle the longest is the first.
    pub idle: Vec<IdleNow>,
    /// The next one is the first.
    pub queue: Vec<QueuedView>,
    /// In whole percents, and on a Mac with the system's own word for the memory. Only while the user wants to be warned
    /// of it: otherwise nobody looks.
    pub load: Option<Load>,
    /// Why one more agent would have to wait. Known while someone does, and after a start was held.
    pub held: Option<Held>,
    /// How many agents worked then. The page hears of a change only with something else that it shows.
    pub working: usize,
}

/// An agent in a terminal here that has nothing to do.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IdleNow {
    pub key: String,
    pub since: i64,
    /// The memory of its program and of all that this has started.
    pub mb: u64,
    /// The names of the programs that it has started and that still run. See `Processes::runs`.
    pub runs: Vec<String>,
}

/// An agent that waits in the line.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QueuedView {
    pub id: u64,
    pub tool: String,
    pub folder: String,
    /// Without one it is the usual account.
    pub account: Option<String>,
    pub since: i64,
    pub why: Held,
    /// The name of the schedule that starts it.
    pub schedule: Option<String>,
    /// It will be on the maker's own phone app too.
    pub phone: bool,
    /// How the first message begins that the user has typed for it, if they have: see `beginning`. It tells two that
    /// wait for the same folder apart. The message is lost when they take this one out, so the page asks before.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub first: Option<String>,
}

/// At most so many characters of a first message are for the page. All of it can be very long, and it is told of the
/// line again and again.
const BEGINNING: usize = 120;

/// The beginning of a message in one row, or nothing when there is nothing in it. Its last character says when there is
/// more: where the page has room for all of this, nobody could see that otherwise.
pub fn beginning(text: &str) -> Option<String> {
    let row = screen::clean(text).split_whitespace().collect::<Vec<_>>().join(" ");
    match row.chars().count() {
        0 => None,
        1..=BEGINNING => Some(row),
        _ => Some(row.chars().take(BEGINNING - 1).chain(['…']).collect()),
    }
}

/// Who has asked for an agent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum By {
    User,
    #[cfg_attr(not(test), allow(dead_code))] // for the schedules
    Schedule(u64),
}

/// A new agent that the app opens by itself, now or later: all that `What::New` has, as it was when the user asked for
/// it. So `phone` is always there. Being on the phone sends the conversation to the maker of the tool, and a switch that
/// is moved later must not decide that for an agent that starts while nobody looks.
#[derive(Clone, Debug, PartialEq)]
pub struct New {
    pub tool: String,
    pub folder: String,
    pub account: Option<String>,
    pub phone: bool,
    pub first: Option<String>,
}

impl From<New> for What {
    fn from(New { tool, folder, account, phone, first }: New) -> What {
        What::New { tool, folder, account, phone: Some(phone), first }
    }
}

impl New {
    /// The same with the folder and the account that it means now, or why it could not start now either: nobody waits
    /// in the line to hear then that a folder is not there.
    pub fn certain(self, hub: &Hub) -> Result<New, &'static str> {
        if let Some(text) = self.first.as_deref().filter(|text| !text.trim().is_empty()) {
            message(text)?;
        }
        hub.program(&self.tool).ok_or("notInstalled")?;
        let folder = hub.folder(&self.folder)?.to_string_lossy().into_owned();
        let account = Some(hub.account_for(&self.tool, self.account.as_deref())?.name);
        Ok(New { phone: self.phone && HAS_PHONE.contains(&self.tool.as_str()), folder, account, ..self })
    }
}

struct Waiting {
    view: QueuedView,
    new: New,
    by: By,
    /// It is being opened, which can take a while. It stays in the line until that is done, and nobody opens it twice.
    starts: bool,
}

/// What `Hub::line` holds: all that the page knows from here, and the agents that wait. Whoever has this lock takes no
/// other one, opens nothing, writes no file and does not ask the system for anything.
#[derive(Default)]
pub struct Line {
    idle: Vec<IdleNow>,
    waiting: Vec<Waiting>,
    /// The last number given in the line.
    last: u64,
    /// When the app itself last opened one, in milliseconds since 1970.
    pub opened: Option<i64>,
    load: Option<Load>,
    /// What the computer is nearly full of, whether anybody waits for it or not.
    full: Option<Held>,
    held: Option<Held>,
    working: usize,
    /// What the page was told last, without the number of those that work.
    told: Auto,
}

impl Line {
    fn view(&self) -> Auto {
        let whole = |load: Load| Load { cpu: load.cpu.map(f32::round), mem: load.mem.round(), ..load };
        let queue = self.waiting.iter().map(|one| one.view.clone()).collect();
        Auto { idle: self.idle.clone(), queue, load: self.load.map(whole), held: self.held, working: self.working }
    }

    /// Tells the page when something that it shows has changed. While this is locked, so that what was before cannot
    /// come last.
    fn tell<R: Runtime>(&mut self, app: &AppHandle<R>) {
        let now = self.view();
        let told = Auto { working: 0, ..now.clone() };
        if told != self.told {
            self.told = told;
            let _ = app.emit("auto", now);
        }
    }

    fn at(&mut self, id: u64) -> Option<&mut Waiting> {
        self.waiting.iter_mut().find(|one| one.view.id == id)
    }

    /// The last number given here.
    pub fn last(&self) -> u64 {
        self.last
    }

    /// Whether someone waits that has come after this number.
    pub fn has_after(&self, id: u64) -> bool {
        self.waiting.iter().any(|one| one.view.id > id)
    }
}

/// Reads how full the computer is, again and again.
pub type Meter = Box<dyn FnMut() -> Load + Send>;

/// What the line has to know of the whole computer. A test has its own: other agents may work there while it runs, and
/// how full it is nobody can say.
pub struct Around {
    pub working: fn(&Snapshot) -> usize,
    pub meter: Box<dyn Fn() -> Meter + Send + Sync>,
}

impl Default for Around {
    fn default() -> Self {
        let meter = || {
            let mut meter = LoadMeter::new();
            Box::new(move || meter.read()) as Meter
        };
        Around { working: |board| board.counts.working, meter: Box::new(meter) }
    }
}

#[tauri::command]
pub fn get_auto(hub: State<Hub>) -> Auto {
    lock(&hub.line).view()
}

#[tauri::command(async)]
pub fn activity(hub: State<Hub>) -> Vec<Activity> {
    lock(&hub.activities).list()
}

/// Writes down what the app has done, and tells the page that there is something new. `why` is a code: the page has the
/// words for it. Only of an agent that has `Ended` it is what stood in its terminal.
pub fn note<R: Runtime>(app: &AppHandle<R>, kind: Kind, name: String, tool: String, folder: String, why: &str) {
    lock(&app.state::<Hub>().activities).add(Activity { at: now_ms(), kind, name, tool, folder, why: why.into() });
    let _ = app.emit("noted", ());
}

/// Since when an agent in a terminal here has been idle, and its program, if that is long. Only what the tool says of
/// itself counts, and not that its terminal is silent. A plain terminal is never idle: it is the user's own shell.
/// Nor is an agent whose subagents still work.
pub fn idle_long(s: &Session, now: i64) -> Option<(i64, u32)> {
    let since = s.since.filter(|since| now - since >= IDLE_LONG)?;
    (s.terminal.is_some() && s.lamp() == Lamp::Idle && s.subagent_running == 0).then_some((since, s.pid?))
}

/// Looks for them, and tells the page when something has changed. Only on the slow path, as the system has to list
/// every process for it, and it does that once for all of them. When none is idle for long it does nothing.
pub fn look<R: Runtime>(app: &AppHandle<R>) {
    let (hub, now) = (app.state::<Hub>(), now_ms());
    let of = |s: &Session| idle_long(s, now).map(|(since, pid)| (since, s.key.clone(), pid));
    let mut found: Vec<_> = lock(&hub.latest).0.iter().flat_map(|board| &board.groups).flat_map(|group| &group.sessions).filter_map(of).collect();
    found.sort();
    let mut idle = vec![];
    if !found.is_empty() {
        let mut processes = Processes::now();
        idle.extend(found.into_iter().map(|(since, key, pid)| IdleNow { key, since, mb: processes.tree_mb(pid), runs: processes.runs(pid) }));
    }
    let mut line = lock(&hub.line);
    line.idle = idle;
    line.tell(app);
}

/// The terminals of agents that were opened here just now.
fn just_opened(hub: &Hub) -> Vec<u32> {
    let new = |open: &crate::Open| !open.is_plain() && open.since.elapsed() < COUNTS_AS_WORKING;
    lock(&hub.terminals).open.iter().filter(|(_, open)| new(open)).map(|(id, _)| *id).collect()
}

/// How many agents work now: those that the board shows, in every terminal of this computer, and the new ones that it
/// does not count yet.
fn working(hub: &Hub, new: &[u32], board: Option<&Snapshot>) -> usize {
    let sessions = board.iter().flat_map(|board| &board.groups).flat_map(|group| &group.sessions);
    let counted = sessions.filter(|s| s.lamp() == Lamp::Working && s.terminal.is_some_and(|id| new.contains(&id))).count();
    board.map_or(0, hub.around.working) + new.len().saturating_sub(counted)
}

/// Whether one more agent may start now, or what stands in the way.
pub fn room<R: Runtime>(app: &AppHandle<R>) -> Result<(), Held> {
    let hub = app.state::<Hub>();
    let settings = lock(&hub.settings).get();
    if settings.most_working == 0 && !settings.hold_busy {
        return Ok(());
    }
    let new = just_opened(&hub);
    let working = working(&hub, &new, lock(&hub.latest).0.as_ref());
    let mut line = lock(&hub.line);
    let room = may_start(working, settings.most_working, settings.hold_busy, line.full);
    // The page asks for these two when it has heard that a start is held.
    (line.held, line.working) = (room.err(), working);
    room
}

/// Puts a new agent at the end of the line. Returns its number there.
pub fn wait<R: Runtime>(app: &AppHandle<R>, new: New, by: By, why: Held) -> Result<u64, &'static str> {
    let hub = app.state::<Hub>();
    let new = new.certain(&hub)?;
    let account = new.account.clone().filter(|name| !name.is_empty());
    let mut line = lock(&hub.line);
    if hub.leaving.load(Ordering::SeqCst) {
        return Err("updating"); // the line would end with this app
    }
    line.last += 1;
    let first = new.first.as_deref().and_then(beginning);
    let view = QueuedView { id: line.last, tool: new.tool.clone(), folder: new.folder.clone(), account, since: now_ms(), why, schedule: None, phone: new.phone, first };
    line.waiting.push(Waiting { view, new, by, starts: false });
    line.tell(app);
    Ok(line.last)
}

#[cfg_attr(not(test), allow(dead_code))] // for the schedules
#[derive(Debug, PartialEq)]
pub enum Started {
    Opened(u32),
    Queued(u64),
}

/// Starts an agent that the app was told to start by itself. There is nobody to ask, so one that would be held waits in
/// the line.
#[cfg_attr(not(test), allow(dead_code))] // for the schedules
pub fn start<R: Runtime>(app: &AppHandle<R>, new: New, by: By) -> Result<Started, &'static str> {
    if let Err(why) = room(app) {
        return wait(app, new, by, why).map(Started::Queued);
    }
    let id = open(app, new.into(), 100, 30, None, by)?;
    lock(&app.state::<Hub>().line).opened = Some(now_ms());
    Ok(Started::Opened(id))
}

/// Opens one of the line that `starts` already, and takes it out. When that is not possible it is no longer being
/// opened, and has its place again. The page hears of the terminal first.
fn begin<R: Runtime>(app: &AppHandle<R>, id: u64, new: New, by: By) -> Result<(), &'static str> {
    let opened = open(app, new.into(), 100, 30, None, by);
    let hub = app.state::<Hub>();
    let mut line = lock(&hub.line);
    match opened {
        Ok(_) => line.waiting.retain(|one| one.view.id != id),
        Err(_) => line.at(id).into_iter().for_each(|one| one.starts = false),
    }
    line.tell(app);
    opened.map(drop)
}

/// The user does not want this one to wait any more, whatever the limit says.
#[tauri::command(async)]
pub fn queue_start<R: Runtime>(app: AppHandle<R>, hub: State<Hub>, id: u64) -> Result<(), &'static str> {
    let (new, by) = {
        let mut line = lock(&hub.line);
        let one = line.at(id).filter(|one| !one.starts).ok_or("gone")?;
        one.starts = true;
        (one.new.clone(), one.by)
    };
    begin(&app, id, new, by)
}

/// Takes one out of the line. One that is being opened already comes.
#[tauri::command(async)]
pub fn queue_remove<R: Runtime>(app: AppHandle<R>, hub: State<Hub>, id: u64) {
    let mut line = lock(&hub.line);
    line.waiting.retain(|one| one.view.id != id || one.starts);
    line.tell(&app);
}

/// Once after each look at the board: sees whether there is room for the next one in the line, and opens it. It reads
/// how full the computer is only while the user wants to be warned of it, and does nothing when nobody waits either.
/// `snapshot`: the board. `now`: milliseconds since 1970.
pub fn tick<R: Runtime>(app: &AppHandle<R>, snapshot: &Snapshot, now: i64) {
    let hub = app.state::<Hub>();
    let settings = lock(&hub.settings).get();
    // Nobody else ever waits for this lock. A new meter takes its first look, and can say something after the next one.
    let mut meter = lock(&hub.meter);
    let load = if settings.hold_busy {
        let read = meter.as_mut().map(|read| read());
        meter.get_or_insert_with(|| (hub.around.meter)());
        read
    } else {
        *meter = None;
        let mut line = lock(&hub.line);
        (line.load, line.full) = (None, None);
        if line.waiting.is_empty() {
            line.held = None;
            line.tell(app);
            return;
        }
        None
    };
    drop(meter);
    let working = working(&hub, &just_opened(&hub), Some(snapshot));
    let mut line = lock(&hub.line);
    if let Some(load) = load {
        let load = smooth(line.load, load);
        (line.load, line.full) = (Some(load), full(line.full, load));
    }
    let room = may_start(working, settings.most_working, settings.hold_busy, line.full);
    (line.held, line.working) = (room.err(), working);
    if let Err(why) = room {
        line.waiting.iter_mut().for_each(|one| one.view.why = why);
    }
    // A clock that was set back must not keep them waiting.
    let soon = line.opened.is_some_and(|at| (0..BETWEEN).contains(&(now - at)));
    let mut next = None;
    if room.is_ok() && !soon && !hub.leaving.load(Ordering::SeqCst) && !line.waiting.iter().any(|one| one.starts) {
        if let Some(one) = line.waiting.first_mut() {
            one.starts = true;
            next = Some((one.view.id, one.new.clone(), one.by));
            line.opened = Some(now);
        }
    }
    line.tell(app);
    drop(line);
    let Some((id, new, by)) = next else { return };
    // Its folder, or one in PATH, can be on a disk that never answers, and the board must not stand still for it.
    let app = app.clone();
    std::thread::spawn(move || {
        let (tool, folder) = (new.tool.clone(), new.folder.clone());
        match begin(&app, id, new, by) {
            Ok(()) => note(&app, Kind::Started, String::new(), tool, folder, "queue"),
            Err("updating") => {} // the new version may still not come, and then it has its place
            Err(why) => {
                queue_remove(app.clone(), app.state(), id);
                note(&app, Kind::Skipped, String::new(), tool, folder, why);
            }
        }
    });
}

/// How many agents wait in the line.
pub fn waiting(hub: &Hub) -> usize {
    lock(&hub.line).waiting.len()
}
