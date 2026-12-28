//! What the app does by itself and writes down for the user, and what it finds that the user may want to do: agents in
//! its terminals that have been idle for long. It ends none of them. The page has a button for that.
//!
//! And the line: new agents that wait until fewer others work, or until the computer is less full. The app starts them
//! one after the other, each as the user has asked for it. Nothing that runs is ever paused, slowed or stopped.
//!
//! And the schedules: agents that the user wants started at certain times. Each run is a new agent in a terminal here,
//! like any other, and has to wait in the line like any other.

use crate::{is_in_front, lock, message, now_ms, open, system, Hub, Terminals, What};
use bellboard_core::activity::{Activity, Kind};
use bellboard_core::clock::{self, Local};
use bellboard_core::load::{smooth, Load, LoadMeter};
use bellboard_core::procs::Processes;
use bellboard_core::queue::{full, may_start, Held};
use bellboard_core::schedule::{due_while_closed, next_after, Call, How, Ran, Schedule, Schedules, Watch, FAR, GAP};
use bellboard_core::screen;
use bellboard_core::tools::HAS_PHONE;
use bellboard_core::types::{Lamp, Notify, Session, Snapshot};
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, TryLockError};
use std::time::{Duration, Instant, UNIX_EPOCH};
use tauri::{AppHandle, Emitter, Manager, Runtime, State};

/// For this long an agent has to be idle before it is worth a line, in milliseconds.
pub const IDLE_LONG: i64 = if cfg!(test) { 2_000 } else { 10 * 60_000 };
/// The app starts no two of those that wait within this time, in milliseconds: how full the computer is shows a moment
/// after a start.
const BETWEEN: i64 = if cfg!(test) { 700 } else { 5_000 };
/// A new agent has nothing to do for its first seconds, and soon will have. For this long it counts as one that works.
const COUNTS_AS_WORKING: Duration = Duration::from_millis(if cfg!(test) { 1_500 } else { 15_000 });
/// So many seconds are between two looks at which schedules are due. Not shorter in a test: that has a clock of its own,
/// see `Around`.
pub const LOOKS: i64 = 20;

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
    /// Why it could not start: a code. The app does not try it again by itself. The user can, and what they have typed for
    /// it is still there.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub failed: Option<&'static str>,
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
        let folder = hub.folder(&self.folder)?;
        let account = Some(hub.account_for(&self.tool, self.account.as_deref(), &folder)?.name);
        Ok(New { phone: self.phone && HAS_PHONE.contains(&self.tool.as_str()), folder: folder.to_string_lossy().into_owned(), account, ..self })
    }
}

struct Waiting {
    view: QueuedView,
    new: New,
    by: By,
    /// The minute at which a run of a schedule was due, in seconds since 1970, unless the user has asked for it.
    due: Option<i64>,
    /// Whether the user still wants what their schedule was when it came here. Nothing for an agent of their own.
    over: Option<Over>,
    /// It is being opened, which can take a while. It stays in the line until that is done, and nobody opens it twice.
    starts: bool,
}

