//! Agents that the app starts again and again, at times that the user has chosen: what each of them is, in one small JSON
//! file, and the watch that says when one is due.
//!
//! Nothing here reads a clock. Whoever calls gives the time, and what the clock of this computer shows at a time. A
//! minute has the name that it has there: its date and its time. When the clock is set back, a name comes twice, and
//! counts the first time only. When it is set forward, some names do not come at all, and nothing is due at them.

use crate::clock::Local;
use crate::{file, screen, tools};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::io;
use std::path::PathBuf;

/// The minutes of a day.
const DAY: i32 = 24 * 60;
/// No look goes further than these seconds, ahead or back: a week and a day, so each schedule is due in it.
pub const FAR: i64 = 8 * 86_400;
/// More characters than a name has that anyone reads.
const LONGEST_NAME: usize = 60;

/// Two looks at the time that are further apart than this, in seconds: the computer has slept between them.
pub const GAP: i64 = 90;
/// A computer that has just woken up has no network yet, and much to do. For so many seconds it starts nothing.
pub const AWAKE: i64 = 180;
/// What could not start within so many seconds of its minute is missed.
pub const LATE: i64 = 300;

/// The three ways to say when. `at`, `from`: minutes after midnight.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum When {
    Daily { at: u16 },
    /// `days`: bit 0 is Sunday … bit 6 is Saturday.
    Weekly { days: u8, at: u16 },
    Every { hours: u8, from: u16 },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Schedule {
    /// 0 is a new one. It gets its number from `Schedules::put`.
    pub id: u64,
    pub name: String,
    pub tool: String,
    pub folder: String,
    /// The name of an account of that tool. Without one it is the usual account, whichever that is then.
    pub account: Option<String>,
    /// The first message.
    pub first: String,
    /// It is on the maker's own phone app too. The user says so for each schedule: it starts while nobody looks, so the
    /// switch for new agents does not decide it.
    #[serde(default)]
    pub phone: bool,
    pub when: When,
    #[serde(default)]
    pub on: bool,
    /// The user has seen it run with this tool, in this folder and with this account. Before that it cannot be on.
    #[serde(default)]
    pub tried: bool,
    #[serde(default)]
    pub last: Option<Ran>,
}

/// What became of it the last time.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ran {
    /// Milliseconds since 1970. Of a run that was missed it is the minute at which it was due, and not when that was found.
    pub at: i64,
    pub how: How,
    /// The code of what went wrong. The page has the sentence for it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub why: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum How {
    Started,
    /// It waits in the line for new agents.
    Queued,
    /// The computer was asleep, or what it needs did not answer in time.
    Missed,
    Skipped,
    Failed,
}

/// Why it cannot be kept like this, for the page to say beside the field.
pub fn check(s: &Schedule) -> Result<(), &'static str> {
    let minute = |at: u16| i32::from(at) < DAY;
    let when = match s.when {
        When::Daily { at } => minute(at),
        When::Weekly { days, at } => minute(at) && (1..1 << 7).contains(&days),
        When::Every { hours, from } => minute(from) && matches!(hours, 1 | 2 | 3 | 4 | 6 | 8 | 12),
    };
    let tool = s.tool.as_str();
    let length = |text: &str| text.chars().count();
    [
        (!(1..=LONGEST_NAME).contains(&length(s.name.trim())), "badName"),
        (!tools::IS_READ.contains(&tool), "badTool"),
        (s.folder.trim().is_empty(), "badFolder"),
        (!(1..=screen::LONGEST).contains(&length(&screen::clean(&s.first))), "badFirst"),
        (!when, "badWhen"),
        (s.phone && !tools::HAS_PHONE.contains(&tool), "badPhone"),
    ]
    .into_iter()
    .find_map(|(bad, code)| bad.then_some(code))
    .map_or(Ok(()), Err)
}

/// Whether a minute with this name is one of its times.
pub fn due(when: &When, t: Local) -> bool {
    let now = i32::from(t.hour) * 60 + i32::from(t.minute);
    match *when {
        When::Daily { at } => now == i32::from(at),
        When::Weekly { days, at } => now == i32::from(at) && days & (1 << t.weekday) != 0,
        When::Every { hours, from } => hours > 0 && (now - i32::from(from)).rem_euclid(DAY) % (i32::from(hours) * 60) == 0,
    }
}

/// Whether the clock has shown this minute before, as it was set back since. That changes it by half an hour, by one or
/// by two, everywhere on earth.
fn again(minute: i64, t: Local, local: impl Fn(i64) -> Local) -> bool {
    (1..=6).any(|halves| local(minute - halves * 1800) == t)
}

/// The whole minutes after `from`, until `until` and with it.
fn minutes(from: i64, until: i64) -> impl DoubleEndedIterator<Item = i64> {
    (from.div_euclid(60) + 1..=until.div_euclid(60)).map(|minute| minute * 60)
}

/// The next time that really comes after this one, in seconds since 1970, or nothing when it is further away than `FAR`:
/// a time that the clock leaves out can be the only one of a week.
pub fn next_after(when: &When, after: i64, local: impl Fn(i64) -> Local) -> Option<i64> {
    minutes(after, after + FAR).find(|minute| {
        let t = local(*minute);
        due(when, t) && !again(*minute, t, &local)
    })
}

/// Those that are on and were due while the app was not open, each once, with the last minute at which it was. `written`:
/// when the file of the schedules was last written, and `now`: when the app was opened, both in seconds since 1970. Each run
/// and each change writes that file, also a run that was skipped or missed. So no app that was open has seen a minute that is
/// later than that. It goes no further back than `FAR`.
pub fn due_while_closed(schedules: &[Schedule], written: i64, now: i64, local: impl Fn(i64) -> Local) -> Vec<(u64, i64)> {
    let last = |when: &When| {
        minutes(written.max(now - FAR), now).rev().find(|minute| {
            let t = local(*minute);
            due(when, t) && !again(*minute, t, &local)
        })
    };
    schedules.iter().filter(|s| s.on).filter_map(|s| Some((s.id, last(&s.when)?))).collect()
}