/// What `Hub::line` holds: all that the page knows from here, the agents that wait, and the runs of the schedules that
/// come. Whoever has this lock takes no other one, opens nothing, writes no file and does not ask the system for
/// anything but the time.
#[derive(Default)]
pub struct Line {
    idle: Vec<IdleNow>,
    waiting: Vec<Waiting>,
    /// The runs that are on their way, by the number of their schedule. Until one has arrived neither a terminal nor the
    /// line knows of it.
    pub comes: HashMap<u64, Arc<Coming>>,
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

/// Whether an agent may still start, or a code. `open` asks twice. Right before the program starts (`false`), as all that
/// it needs has been found by then, which can take hours. And once it runs (`true`), as it begins in its folder, and that
/// can keep it waiting too: only then it is certain that it stays. The terminals can be locked, so this takes no lock,
/// reads no file and waits for nothing.
pub type Ready<'a> = &'a dyn Fn(bool) -> Result<(), &'static str>;

/// Reads how full the computer is, again and again.
pub type Meter = Box<dyn FnMut() -> Load + Send>;

/// Shows a notification of the system: its id, its title and its text.
pub type Notifies = Box<dyn Fn(&str, &str, &str) + Send + Sync>;

/// When a file was last written, in seconds since 1970, if there is one and the disk can say it.
pub type Written = Box<dyn Fn(&Path) -> Option<i64> + Send + Sync>;

/// What the line has to know of the whole computer, and the time that the schedules go by. A test has its own: other
/// agents may work there while it runs, how full it is nobody can say, it cannot wait for nine o'clock, and its disk
/// answers.
pub struct Around {
    pub working: fn(&Snapshot) -> usize,
    pub meter: Box<dyn Fn() -> Meter + Send + Sync>,
    /// Seconds since 1970.
    pub clock: Box<dyn Fn() -> i64 + Send + Sync>,
    /// Seconds too, of a clock that nobody can set. It need not go on while the computer sleeps.
    pub steady: Box<dyn Fn() -> i64 + Send + Sync>,
    /// What the clock of this computer shows then.
    pub local: fn(i64) -> Local,
    /// Whether a folder is there. It can be on a disk that takes its time, or that never answers.
    pub is_dir: Box<dyn Fn(&Path) -> bool + Send + Sync>,
    pub written: Written,
    pub notify: Notifies,
}

impl Default for Around {
    fn default() -> Self {
        let meter = || {
            let mut meter = LoadMeter::new();
            Box::new(move || meter.read()) as Meter
        };
        let began = Instant::now();
        let steady = move || began.elapsed().as_secs() as i64;
        let written = |file: &Path| {
            let time = std::fs::metadata(file).and_then(|meta| meta.modified()).ok()?;
            time.duration_since(UNIX_EPOCH).ok().map(|since| since.as_secs() as i64)
        };
        Around {
            working: |board| board.counts.working,
            meter: Box::new(meter),
            clock: Box::new(|| now_ms() / 1000),
            steady: Box::new(steady),
            local: clock::local,
            is_dir: Box::new(Path::is_dir),
            written: Box::new(written),
            notify: Box::new(system::notify),
        }
    }
}

impl Around {
    fn now(&self) -> Moment {
        Moment { clock: (self.clock)(), steady: (self.steady)() }
    }
}

/// A moment, as both clocks of `Around` say it. The user can set the one, and the other can miss a sleep.
#[derive(Clone, Copy)]
struct Moment {
    clock: i64,
    steady: i64,
}

/// `true` once the user has changed what a schedule starts, or has switched it off or removed it, after somebody has
/// read it to start it. Whoever that is asks this right before, without a lock: see `Planned::change`.
type Over = Arc<AtomicBool>;

struct Kept {
    list: Schedules,
    /// What those hold who have read a schedule as it is now, by its number.
    over: HashMap<u64, Over>,
}

/// The schedules of the user, and the watch over them.
pub struct Planned {
    /// Their file is written while this is held, as that of the log is. So it is taken while no other lock is held, and
    /// only the line may be locked under it.
    kept: Mutex<Kept>,
    /// There is certainly none. Whoever has none pays nothing for them.
    none: AtomicBool,
    /// Held for a look only, which is arithmetic.
    watch: Mutex<Watch>,
    /// When that was, in seconds since 1970.
    pub looked: AtomicI64,
    /// Since when the computer is awake, as that look has found it.
    woke: AtomicI64,
    /// When their file was last written before this app was opened, and when that was, until somebody has looked at what was
    /// due between the two: see `due_while_closed`. Nothing when the disk does not say it.
    closed: Mutex<Option<(i64, i64)>>,
}

/// A run on its way. What it needs can be on a disk that takes hours to answer, or that never does.
pub struct Coming {
    /// The number of its schedule.
    id: u64,
    /// When a look at the clock has called it, or the user.
    called: Moment,
    /// The minute at which it is due, in seconds since 1970. Nothing when the user has asked for it: that one is never too
    /// late.
    due: Option<i64>,
    /// Whether it has a place among those that work, or why it has to wait in the line. Said as it begins, from memory
    /// alone. So those of one minute have their places in the order of the list, and no more of them than there are,
    /// however long the disk of one takes.
    place: Result<(), Held>,
    /// Only one says what becomes of it and writes that down: the one that starts it (`true`), or a later look at the
    /// clock, which gives it up.
    goes: OnceLock<bool>,
    /// Of the schedule as it has read it.
    over: OnceLock<Over>,
}

impl Coming {
    /// For the one that starts it: whether nobody has given it up. From now on nobody does.
    fn goes(&self) -> bool {
        *self.goes.get_or_init(|| true)
    }

    fn is_given_up(&self) -> bool {
        self.goes.get() == Some(&false)
    }

    fn is_over(&self) -> bool {
        self.over.get().is_some_and(is_over)
    }

    /// Whether others still have to reckon with it. A run by the clock is given up when what it needs does not answer. One
    /// that the user has asked for never is, and must not keep its place for good either.
    fn counts(&self, now: Moment) -> bool {
        !self.is_given_up() && !self.is_over() && now.steady - self.called.steady <= GAP
    }

    /// See `Ready`.
    fn ready(&self, hub: &Hub, stays: bool) -> Result<(), &'static str> {
        if self.is_given_up() || stays && !self.goes() {
            return Err("late");
        }
        if self.is_over() {
            return Err("off");
        }
        self.due.map_or(Ok(()), |_| in_time(hub, self.called))
    }
}

fn is_over(over: &Over) -> bool {
    over.load(Ordering::SeqCst)
}