pub struct Schedules {
    file: PathBuf,
    list: Vec<Schedule>,
    /// What the file has is in `list`. Until then it is not written, as that would take away what is in it.
    known: bool,
    /// The last number given. None is given twice while the app runs: a terminal can know the schedule that opened it.
    last: u64,
}

impl Schedules {
    /// A missing or damaged file is an empty list, and stays as it is until something is put in. One that this version
    /// cannot read is left out by itself.
    pub fn open(file: PathBuf) -> Self {
        let mut all = Schedules { file, list: vec![], known: false, last: 0 };
        all.look_again();
        all
    }

    /// Reads the file when it could not be read before: nothing that the user has set up may stay away for good because
    /// another program held the file for a moment. Does nothing when what is in it is known.
    pub fn look_again(&mut self) {
        if self.known {
            return;
        }
        let Ok(bytes) = file::read(&self.file) else { return };
        let saved: Vec<Value> = serde_json::from_slice(&bytes).unwrap_or_default();
        for mut s in saved.into_iter().filter_map(|one| serde_json::from_value::<Schedule>(one).ok()) {
            if s.id > 0 && check(&s).is_ok() && self.at(s.id).is_none() {
                s.on &= s.tried;
                // The line for new agents ends with the app.
                if let Some(ran) = s.last.as_mut().filter(|ran| ran.how == How::Queued) {
                    (ran.how, ran.why) = (How::Skipped, "closed".into());
                }
                self.last = self.last.max(s.id);
                self.list.push(s);
            }
        }
        self.known = true;
    }

    /// Whether there is certainly none, so that nothing can be due.
    pub fn is_empty(&self) -> bool {
        self.known && self.list.is_empty()
    }

    fn at(&mut self, id: u64) -> Option<&mut Schedule> {
        self.list.iter_mut().find(|one| one.id == id)
    }

    /// The new list, or the old one when it cannot be written: what comes back with the next start of the app must not
    /// be something else than the user has seen.
    fn keep(&mut self, list: Vec<Schedule>) -> Result<(), &'static str> {
        self.write(&list).map_err(|_| "failed")?;
        self.list = list;
        Ok(())
    }

    fn write(&self, list: &[Schedule]) -> io::Result<()> {
        file::write(&self.file, &serde_json::to_vec(list)?)
    }

    pub fn list(&self) -> Vec<Schedule> {
        self.list.clone()
    }

    /// Takes a new one, or another version of one that is there. What it has done, and whether it was tried, only the
    /// app itself can say. Another tool, folder or account is another agent, that nobody has seen run: it is off until
    /// they have.
    pub fn put(&mut self, s: Schedule) -> Result<Schedule, &'static str> {
        check(&s)?;
        self.look_again();
        if !self.known {
            return Err("schedulesUnread");
        }
        let mut s = Schedule { name: s.name.trim().into(), folder: s.folder.trim().into(), tried: false, last: None, ..s };
        let mut list = self.list.clone();
        let old = list.iter_mut().find(|one| one.id == s.id);
        if s.on && !old.as_ref().is_some_and(|old| old.tried) {
            return Err(if s.id == 0 || old.is_some() { "tryFirst" } else { "gone" });
        }
        match old {
            Some(old) => {
                s.tried = old.tried && (&old.tool, &old.folder, &old.account) == (&s.tool, &s.folder, &s.account);
                (s.on, s.last) = (s.on && s.tried, old.last.take());
                *old = s.clone();
            }
            None if s.id == 0 => {
                s.id = self.last + 1;
                list.push(s.clone());
            }
            None => return Err("gone"),
        }
        self.keep(list)?;
        self.last = self.last.max(s.id);
        Ok(s)
    }

    /// It is an error when that cannot be written: the schedule would be there again after a restart, and run.
    pub fn remove(&mut self, id: u64) -> Result<(), &'static str> {
        self.look_again();
        if !self.known {
            return Err("schedulesUnread");
        }
        let mut list = self.list.clone();
        list.retain(|one| one.id != id);
        if list.len() == self.list.len() { Ok(()) } else { self.keep(list) }
    }

    /// What became of it now.
    pub fn ran(&mut self, id: u64, ran: Ran) {
        self.note(id, |one| one.last = Some(ran));
    }

    /// The user has seen it run.
    pub fn tried(&mut self, id: u64) {
        self.note(id, |one| one.tried = true);
    }

    /// What has happened is so, whether it can be written or not: then it is known until the app ends.
    fn note(&mut self, id: u64, note: impl FnOnce(&mut Schedule)) {
        if let Some(one) = self.at(id) {
            note(one);
            let _ = self.write(&self.list);
        }
    }
}

/// Each with the minute at which it was due, in seconds since 1970.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Call {
    Run(u64, i64),
    Missed(u64, i64),
}

/// One that was due while the computer had only just woken up.
struct Waits {
    id: u64,
    /// The minute at which it was due, by its name and by the time.
    name: Local,
    at: i64,
}

/// Looks at the time again and again, and says which of the schedules are due.
pub struct Watch {
    /// The last look.
    last: i64,
    /// Since when the computer is awake, or the app is open.
    awake: i64,
    waits: Vec<Waits>,
    /// The minutes that each has had, the newest last. The clock can show one of them again: after it was set back, or
    /// in another place on earth.
    had: Vec<(u64, Local)>,
}

/// So many minutes are kept of each. One that runs every hour has as many in a day and some hours, and no clock is set
/// back by more unless its date was wrong.
const HAD: usize = 30;

impl Watch {
    pub fn new(now: i64) -> Self {
        Watch { last: now, awake: now, waits: vec![], had: vec![] }
    }

    /// Whether the computer has slept since the last look.
    pub fn has_slept(&self, now: i64) -> bool {
        now - self.last > GAP
    }

    /// Since when the computer is awake, or the app is open, as the last look has found it.
    pub fn awake(&self) -> i64 {
        self.awake
    }

    /// Whom to run now, and who has missed a run. `now`: seconds since 1970. A sleep that was longer than `FAR` is
    /// looked at from its end as far as that and no further: each schedule is due in that time, and only once is said
    /// of each that it has missed something.
    pub fn look(&mut self, now: i64, schedules: &[Schedule], local: impl Fn(i64) -> Local) -> Vec<Call> {
        let slept = self.has_slept(now);
        let last = std::mem::replace(&mut self.last, now);
        if now < last {
            // The clock was set back. What was so many seconds ago still is.
            self.awake += now - last;
            self.waits.iter_mut().for_each(|one| one.at += now - last);
            return vec![];
        }
        if slept {
            self.awake = now;
        }
        let (mut left, mut found): (Vec<_>, _) = (schedules.iter().filter(|s| s.on).collect(), vec![]);
        for at in minutes(last.max(now - FAR), now).rev() {
            if left.is_empty() {
                break;
            }
            let name = local(at);
            left.retain(|s| {
                let is_new = due(&s.when, name) && !self.had.contains(&(s.id, name)) && !again(at, name, &local);
                if is_new {
                    found.push(Waits { id: s.id, name, at });
                }
                !is_new
            });
        }
        for one in &found {
            self.has_had(one);
        }
        let mut calls = vec![];
        if slept {
            self.waits.retain(|one| !found.iter().any(|new| new.id == one.id)); // that one is older, and is said with it
            calls.extend(found.iter().map(|one| Call::Missed(one.id, one.at)));
        } else {
            self.waits.append(&mut found);
        }
        self.waits.retain(|one| {
            // As it is now: the user can have changed it, or switched it off.
            let still = schedules.iter().any(|s| s.id == one.id && s.on && due(&s.when, one.name));
            let call = match now - one.at {
                _ if !still => return false,
                late if late > LATE => Call::Missed(one.id, one.at),
                _ if now - self.awake >= AWAKE => Call::Run(one.id, one.at),
                _ => return true,
            };
            calls.push(call);
            false
        });
        calls
    }