/// Whether it is still right to start what was to start at this moment, or what has come between. It takes no lock.
fn in_time(hub: &Hub, called: Moment) -> Result<(), &'static str> {
    let now = hub.around.now();
    if now.clock - called.clock <= GAP && now.steady - called.steady <= GAP {
        return Ok(());
    }
    // It can go on before the first look after a sleep.
    let slept = now.clock - hub.planned.looked.load(Ordering::SeqCst) > GAP || hub.planned.woke.load(Ordering::SeqCst) > called.clock;
    Err(if slept { "asleep" } else { "late" })
}

impl Planned {
    pub fn open(file: PathBuf, around: &Around) -> Self {
        let written = (around.written)(&file); // before anything here writes it
        let (kept, now) = (Schedules::open(file), (around.clock)());
        Planned {
            none: AtomicBool::new(kept.is_empty()),
            kept: Mutex::new(Kept { list: kept, over: HashMap::new() }),
            watch: Mutex::new(Watch::new(now)),
            looked: AtomicI64::new(now - LOOKS), // so the first look at the board looks at the clock too
            woke: AtomicI64::new(now),
            closed: Mutex::new(written.map(|written| (written, now))),
        }
    }

    /// Which of these were due while the app was not open, with the minute. Once, and not before their file could be read.
    fn missed(&self, list: &[Schedule], local: fn(i64) -> Local) -> Vec<(u64, i64)> {
        if list.is_empty() && !self.none.load(Ordering::SeqCst) {
            return vec![];
        }
        lock(&self.closed).take().map_or(vec![], |(written, now)| due_while_closed(list, written, now, local))
    }

    fn with<T>(&self, act: impl FnOnce(&mut Schedules) -> T) -> T {
        self.act(&mut lock(&self.kept), |kept| act(&mut kept.list))
    }

    fn act<T>(&self, kept: &mut Kept, act: impl FnOnce(&mut Kept) -> T) -> T {
        kept.list.look_again();
        let done = act(kept);
        self.none.store(kept.list.is_empty(), Ordering::SeqCst);
        done
    }

    /// A schedule as it is now, for one who starts it, and what tells them once it is not so any more.
    fn read(&self, id: u64) -> Option<(Schedule, Over)> {
        self.act(&mut lock(&self.kept), |kept| {
            let s = at(&kept.list, id)?;
            Some((s, kept.over.entry(id).or_default().clone()))
        })
    }