    fn has_had(&mut self, Waits { id, name, .. }: &Waits) {
        self.had.push((*id, *name));
        if self.had.iter().filter(|(one, _)| one == id).count() > HAD {
            let oldest = self.had.iter().position(|(one, _)| one == id);
            oldest.map(|oldest| self.had.remove(oldest));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::{ANTIGRAVITY, CLAUDE, CODEX};
    use serde_json::json;
    use std::fs;
    use time::OffsetDateTime;
    use How::*;
    use When::*;

    /// 2026-12-28 00:00 in London, a Monday.
    const MONDAY: i64 = 1_798_416_000;
    const HOUR: i64 = 3600;
    /// The nights on which the clocks of London were set in 2026, at 01:00 of its winter time: to 02:00, and back to 01:00.
    const SPRING: i64 = 1_774_746_000;
    const AUTUMN: i64 = 1_792_890_000;

    /// What a clock shows that is so many seconds ahead of the one in London.
    fn ahead(secs: i64, by: i64) -> Local {
        let t = OffsetDateTime::from_unix_timestamp(secs + by).unwrap();
        Local { year: t.year(), month: t.month().into(), day: t.day(), hour: t.hour(), minute: t.minute(), weekday: t.weekday().number_days_from_sunday() }
    }

    /// In Hong Kong.
    fn here(secs: i64) -> Local {
        ahead(secs, 8 * HOUR)
    }

    /// With an hour that is missing, and one that comes twice.
    fn london(secs: i64) -> Local {
        ahead(secs, if (SPRING..AUTUMN).contains(&secs) { HOUR } else { 0 })
    }

    /// The time at which the clock in Hong Kong shows this, so many days after that Monday.
    fn on(day: i64, h: i64, m: i64) -> i64 {
        MONDAY + day * 86_400 + (h - 8) * HOUR + m * 60
    }

    fn at(h: u16, m: u16) -> u16 {
        h * 60 + m
    }

    fn with(when: When) -> Schedule {
        Schedule { id: 0, name: "Read the news".into(), tool: CLAUDE.into(), folder: "/w/shop".into(), account: None, first: "go on".into(), phone: false, when, on: false, tried: false, last: None }
    }

    fn running(id: u64, when: When) -> Schedule {
        Schedule { id, on: true, tried: true, ..with(when) }
    }

    #[test]
    fn it_is_due_at_the_minutes_that_the_user_chose() {
        let t = |weekday, hour, minute| Local { year: 2026, month: 12, day: 28, hour, minute, weekday }; // the day number is not checked by these
        assert!(due(&Daily { at: at(9, 0) }, t(1, 9, 0)));
        assert!(!due(&Daily { at: at(9, 0) }, t(1, 9, 1)));
        assert!(due(&Weekly { days: 0b0111110, at: at(8, 30) }, t(5, 8, 30)));
        assert!(!due(&Weekly { days: 0b0111110, at: at(8, 30) }, t(0, 8, 30)));
        for (day, days) in (0..7).zip([1, 2, 4, 8, 16, 32, 64]) {
            assert_eq!((0..7).filter(|weekday| due(&Weekly { days, at: 0 }, t(*weekday, 0, 0))).collect::<Vec<u8>>(), [day]);
        }
        for (h, yes) in [(3, true), (9, true), (15, true), (21, true), (12, false)] {
            assert_eq!(due(&Every { hours: 6, from: at(9, 0) }, t(2, h, 0)), yes);
        }
        for hours in [1, 2, 3, 4, 6, 8, 12] {
            let all: Vec<u16> = (0..24 * 60).filter(|m| due(&Every { hours, from: at(22, 45) }, t(2, (m / 60) as u8, (m % 60) as u8))).collect();
            assert_eq!(all.len(), 24 / usize::from(hours), "every day at the same times");
            assert!(all.contains(&at(22, 45)) && all.iter().all(|m| m % 60 == 45), "{all:?}");
        }
    }

    #[test]
    fn what_cannot_be_kept_has_a_code_for_each_field() {
        for bad in [Daily { at: 1440 }, Weekly { days: 0, at: 0 }, Weekly { days: 128, at: 0 }, Weekly { days: 1, at: 1440 }, Every { hours: 5, from: 0 }, Every { hours: 0, from: 0 }, Every { hours: 24, from: 0 }, Every { hours: 6, from: 1440 }] {
            assert_eq!(check(&with(bad)), Err("badWhen"), "{bad:?}");
        }
        for good in [Daily { at: 0 }, Daily { at: 1439 }, Weekly { days: 1, at: 0 }, Weekly { days: 127, at: 1439 }, Every { hours: 1, from: 1439 }, Every { hours: 12, from: 0 }] {
            assert_eq!(check(&with(good)), Ok(()), "{good:?}");
        }
        let good = with(Daily { at: 0 });
        let named = |name: &str| check(&Schedule { name: name.into(), ..good.clone() });
        assert_eq!([named(""), named(" \t"), named(&"新".repeat(61))], [Err("badName"); 3]);
        assert_eq!([named("x"), named(&"新".repeat(60)), named(&format!(" {} ", "x".repeat(60)))], [Ok(()); 3]);
        let by = |tool: &str, phone| check(&Schedule { tool: tool.into(), phone, ..good.clone() });
        assert_eq!([by("gemini", false), by("terminal", false), by("", false)], [Err("badTool"); 3]);
        assert_eq!([by(CLAUDE, false), by(CODEX, false), by(ANTIGRAVITY, false), by(CLAUDE, true), by(ANTIGRAVITY, true)], [Ok(()); 5]);
        assert_eq!(by(CODEX, true), Err("badPhone"));
        let folder = |folder: &str| check(&Schedule { folder: folder.into(), ..good.clone() });
        assert_eq!([folder(""), folder("  "), folder("~/shop")], [Err("badFolder"), Err("badFolder"), Ok(())]);
        let first = |first: String| check(&Schedule { first, ..good.clone() });
        assert_eq!([first(String::new()), first(" \n\u{1b}\n".into()), first("字".repeat(screen::LONGEST + 1))], [Err("badFirst"); 3]);
        assert_eq!([first("字".repeat(screen::LONGEST)), first(format!("go on{}", "\n".repeat(screen::LONGEST)))], [Ok(()); 2]);
    }

    #[test]
    fn the_next_time_is_the_first_whole_minute_after_this_one() {
        let next = |when, after| next_after(&when, after, here);
        let nine = Daily { at: at(9, 0) };
        assert_eq!(next(nine, on(0, 10, 0)), Some(on(1, 9, 0)), "that of today is over");
        assert_eq!([next(nine, on(0, 8, 59)), next(nine, on(0, 9, 0) - 1), next(nine, on(0, 9, 0))], [Some(on(0, 9, 0)), Some(on(0, 9, 0)), Some(on(1, 9, 0))]);
        let monday = Weekly { days: 0b10, at: at(9, 0) };
        assert_eq!([next(monday, on(0, 8, 0)), next(monday, on(0, 9, 0)), next(monday, on(1, 0, 0))], [Some(on(0, 9, 0)), Some(on(7, 9, 0)), Some(on(7, 9, 0))]);
        let six = Every { hours: 6, from: at(9, 0) };
        assert_eq!([next(six, on(0, 2, 59)), next(six, on(0, 3, 0)), next(six, on(0, 21, 30))], [Some(on(0, 3, 0)), Some(on(0, 9, 0)), Some(on(1, 3, 0))]);
        assert_eq!(next(Weekly { days: 0, at: 0 }, on(0, 0, 0)), None, "and it does not look for ever");
    }

    #[test]
    fn the_next_time_is_one_that_comes() {
        let half_past_one = Daily { at: at(1, 30) };
        let next = |when: When, after| next_after(&when, after, london);
        // On that Sunday there is no 01:30, and the one after it comes 23 hours after the clock was set.
        assert_eq!(next(half_past_one, SPRING - 1800), Some(SPRING + 23 * HOUR + 1800));
        // In autumn it is there twice, and only the first one is meant.
        assert_eq!(next(half_past_one, AUTUMN - HOUR), Some(AUTUMN - 1800));
        assert_eq!(next(half_past_one, AUTUMN - 1800), Some(AUTUMN + 24 * HOUR + 1800));
        assert_eq!(next(half_past_one, AUTUMN), Some(AUTUMN + 24 * HOUR + 1800));
        // The one time of a week can be missing. The next one is further away than any look goes.
        let sunday = Weekly { days: 1, at: at(1, 30) };
        assert_eq!(next(sunday, SPRING - 2 * 86_400), None);
        assert_eq!(next(sunday, SPRING - 2 * 86_400 + FAR), Some(SPRING + 7 * 86_400 - 1800), "so whoever wants it asks from there");
        // Hours are those of the clock: with every one of them the missing one is left out, and the second one is not run.
        let mut times = vec![AUTUMN - 2 * HOUR];
        for _ in 0..3 {
            times.push(next(Every { hours: 1, from: 0 }, *times.last().unwrap()).unwrap());
        }
        assert_eq!(times, [-2, -1, 1, 2].map(|hours| AUTUMN + hours * HOUR));
        assert_eq!(next(Every { hours: 1, from: 0 }, SPRING - HOUR), Some(SPRING), "02:00, as there is no 01:00");
    }

    #[test]
    fn what_was_due_while_the_app_was_not_open_is_said_once() {
        let nine = Daily { at: at(9, 0) };
        let off = Schedule { on: false, ..running(3, nine) };
        let all = [running(1, nine), running(2, Every { hours: 1, from: at(0, 30) }), off];
        let due = |written, now| due_while_closed(&all, written, now, here);
        assert_eq!(due(on(0, 8, 45), on(0, 9, 10)), [(1, on(0, 9, 0))], "over one minute at which one was due");
        assert_eq!(due(on(0, 8, 45), on(3, 12, 0)), [(1, on(3, 9, 0)), (2, on(3, 11, 30))], "over several: only the last one of each");
        assert_eq!(due(on(0, 9, 0) + 2, on(0, 9, 29)), [], "that of nine has run, and has written the file");
        assert_eq!(due(on(0, 8, 45), on(0, 9, 0) + 10), [(1, on(0, 9, 0))], "a watch that begins now does not see this minute any more");
        assert_eq!(due(on(0, 8, 45), on(0, 9, 0) - 1), []);
        assert_eq!(due(on(1, 0, 0), on(0, 10, 0)), [], "the clock was set back");
        assert_eq!(due(on(-400, 0, 0), on(0, 10, 0)), [(1, on(0, 9, 0)), (2, on(0, 9, 30))], "for more than a year");
        // The second 01:30 of that night is none.
        let half_past_one = [running(1, Daily { at: at(1, 30) })];
        assert_eq!(due_while_closed(&half_past_one, AUTUMN - HOUR, AUTUMN + HOUR, london), [(1, AUTUMN - 1800)]);
        assert_eq!(due_while_closed(&half_past_one, AUTUMN - 1800, AUTUMN + HOUR, london), []);
    }

    fn there(dir: &tempfile::TempDir) -> PathBuf {
        dir.path().join("data/schedules.json")
    }

    #[test]
    fn a_new_one_gets_the_next_number_and_is_there_again_after_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let mut kept = Schedules::open(there(&dir));
        assert_eq!(kept.list(), []);
        let one = kept.put(Schedule { name: " <b>新聞</b> ".into(), folder: " C:\\w\\shop ".into(), account: Some("work".into()), first: "one\ntwo".into(), phone: true, ..with(Weekly { days: 5, at: 61 }) }).unwrap();
        assert_eq!((one.id, one.name.as_str(), one.folder.as_str()), (1, "<b>新聞</b>", "C:\\w\\shop"));
        let two = kept.put(with(Every { hours: 6, from: 9 })).unwrap();
        let ran = Ran { at: 5, how: Failed, why: "noFolder".into() };
        kept.ran(1, ran.clone());
        kept.tried(2);
        kept.ran(9, ran.clone()); // nobody has that number
        let all = [Schedule { last: Some(ran), ..one }, Schedule { id: 2, tried: true, ..two }];
        assert_eq!(kept.list(), all);
        assert_eq!(Schedules::open(there(&dir)).list(), all);
        let written: Value = serde_json::from_slice(&fs::read(there(&dir)).unwrap()).unwrap();
        assert_eq!(written, json!([
            { "id": 1, "name": "<b>新聞</b>", "tool": "claude", "folder": "C:\\w\\shop", "account": "work", "first": "one\ntwo", "phone": true, "when": { "kind": "weekly", "days": 5, "at": 61 }, "on": false, "tried": false, "last": { "at": 5, "how": "failed", "why": "noFolder" } },
            { "id": 2, "name": "Read the news", "tool": "claude", "folder": "/w/shop", "account": null, "first": "go on", "phone": false, "when": { "kind": "every", "hours": 6, "from": 9 }, "on": false, "tried": true, "last": null },
        ]));
    }

    #[test]
    fn it_can_be_on_only_after_it_was_tried_with_what_it_has_now() {
        let dir = tempfile::tempdir().unwrap();
        let mut kept = Schedules::open(there(&dir));
        let new = with(Daily { at: 540 });
        assert_eq!(kept.put(Schedule { on: true, ..new.clone() }), Err("tryFirst"));
        assert_eq!(kept.put(Schedule { on: true, tried: true, ..new.clone() }), Err("tryFirst"), "only a run says that it was tried");
        assert_eq!(kept.list(), []);
        let one = kept.put(new).unwrap();
        assert_eq!(kept.put(Schedule { on: true, tried: true, ..one.clone() }), Err("tryFirst"));
        kept.tried(1);
        let on = kept.put(Schedule { on: true, ..one.clone() }).unwrap();
        assert!(on.on && on.tried);
        let ran = Ran { at: 7, how: Started, why: String::new() };
        kept.ran(1, ran.clone());
        // What else it has can be changed, and what is not the user's to say is kept.
        let other = kept.put(Schedule { name: "Other".into(), first: "and on".into(), phone: true, when: Every { hours: 1, from: 0 }, tried: false, last: None, ..on.clone() }).unwrap();
        assert_eq!((other.on, other.tried, &other.last), (true, true, &Some(ran)));
        let changes: [fn(&mut Schedule); 3] = [|s| s.tool = ANTIGRAVITY.into(), |s| s.folder = "/w/other".into(), |s| s.account = Some("work".into())];
        for change in changes {
            let mut next = kept.list()[0].clone();
            change(&mut next);
            let next = kept.put(next).unwrap();
            assert!(!next.on && !next.tried, "nobody has seen what it does now");
            assert_eq!(kept.list()[0], next);
            assert_eq!(kept.put(Schedule { on: true, ..next.clone() }), Err("tryFirst"));
            kept.tried(1);
            assert!(kept.put(Schedule { on: true, ..next }).unwrap().on);
        }
        assert_eq!(kept.put(Schedule { id: 4, ..one }), Err("gone"));
        assert_eq!(kept.put(Schedule { name: String::new(), ..kept.list()[0].clone() }), Err("badName"));
    }

    /// A terminal that the old one has opened must not belong to a new one.
    #[test]
    fn no_number_is_given_twice() {
        let dir = tempfile::tempdir().unwrap();
        let mut kept = Schedules::open(there(&dir));
        let new = with(Daily { at: 540 });
        let mut ids: Vec<u64> = (0..2).map(|_| kept.put(new.clone()).unwrap().id).collect();
        kept.remove(2).unwrap();
        kept.remove(2).unwrap();
        ids.push(kept.put(new.clone()).unwrap().id);
        assert_eq!((ids, kept.list().iter().map(|s| s.id).collect()), (vec![1, 2, 3], vec![1, 3]));
        assert_eq!(Schedules::open(there(&dir)).put(new).unwrap().id, 4);
    }

    /// The line for new agents is gone when the app has ended.
    #[test]
    fn nobody_waits_in_line_after_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let mut kept = Schedules::open(there(&dir));
        kept.put(with(Daily { at: 0 })).unwrap();
        kept.ran(1, Ran { at: 5, how: Queued, why: String::new() });
        assert_eq!(Schedules::open(there(&dir)).list()[0].last, Some(Ran { at: 5, how: Skipped, why: "closed".into() }));
    }