    /// Changes this schedule, or removes it, and says whether the user wants something else of it now than before. If so,
    /// all who have read it know that before this returns. Nobody else has to be asked for that right before a start, and
    /// it is the same whoever uses the list at that moment.
    fn change<T>(&self, id: u64, act: impl FnOnce(&mut Schedules) -> Result<T, &'static str>) -> Result<(T, bool), &'static str> {
        self.act(&mut lock(&self.kept), |kept| {
            let was = at(&kept.list, id);
            let done = act(&mut kept.list)?;
            let other = was.is_some_and(|was| !still(&was, at(&kept.list, id).as_ref()));
            if let Some(over) = other.then(|| kept.over.remove(&id)).flatten() {
                over.store(true, Ordering::SeqCst);
            }
            Ok((done, other))
        })
    }

    fn list(&self) -> Vec<Schedule> {
        self.with(|kept| kept.list())
    }

    /// The same for the board, which does not wait for the disk: nothing when one of them is just being written.
    fn list_now(&self) -> Option<Vec<Schedule>> {
        if self.none.load(Ordering::SeqCst) {
            return Some(vec![]);
        }
        let mut kept = match self.kept.try_lock() {
            Err(TryLockError::WouldBlock) => return None,
            Err(TryLockError::Poisoned(kept)) => kept.into_inner(),
            Ok(kept) => kept,
        };
        Some(self.act(&mut kept, |kept| kept.list.list()))
    }

    fn get(&self, id: u64) -> Option<Schedule> {
        self.with(|kept| at(kept, id))
    }

    fn ran(&self, id: u64, how: How, why: &str) {
        self.with(|kept| kept.ran(id, Ran { at: now_ms(), how, why: why.into() }));
    }
}

fn at(list: &Schedules, id: u64) -> Option<Schedule> {
    list.list().into_iter().find(|s| s.id == id)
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
/// words for it. Only of an agent that has `Ended` it is what stood in its terminal. `account`: nothing when nobody knows.
pub fn note<R: Runtime>(app: &AppHandle<R>, kind: Kind, name: String, tool: String, folder: String, account: Option<String>, why: &str) {
    lock(&app.state::<Hub>().activities).add(Activity { at: now_ms(), kind, name, tool, folder, account, why: why.into() });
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

/// How many agents work as the board shows them, in every terminal of this computer, and which terminals here have one.
fn shown(hub: &Hub, board: Option<&Snapshot>) -> (usize, Vec<u32>) {
    let sessions = board.iter().flat_map(|board| &board.groups).flat_map(|group| &group.sessions);
    (board.map_or(0, hub.around.working), sessions.filter(|s| s.lamp() == Lamp::Working).filter_map(|s| s.terminal).collect())
}

/// How many work now: these, and the new ones that the board does not count yet. That is an agent whose terminal was
/// opened here just now, or a run on its way that has a place.
fn working((shown, busy): &(usize, Vec<u32>), terminals: &Terminals, line: &Line, now: Moment) -> usize {
    let new: Vec<_> = terminals.open.values().filter(|open| !open.is_plain() && open.since.elapsed() < COUNTS_AS_WORKING).collect();
    // For a moment a run has both. The terminals and the line are locked together here, so it is never without.
    let comes = line.comes.values().filter(|run| run.place.is_ok() && run.counts(now) && !new.iter().any(|open| open.by == By::Schedule(run.id)));
    shown + new.iter().filter(|open| !busy.contains(&open.terminal.id)).count() + comes.count()
}

/// Whether one more agent may start now, or what stands in the way.
pub fn room<R: Runtime>(app: &AppHandle<R>) -> Result<(), Held> {
    let hub = app.state::<Hub>();
    let settings = lock(&hub.settings).get();
    if settings.most_working == 0 && !settings.hold_busy {
        return Ok(());
    }
    let shown = shown(&hub, lock(&hub.latest).0.as_ref());
    let (terminals, mut line) = (lock(&hub.terminals), lock(&hub.line));
    let working = working(&shown, &terminals, &line, hub.around.now());
    let room = may_start(working, settings.most_working, settings.hold_busy, line.full);
    // The page asks for these two when it has heard that a start is held.
    (line.held, line.working) = (room.err(), working);
    room
}

/// Lets a run of this schedule begin, unless another one is there, and says at once whether it has a place among those
/// that work. There is nobody to ask, so one that would be held waits in the line. So does one that comes while others
/// wait there, or are on their way there, also when there is room at this moment: they go first.
fn comes(hub: &Hub, id: u64, called: Moment, due: Option<i64>) -> Result<Arc<Coming>, &'static str> {
    let settings = lock(&hub.settings).get();
    let shown = shown(hub, lock(&hub.latest).0.as_ref());
    let (terminals, mut line) = (lock(&hub.terminals), lock(&hub.line));
    if terminals.open.values().map(|open| open.by).chain(line.waiting.iter().map(|one| one.by)).any(|by| by == By::Schedule(id)) {
        return Err("open");
    }
    match line.comes.get(&id) {
        // It is there in a moment.
        Some(other) if other.goes.get() == Some(&true) => return Err("open"),
        // It goes by what the user has changed since, and never starts, however long its disk still takes.
        Some(other) if other.is_over() => {}
        // Nobody can see it yet. One that the user has asked for can wait for its disk like that as long as this takes.
        Some(other) if !other.is_given_up() => return Err("coming"),
        // What it needs has not answered to this moment. Another one would only wait beside it.
        Some(_) if due.is_some() => return Err("late"),
        _ => {}
    }
    let working = working(&shown, &terminals, &line, called);
    let room = may_start(working, settings.most_working, settings.hold_busy, line.full);
    let ahead = || line.waiting.iter().rfind(|one| one.view.failed.is_none()).map(|one| one.view.why).or_else(|| line.comes.values().filter(|run| run.counts(called)).find_map(|run| run.place.err()));
    let place = room.err().or_else(ahead).map_or(Ok(()), Err);
    let run = Arc::new(Coming { id, called, due, place, goes: OnceLock::new(), over: OnceLock::new() });
    if let Some(other) = line.comes.insert(id, run.clone()) {
        let _ = other.goes.set(false); // what becomes of this one is the news now
    }
    Ok(run)
}

/// Puts a new agent in the line: at its end, unless it is a `run` by the clock. Those of one minute wait there in the order
/// of the list, whichever disk has answered first, and before those that are due later. But none goes before an agent that
/// the user has put there, or a run that they have asked for. Returns its number there.
pub fn wait<R: Runtime>(app: &AppHandle<R>, new: New, why: Held, run: Option<&Coming>) -> Result<u64, &'static str> {
    let hub = app.state::<Hub>();
    let new = new.certain(&hub)?;
    let account = new.account.clone().filter(|name| !name.is_empty());
    let schedule = run.and_then(|run| hub.planned.get(run.id)).map(|s| s.name);
    let (by, due) = (run.map_or(By::User, |run| By::Schedule(run.id)), run.and_then(|run| run.due));
    // Only a run by the clock has one.
    let turn = |by: By, due: Option<i64>| match by {
        By::Schedule(id) => due.map(|due| (due, id)),
        By::User => None,
    };
    let mut line = lock(&hub.line);
    if hub.leaves() {
        return Err("updating"); // the line would end with this app
    }
    run.map_or(Ok(()), |run| run.ready(&hub, true))?;
    line.last += 1;
    let first = new.first.as_deref().and_then(beginning);
    let view = QueuedView { id: line.last, tool: new.tool.clone(), folder: new.folder.clone(), account, since: now_ms(), why, schedule, phone: new.phone, first, failed: None };
    // Right behind the last one that goes before it.
    let behind = |mine| line.waiting.iter().rposition(|one| turn(one.by, one.due).is_none_or(|turn| turn < mine)).map_or(0, |at| at + 1);
    let at = turn(by, due).map_or(line.waiting.len(), behind);
    line.waiting.insert(at, Waiting { view, new, by, due, over: run.and_then(|run| run.over.get().cloned()), starts: false });
    line.tell(app);
    Ok(line.last)
}

/// Opens one of the line that `starts` already, and takes it out. The page hears of the terminal first. One that cannot
/// be opened has its place again if it `stays` for that reason. One of the user's own always has, and says why: nobody else
/// has what they have typed for it. Otherwise it leaves the line too, and that is written down: at no moment could it be
/// started once more.
fn begin<R: Runtime>(app: &AppHandle<R>, id: u64, new: New, by: By, ready: Ready, stays: fn(&str) -> bool) -> Result<(), &'static str> {
    let began = now_ms();
    let opened = open(app, new.clone().into(), 100, 30, None, by, ready);
    let hub = app.state::<Hub>();
    let mut line = lock(&hub.line);
    let at = line.waiting.iter().position(|one| one.view.id == id);
    let lost = match (opened, at) {
        (Err(why), Some(at)) if by == By::User || stays(why) => {
            let one = &mut line.waiting[at];
            one.starts = false;
            if by == By::User && why != "updating" {
                one.view.failed = Some(why);
            }
            None
        }
        (_, Some(at)) => {
            let one = line.waiting.remove(at);
            opened.err().map(|why| Lost::in_line(one, why))
        }
        _ => None,
    };
    line.tell(app);
    drop(line);
    if let Some(lost) = lost {
        lost.write_down(app);
    }
    opened?;
    if let By::Schedule(id) = by {
        has_run(&hub, id, &new, began);
    }
    Ok(())
}

/// Takes the first one of these out of the line. One that is being opened already comes.
fn take_out<R: Runtime>(app: &AppHandle<R>, which: impl Fn(&Waiting) -> bool) -> Option<Waiting> {
    let hub = app.state::<Hub>();
    let mut line = lock(&hub.line);
    let at = line.waiting.iter().position(|one| !one.starts && which(one))?;
    let one = line.waiting.remove(at);
    line.tell(app);
    Some(one)
}

/// An agent that the app was to start by itself, and has not started.
struct Lost {
    by: By,
    /// The name of its schedule.
    name: String,
    tool: String,
    folder: String,
    account: Option<String>,
    /// When it was to start, in milliseconds since 1970.
    due: i64,
    /// A code.
    why: &'static str,
}

impl Lost {
    /// One that has waited in the line.
    fn in_line(one: Waiting, why: &'static str) -> Self {
        let due = one.due.map_or(one.view.since, |due| due * 1000);
        Lost { by: one.by, name: one.view.schedule.unwrap_or_default(), tool: one.new.tool, folder: one.new.folder, account: one.new.account, due, why }
    }

    fn of(s: &Schedule, due: i64, why: &'static str) -> Self {
        Lost { by: By::Schedule(s.id), name: s.name.clone(), tool: s.tool.clone(), folder: s.folder.clone(), account: s.account.clone(), due, why }
    }

    /// For the user to read later, in the log and in the list of the schedules. When they have removed its schedule, that is
    /// why it has not started, and no news for them.
    fn write_down<R: Runtime>(self, app: &AppHandle<R>) {
        let Lost { by, name, tool, folder, account, due, why } = self;
        let (kind, how, when) = match why {
            "asleep" | "late" | "closed" => (Kind::Missed, How::Missed, due),
            "open" | "coming" | "updating" | "off" => (Kind::Skipped, How::Skipped, now_ms()),
            _ => (Kind::Skipped, How::Failed, now_ms()),
        };
        if let By::Schedule(id) = by {
            let there = app.state::<Hub>().planned.with(|kept| {
                let s = at(kept, id)?;
                // The one that is in the way can still wait in the line, and the list goes on saying so. The file is written
                // all the same: see `due_while_closed`.
                let waits = s.last.filter(|ran| matches!(why, "open" | "coming") && ran.how == How::Queued);
                kept.ran(id, waits.unwrap_or(Ran { at: when, how, why: why.into() }));
                Some(())
            });
            if there.is_none() {
                return;
            }
            // Whoever has switched it off or changed it knows that.
            if why != "off" {
                tell(app, id, &name, false);
            }
        }
        note(app, kind, name, tool, folder, account, why);
    }
}

/// The user does not want this one to wait any more, whatever the limit says.
#[tauri::command(async)]
pub fn queue_start<R: Runtime>(app: AppHandle<R>, hub: State<Hub>, id: u64) -> Result<(), &'static str> {
    let (new, by, over) = {
        let mut line = lock(&hub.line);
        let one = line.at(id).filter(|one| !one.starts).ok_or("gone")?;
        one.starts = true;
        (one.new.clone(), one.by, one.over.clone())
    };
    let ready = |_| if over.as_ref().is_some_and(is_over) { Err("off") } else { Ok(()) };
    begin(&app, id, new, by, &ready, |why| why != "off")?;
    if by != By::User {
        let _ = app.emit("noted", ()); // its schedule says something else now
    }
    Ok(())
}