    #[test]
    fn a_damaged_file_stays_as_it_is_until_something_is_put_in() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("schedules.json");
        for damaged in ["{half", "", "{\"id\":1}", "null"] {
            fs::write(&path, damaged).unwrap();
            let mut kept = Schedules::open(path.clone());
            assert_eq!(kept.list(), [], "{damaged:?}");
            kept.ran(1, Ran { at: 1, how: Started, why: String::new() });
            kept.tried(1);
            kept.remove(1).unwrap();
            assert_eq!(fs::read_to_string(&path).unwrap(), damaged, "nothing of that has changed anything");
            let one = kept.put(with(Daily { at: 0 })).unwrap();
            assert_eq!(Schedules::open(path.clone()).list(), [one], "{damaged:?}");
        }
    }

    /// As a newer version writes it, or a hand that has made a mistake. Nothing of that may start an agent.
    #[test]
    fn only_what_could_be_put_in_is_read() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("schedules.json");
        let one = |id: u64, key: &str, value: Value| {
            let mut one = json!(running(id, Daily { at: 0 }));
            one[key] = value;
            one
        };
        let mut old = one(3, "more", json!(true));
        old.as_object_mut().unwrap().remove("phone");
        fs::write(&path, json!([one(1, "when", json!({ "kind": "monthly", "day": 1 })), one(2, "when", json!({ "kind": "every", "hours": 0, "from": 5000 })), old, 7, one(4, "tried", json!(false)), one(3, "name", json!("again")), one(0, "name", json!("none"))]).to_string()).unwrap();
        let kept = Schedules::open(path);
        assert_eq!(kept.list(), [running(3, Daily { at: 0 }), Schedule { on: false, tried: false, ..running(4, Daily { at: 0 }) }], "without the key it is not on the phone");
    }

    /// Another program can hold it for a moment, and no schedule must be lost for that.
    #[test]
    fn a_file_that_cannot_be_read_now_is_not_an_empty_one() {
        let dir = tempfile::tempdir().unwrap();
        let path = there(&dir);
        let new = with(Daily { at: 0 });
        let one = Schedules::open(path.clone()).put(new.clone()).unwrap();
        let written = fs::read_to_string(&path).unwrap();
        let again = crate::file::held(&path);
        let mut kept = Schedules::open(path.clone());
        assert_eq!(kept.put(new.clone()), Err("schedulesUnread"), "nobody can say what would be lost");
        assert_eq!(kept.remove(1), Err("schedulesUnread"));
        kept.look_again();
        assert_eq!((kept.list(), kept.is_empty()), (vec![], false));
        again();
        assert_eq!(fs::read_to_string(&path).unwrap(), written);
        kept.look_again();
        assert_eq!((kept.list(), kept.is_empty()), (vec![one], false));
        assert_eq!(kept.put(new).unwrap().id, 2);
    }

    #[test]
    fn what_cannot_be_written_has_not_changed() {
        let dir = tempfile::tempdir().unwrap();
        let mut kept = Schedules::open(there(&dir));
        assert!(kept.is_empty());
        let one = kept.put(with(Daily { at: 0 })).unwrap();
        let draft = there(&dir).with_extension("json.new");
        fs::create_dir(&draft).unwrap(); // in the way of the next draft
        assert_eq!(kept.put(Schedule { name: "Other".into(), ..one.clone() }), Err("failed"));
        assert_eq!(kept.put(with(Daily { at: 0 })), Err("failed"));
        assert_eq!(kept.remove(1), Err("failed"), "it would be back after a restart, and run");
        assert_eq!(kept.list(), [one]);
        // What it has done is known all the same, until the app ends.
        let ran = Ran { at: 1, how: Started, why: String::new() };
        kept.ran(1, ran.clone());
        assert_eq!(kept.list()[0].last, Some(ran));
    }

    /// Looks every 20 seconds from the first time to the second one, and says what each call was and when, in seconds
    /// after `from`.
    fn looks(watch: &mut Watch, from: i64, until: i64, schedules: &[Schedule], local: fn(i64) -> Local) -> Vec<(i64, Call)> {
        (from..=until).step_by(20).flat_map(|now| watch.look(now, schedules, local).into_iter().map(move |call| (now - from, call))).collect()
    }

    #[test]
    fn it_runs_once_at_its_minute() {
        let nine = [running(7, Daily { at: at(9, 0) })];
        for early in 0..20 {
            let start = on(0, 8, 50) + early;
            let mut watch = Watch::new(start);
            let calls = looks(&mut watch, start, on(0, 9, 30), &nine, here);
            assert!(matches!(calls[..], [(after, Call::Run(7, due))] if due == on(0, 9, 0) && (0..20).contains(&(start + after - due))), "{early}: {calls:?}");
        }
        let start = on(0, 8, 50);
        let mut watch = Watch::new(start);
        assert_eq!(looks(&mut watch, start, on(3, 0, 0), &nine, here).len(), 3, "and so every day");
        let both = [running(1, Every { hours: 1, from: 0 }), running(2, Daily { at: at(9, 0) }), Schedule { on: false, ..running(3, Daily { at: at(9, 0) }) }];
        assert_eq!(looks(&mut Watch::new(start), start, on(0, 9, 10), &both, here), [1, 2].map(|id| (600, Call::Run(id, on(0, 9, 0)))));
        // Two looks at the same second, and two in the same minute.
        let mut watch = Watch::new(on(0, 8, 58) - 120);
        looks(&mut watch, on(0, 8, 58) - 120, on(0, 8, 59) + 40, &nine, here);
        let calls: Vec<_> = [0, 0, 5, 59].map(|after| watch.look(on(0, 9, 0) + after, &nine, here)).concat();
        assert_eq!(calls, [Call::Run(7, on(0, 9, 0))]);
    }

    #[test]
    fn what_the_computer_has_slept_through_is_missed_and_never_run() {
        let all = [running(1, Daily { at: at(9, 0) }), running(2, Daily { at: at(9, 10) }), Schedule { on: false, ..running(3, Daily { at: at(9, 0) }) }, running(4, Daily { at: at(9, 15) })];
        let start = on(0, 8, 50);
        let mut watch = Watch::new(start);
        assert_eq!(looks(&mut watch, start, on(0, 8, 59), &all, here), []);
        assert_eq!((watch.has_slept(on(0, 9, 9)), watch.awake()), (true, start));
        assert_eq!(watch.look(on(0, 9, 9), &all, here), [Call::Missed(1, on(0, 9, 0))], "ten minutes later, and it says when it was due");
        assert_eq!((watch.has_slept(on(0, 9, 9)), watch.awake()), (false, on(0, 9, 9)));
        let calls = [(180, Call::Run(2, on(0, 9, 10))), (360, Call::Run(4, on(0, 9, 15)))];
        assert_eq!(looks(&mut watch, on(0, 9, 9), on(0, 9, 30), &all, here), calls, "it has been awake for long enough only then");
        // The edge: 90 seconds are no sleep yet.
        let due = on(0, 9, 0);
        for (gap, slept, call) in [(GAP, false, Call::Run(1, due)), (GAP + 1, true, Call::Missed(1, due))] {
            let mut watch = Watch::new(on(0, 8, 50));
            looks(&mut watch, on(0, 8, 50), on(0, 8, 59), &all, here);
            assert_eq!(watch.has_slept(on(0, 8, 59) + gap), slept);
            assert_eq!(watch.look(on(0, 8, 59) + gap, &all, here), [call], "{gap}");
        }
    }

    #[test]
    fn a_computer_that_has_just_woken_up_waits_before_it_starts_anything() {
        let nine = [running(1, Daily { at: at(9, 0) })];
        // It wakes up at 08:59.
        let mut watch = Watch::new(on(0, 7, 0));
        assert_eq!(watch.look(on(0, 8, 59), &nine, here), []);
        assert_eq!(watch.look(on(0, 9, 0), &nine, here), [], "it is due 60 seconds after waking");
        assert_eq!(watch.look(on(0, 9, 1), &nine, here), []);
        assert_eq!(watch.look(on(0, 8, 59) + AWAKE - 1, &nine, here), []);
        assert_eq!(watch.look(on(0, 8, 59) + AWAKE, &nine, here), [Call::Run(1, on(0, 9, 0))]);
        assert_eq!(looks(&mut watch, on(0, 9, 2), on(0, 9, 30), &nine, here), [], "once");
        // The app has just been opened: the same.
        let mut watch = Watch::new(on(0, 8, 59));
        assert_eq!(looks(&mut watch, on(0, 8, 59), on(0, 9, 30), &nine, here), [(AWAKE, Call::Run(1, on(0, 9, 0)))]);
    }

    /// It is due, and then the computer sleeps again for a moment, so it is awake for long enough only later.
    #[test]
    fn what_would_start_too_late_is_missed() {
        let due = on(0, 9, 0);
        for (awake, calls) in [(LATE, [Call::Run(1, due)]), (LATE + 1, [Call::Missed(1, due)])] {
            let nine = [running(1, Daily { at: at(9, 0) })];
            let mut watch = Watch::new(on(0, 8, 59) + 50);
            assert_eq!(watch.look(on(0, 9, 0), &nine, here), []);
            assert_eq!(watch.look(on(0, 9, 0) + awake - AWAKE, &nine, here), [], "it has slept, and is awake since now");
            assert_eq!(watch.look(on(0, 9, 0) + awake - 90, &nine, here), []);
            assert_eq!(watch.look(on(0, 9, 0) + awake, &nine, here), calls, "{awake} seconds after its minute");
            assert_eq!(looks(&mut watch, on(0, 9, 5) + 1, on(0, 9, 30), &nine, here), []);
        }
    }

    #[test]
    fn what_the_user_changes_while_it_waits_counts() {
        let nine = [running(1, Daily { at: at(9, 0) })];
        let changes = [vec![], vec![Schedule { on: false, ..nine[0].clone() }], vec![running(1, Daily { at: at(9, 30) })]];
        for now in changes {
            let mut watch = Watch::new(on(0, 8, 59));
            assert_eq!(watch.look(on(0, 9, 0), &nine, here), []);
            assert_eq!(looks(&mut watch, on(0, 9, 0) + 20, on(0, 9, 20), &now, here), [], "{now:?}");
        }
    }

    /// A week, and each one says so once. However long it was, the look goes back 8 days and no further.
    #[test]
    fn a_long_sleep_gives_one_missed_run_each() {
        let all = [running(1, Every { hours: 1, from: 0 }), running(2, Weekly { days: 1, at: 5 }), running(3, Daily { at: at(9, 0) })];
        for days in [7, 8, 9, 5_000] {
            let asked = std::cell::Cell::new(0);
            let mut watch = Watch::new(on(0, 12, 0));
            let mut calls = watch.look(on(days, 12, 0), &all, |secs| { asked.set(asked.get() + 1); here(secs) });
            calls.sort_by_key(|call| format!("{call:?}"));
            let sunday = days - (days + 1) % 7;
            assert_eq!(calls, [Call::Missed(1, on(days, 12, 0)), Call::Missed(2, on(sunday, 0, 5)), Call::Missed(3, on(days, 9, 0))], "{days} days: the last time of each");
            assert!(asked.get() < 8 * 24 * 60 + 100, "{} times", asked.get());
            assert_eq!(looks(&mut watch, on(days, 12, 0), on(days, 12, 50), &all, here), []);
        }
        // One of it can be due while it waits for the computer to be awake, and another one in a sleep right after it.
        let mut watch = Watch::new(on(0, 8, 59));
        assert_eq!(watch.look(on(0, 9, 0), &all[..1], here), []);
        assert_eq!(watch.look(on(0, 10, 30), &all[..1], here), [Call::Missed(1, on(0, 10, 0))]);
        // And one that is late by the end of a sleep without another time of its own.
        let mut watch = Watch::new(on(0, 8, 59));
        assert_eq!(watch.look(on(0, 9, 0), &all[2..], here), []);
        assert_eq!(watch.look(on(0, 10, 30), &all[2..], here), [Call::Missed(3, on(0, 9, 0))]);
    }

    #[test]
    fn a_time_that_comes_twice_runs_the_first_time() {
        let all = [running(1, Daily { at: at(1, 30) }), running(2, Every { hours: 1, from: 0 })];
        let start = AUTUMN - 80 * 60; // 00:40
        let calls = looks(&mut Watch::new(start), start, AUTUMN + 2 * HOUR + 60, &all, london);
        let runs = [(1200, 2), (3000, 1), (80 * 60 + HOUR, 2), (80 * 60 + 2 * HOUR, 2)];
        assert_eq!(calls, runs.map(|(after, id)| (after, Call::Run(id, start + after))), "at 01:00, 01:30, 02:00 and 03:00");
        // Whoever opens the app between the two was not there for the first one.
        let start = AUTUMN + 60;
        assert_eq!(looks(&mut Watch::new(start), start, AUTUMN + 59 * 60, &all, london), []);
        // Nor is the second one missed.
        assert_eq!(Watch::new(start).look(AUTUMN + 59 * 60, &all, london), []);
    }

    #[test]
    fn a_time_that_does_not_come_is_neither_run_nor_missed() {
        let half_past_one = [running(1, Daily { at: at(1, 30) })];
        let start = SPRING - HOUR;
        assert_eq!(looks(&mut Watch::new(start), start, SPRING + 2 * HOUR, &half_past_one, london), []);
        assert_eq!(Watch::new(start).look(SPRING + 2 * HOUR, &half_past_one, london), []);
    }

    #[test]
    fn a_clock_that_was_set_back_calls_nobody() {
        let nine = [running(1, Daily { at: at(9, 0) }), running(2, Daily { at: at(8, 30) })];
        let start = on(0, 8, 50);
        let who = |calls: Vec<(i64, Call)>| calls.into_iter().map(|(_, call)| if let Call::Run(id, _) = call { id } else { 0 }).collect::<Vec<_>>();
        // After its run: by an hour, and by a year. The first gives the same minute again, and that has had its run.
        for (back, runs) in [(HOUR, vec![2]), (365 * 86_400, vec![2, 1])] {
            let mut watch = Watch::new(start);
            assert_eq!(looks(&mut watch, start, on(0, 9, 10), &nine, here), [(600, Call::Run(1, on(0, 9, 0)))]);
            let now = on(0, 9, 10) - back;
            assert_eq!(watch.look(now, &nine, here), []);
            assert_eq!(who(looks(&mut watch, now, now + 86_400, &nine, here)), runs, "{back}");
        }
        // Before its run, by a few seconds, as when the computer asks for the right time after waking up: it still runs, once.
        let mut watch = Watch::new(on(0, 8, 59));
        assert_eq!(watch.look(on(0, 9, 0) + 1, &nine, here), []);
        assert_eq!(watch.look(on(0, 8, 59) + 58, &nine, here), []);
        let calls = looks(&mut watch, on(0, 9, 0), on(0, 9, 30), &nine, here);
        assert!((AWAKE - 60 - 20..=AWAKE).contains(&calls[0].0), "{calls:?}");
        assert_eq!(who(calls), [1]);
    }

    #[test]
    fn another_place_on_earth_gives_no_run_twice() {
        let nine = [running(1, Daily { at: at(9, 0) })];
        let start = on(0, 8, 50);
        let mut watch = Watch::new(start);
        assert_eq!(looks(&mut watch, start, on(0, 9, 10), &nine, here), [(600, Call::Run(1, on(0, 9, 0)))]);
        // The clock shows the time of London from now on, where it becomes 09:00 of the same day 8 hours later.
        assert_eq!(looks(&mut watch, on(0, 9, 10), on(0, 20, 0), &nine, london), []);
        assert_eq!(looks(&mut watch, on(0, 20, 0), on(1, 20, 0), &nine, london).len(), 1, "and the next day");
    }
}