/// Takes one out of the line, because the user says so.
#[tauri::command(async)]
pub fn queue_remove<R: Runtime>(app: AppHandle<R>, id: u64) {
    if let Some(By::Schedule(schedule)) = take_out(&app, |one| one.view.id == id).map(|one| one.by) {
        app.state::<Hub>().planned.ran(schedule, How::Skipped, "removed");
        let _ = app.emit("noted", ());
    }
}

/// Once after each look at the board: sees whether a schedule is due, which most of the time is the comparison of two
/// numbers, and whether there is room for the next one in the line, and opens it. It reads how full the computer is only
/// while the user wants to be warned of it, and does nothing for the line when nobody waits either.
/// `snapshot`: the board. `now`: milliseconds since 1970.
pub fn tick<R: Runtime>(app: &AppHandle<R>, snapshot: &Snapshot, now: i64) {
    let hub = app.state::<Hub>();
    // A clock that was set back must not keep the watch waiting.
    let (called, mut known) = (hub.around.now(), true);
    if !(0..LOOKS).contains(&(called.clock - hub.planned.looked.load(Ordering::SeqCst))) {
        // Without an answer the next look at the board asks again. That comes soon.
        let list = hub.planned.list_now();
        known = list.is_some();
        list.into_iter().for_each(|list| look_at_clock(app, &list));
    }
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
    let shown = shown(&hub, Some(snapshot));
    let (terminals, mut line) = (lock(&hub.terminals), lock(&hub.line));
    let working = working(&shown, &terminals, &line, called);
    drop(terminals);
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
    if room.is_ok() && !soon && !hub.leaves() && !line.waiting.iter().any(|one| one.starts) {
        // One that could not start waits for the user, and holds up nobody.
        let first = line.waiting.iter_mut().find(|one| one.view.failed.is_none());
        // While nobody has looked at the clock the computer may have slept, and then no run of a schedule starts any more.
        if let Some(one) = first.filter(|one| known || one.by == By::User) {
            one.starts = true;
            next = Some((one.view.id, one.new.clone(), one.by, one.view.schedule.clone(), one.over.clone()));
            line.opened = Some(now);
        }
    }
    line.tell(app);
    drop(line);
    let Some((id, new, by, schedule, over)) = next else { return };
    // Its folder, or one in PATH, can be on a disk that never answers, and the board must not stand still for it.
    let app = app.clone();
    std::thread::spawn(move || {
        let hub = app.state::<Hub>();
        let (tool, folder, account, name) = (new.tool.clone(), new.folder.clone(), new.account.clone(), schedule.unwrap_or_default());
        // Until it does, the computer can fall asleep, and the user can change the schedule. What they have put in the line
        // themselves starts all the same.
        let ready = |_| match &over {
            None => Ok(()),
            Some(over) if is_over(over) => Err("off"),
            Some(_) => in_time(&hub, called),
        };
        // The new version may still not come, and then it has its place.
        match begin(&app, id, new, by, &ready, |why| why == "updating") {
            Ok(()) => note(&app, Kind::Started, name, tool, folder, account, "queue"),
            Err(why) if by == By::User && why != "updating" => note(&app, Kind::Skipped, name, tool, folder, account, why),
            Err(_) => {} // that of a schedule is written down already
        }
    });
}

/// How many agents wait in the line.
pub fn waiting(hub: &Hub) -> usize {
    lock(&hub.line).waiting.len()
}

/// A schedule as the page shows it.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScheduleView {
    #[serde(flatten)]
    schedule: Schedule,
    /// When it is due next, in milliseconds since 1970. Nothing while it is off.
    next: Option<i64>,
    /// Its last run is still there, in a terminal or in the line. Until it is gone there is no other one.
    open: bool,
}

/// Whether a run of this schedule is still there. The line is looked at first: one that leaves it has its terminal
/// already, and would be found nowhere the other way round.
fn runs(hub: &Hub) -> HashSet<u64> {
    let of = |by: By| match by {
        By::Schedule(id) => Some(id),
        By::User => None,
    };
    let mut runs: HashSet<u64> = lock(&hub.line).waiting.iter().filter_map(|one| of(one.by)).collect();
    runs.extend(lock(&hub.terminals).open.values().filter_map(|open| of(open.by)));
    runs
}

#[tauri::command(async)]
pub fn schedules(hub: State<Hub>) -> Vec<ScheduleView> {
    let (list, runs, now, local) = (hub.planned.list(), runs(&hub), (hub.around.clock)(), hub.around.local);
    // The one time of a week that it has can be left out, on the day on which the clock is set.
    let next = |s: &Schedule| next_after(&s.when, now, local).or_else(|| next_after(&s.when, now + FAR, local));
    list.into_iter().map(|s| ScheduleView { next: s.on.then(|| next(&s)).flatten().map(|at| at * 1000), open: runs.contains(&s.id), schedule: s }).collect()
}

/// Keeps a new schedule, or another version of one. What waits in the line for one that the user has switched off, or that
/// would start something else now, must not start any more: the user goes by what the list says.
#[tauri::command(async)]
pub fn schedule_put<R: Runtime>(app: AppHandle<R>, hub: State<Hub>, schedule: Schedule) -> Result<Schedule, &'static str> {
    if schedule.on {
        // What was due until now is decided with what was there until now. Without this look one that is switched on right
        // after its minute would start at once, and the page has said that it is due tomorrow.
        look_at_clock(&app, &hub.planned.list());
    }
    let (new, other) = hub.planned.change(schedule.id, |kept| kept.put(schedule))?;
    if other && take_out(&app, |one| one.by == By::Schedule(new.id)).is_some() {
        hub.planned.ran(new.id, How::Skipped, "off");
    }
    Ok(new)
}

/// Whether the user still wants what they wanted when the schedule `was` this: what it has become says so.
fn still(was: &Schedule, now: Option<&Schedule>) -> bool {
    let starts = |s: &Schedule| (s.tool.clone(), s.folder.clone(), s.account.clone(), s.first.clone(), s.phone);
    now.is_some_and(|now| (now.on || !was.on) && starts(was) == starts(now))
}

/// Its terminal stays open, if it has one. What waits for it in the line goes with it.
#[tauri::command(async)]
pub fn schedule_remove<R: Runtime>(app: AppHandle<R>, hub: State<Hub>, id: u64) -> Result<(), &'static str> {
    hub.planned.change(id, |kept| kept.remove(id))?;
    take_out(&app, |one| one.by == By::Schedule(id));
    Ok(())
}

/// The user wants to see it run now, whether it is on or not. What the last run has done stands in the list as it was when
/// there cannot be another one yet: they hear that at once.
#[tauri::command(async)]
pub fn schedule_run<R: Runtime>(app: AppHandle<R>, id: u64) -> Result<(), &'static str> {
    let hub = app.state::<Hub>();
    let mine = comes(&hub, id, hub.around.now(), None)?;
    run(&app, &mine)
}

/// Sees which of these schedules are due, and starts them, and which runs have come to nothing: the computer has slept, or
/// what they need has not answered for too long. Nothing of that is ever started late.
fn look_at_clock<R: Runtime>(app: &AppHandle<R>, list: &[Schedule]) {
    let hub = app.state::<Hub>();
    let mut watch = lock(&hub.planned.watch);
    let now = hub.around.now();
    let slept = watch.has_slept(now.clock);
    let calls = watch.look(now.clock, list, hub.around.local);
    // In this order: see `in_time`.
    hub.planned.woke.store(watch.awake(), Ordering::SeqCst);
    hub.planned.looked.store(now.clock, Ordering::SeqCst);
    drop(watch);
    let of = |id: u64, due: i64, why| list.iter().find(|s| s.id == id).map(|s| Lost::of(s, due * 1000, why));
    let (mut lost, mut due) = (vec![], vec![]);
    lost.extend(hub.planned.missed(list, hub.around.local).into_iter().filter_map(|(id, at)| of(id, at, "closed")));
    if slept {
        // It would start as the user opens the lid. What they have put in the line themselves stays: they asked for it.
        lost.extend(std::iter::from_fn(|| take_out(app, |one| one.by != By::User)).map(|one| Lost::in_line(one, "asleep")));
    }
    // Those that should have started by now, or that the user does not want any more as they were, are given up. With that
    // the place of one is free again, though it may still wait for its disk.
    for run in lock(&hub.line).comes.values() {
        let why = if run.is_over() { Some("off") } else { in_time(&hub, run.called).err() };
        if let (Some(at), Some(why)) = (run.due, why) {
            lost.extend(run.goes.set(false).ok().and_then(|()| of(run.id, at, why)));
        }
    }
    for call in calls {
        match call {
            Call::Run(id, at) => due.push((at, id)),
            Call::Missed(id, at) => lost.extend(of(id, at, "asleep")),
        }
    }
    // The first minute first, and those of one minute in the order of the list. Each has its place, or knows that it has
    // to wait, before any of them asks a disk for something.
    due.sort();
    let mut runs = vec![];
    for (at, id) in due {
        match comes(&hub, id, now, Some(at)) {
            Ok(run) => runs.push(run),
            Err(why) => lost.extend(of(id, at, why)),
        }
    }
    if lost.is_empty() && runs.is_empty() {
        return;
    }
    let app = app.clone();
    std::thread::spawn(move || {
        lost.into_iter().for_each(|one| one.write_down(&app));
        // Each by itself. A folder can be on a disk that never answers, and neither the board nor another schedule must stand
        // still for it.
        for one in runs {
            let app = app.clone();
            std::thread::spawn(move || run(&app, &one));
        }
    });
}

/// Goes on with a run that `comes` has let in: starts an agent for its schedule, as this is at this moment, or puts it in
/// the line, and writes down what became of it. No lock is held while a disk is asked for something.
fn run<R: Runtime>(app: &AppHandle<R>, mine: &Arc<Coming>) -> Result<(), &'static str> {
    let (hub, id) = (app.state::<Hub>(), mine.id);
    let read = hub.planned.read(id).filter(|(s, _)| mine.due.is_none() || s.on);
    let start = |s: &Schedule| {
        let new = New { tool: s.tool.clone(), folder: s.folder.clone(), account: s.account.clone(), phone: s.phone, first: Some(s.first.clone()) }.certain(&hub)?;
        let began = now_ms();
        let number = match mine.place {
            Ok(()) => open(app, new.clone().into(), 100, 30, None, By::Schedule(id), &|stays| mine.ready(&hub, stays)).map(|_| None)?,
            Err(why) => Some(wait(app, new.clone(), why, Some(mine))?),
        };
        Ok((new, began, number))
    };
    let started = read.as_ref().ok_or("gone").and_then(|(s, over)| {
        let _ = mine.over.set(over.clone());
        start(s)
    });
    // From here on its terminal stands for it, or its place in the line, or nothing does.
    let mut line = lock(&hub.line);
    if let Ok((.., None)) = started {
        line.opened = Some(now_ms());
    }
    if line.comes.get(&id).is_some_and(|one| Arc::ptr_eq(one, mine)) {
        line.comes.remove(&id);
    }
    drop(line);
    let Some((s, _)) = read else { return Err("gone") };
    if !mine.goes() {
        return Err(if mine.is_over() { "off" } else { "late" }); // whoever has given it up has seen to the list
    }
    match started {
        Ok((new, began, number)) => {
            let kind = if number.is_none() { Kind::Started } else { Kind::Queued };
            match number {
                None => has_run(&hub, id, &new, began),
                // The line can have started it by now, and has written that down, or will once this is no longer held.
                Some(number) => hub.planned.with(|kept| {
                    if lock(&hub.line).at(number).is_some() {
                        kept.ran(id, Ran { at: now_ms(), how: How::Queued, why: String::new() });
                    }
                }),
            }
            note(app, kind, s.name, s.tool, s.folder, new.account, "schedule");
            Ok(())
        }
        Err("off") if hub.planned.get(id).is_none() => Err("gone"),
        // The user hears it now, and the list goes on saying what became of the last run.
        Err("updating") if mine.due.is_none() => Err("updating"),
        Err(why) => {
            Lost::of(&s, mine.due.unwrap_or_default() * 1000, why).write_down(app);
            Err(why)
        }
    }
}

/// A terminal has opened for a schedule. So the user can have seen it run, if it still says what it said then: `new` is
/// what was opened, and `began` is when, in milliseconds since 1970.
fn has_run(hub: &Hub, id: u64, new: &New, began: i64) {
    let Some(s) = hub.planned.get(id) else { return };
    let account = s.account.is_none() || s.account == new.account;
    let same = s.tool == new.tool && account && hub.folder(&s.folder).is_ok_and(|folder| folder == Path::new(&new.folder));
    hub.planned.with(|kept| {
        let list = kept.list();
        let Some(now) = list.iter().find(|now| now.id == id) else { return };
        // Its tool can have ended already, without having done anything: see `unsent`.
        if !now.last.as_ref().is_some_and(|ran| ran.how == How::Failed && ran.at >= began) {
            kept.ran(id, Ran { at: now_ms(), how: How::Started, why: String::new() });
        }
        if same && (&now.tool, &now.folder, &now.account) == (&s.tool, &s.folder, &s.account) {
            kept.tried(id);
        }
    });
}

/// The first message of an agent was not sent. A schedule that has opened it has not done what the user wanted then,
/// though its terminal may be there.
pub fn unsent<R: Runtime>(app: &AppHandle<R>, by: By, why: &str) {
    let By::Schedule(id) = by else { return };
    let hub = app.state::<Hub>();
    hub.planned.ran(id, How::Failed, why);
    if let Some(s) = hub.planned.get(id) {
        tell(app, id, &s.name, true);
    }
}

/// A run that has come to nothing becomes a notification: it was for the time when nobody looks. `name`: that of its
/// schedule. `unsent`: its agent was opened, and did not get its first message.
fn tell<R: Runtime>(app: &AppHandle<R>, id: u64, name: &str, unsent: bool) {
    let hub = app.state::<Hub>();
    let wanted = lock(&hub.settings).get().notify != Notify::Off;
    if wanted && !is_in_front(app) {
        let (title, text) = hub.words().not_run(name, unsent);
        (hub.around.notify)(&format!("schedule:{id}"), &title, &text);
    }
}
