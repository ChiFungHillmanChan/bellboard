//! Since when each agent is as it is, and what happened while nobody was looking.
//! Nothing here is written down: it starts empty each time the app starts.

use crate::types::{Lamp, Session};
use serde::Serialize;
use std::collections::{HashMap, HashSet, VecDeque};

/// A state has to last this long before it is news. A tool that allows a step by itself passes
/// through "waiting" in an instant, and nobody has to hear about that.
pub const SETTLE_MS: i64 = 1_500;
const KEEP: usize = 60;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum EventKind {
    /// It needs the user.
    Waiting,
    /// It was working and now it is not.
    Finished,
    /// Its program is gone.
    Ended,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Event {
    pub at: i64,
    pub kind: EventKind,
    pub key: String,
    pub tool: &'static str,
    pub name: String,
    pub cwd: String,
    /// What it asks, or the last thing it said.
    pub text: String,
}

struct Seen {
    lamp: Lamp,
    since: Option<i64>,
    ask: Option<String>,
    /// Still to be told, once it has lasted.
    news: Option<EventKind>,
    /// Since when it is not on the board.
    gone: Option<i64>,
    pid: Option<u32>,
    tool: &'static str,
    name: String,
    cwd: String,
    text: String,
}

impl Seen {
    fn event(&self, key: &str, kind: EventKind, at: i64) -> Event {
        Event { at, kind, key: key.into(), tool: self.tool, name: self.name.clone(), cwd: self.cwd.clone(), text: self.text.clone() }
    }
}

#[derive(Default)]
pub struct Attention {
    seen: HashMap<String, Seen>,
    events: VecDeque<Event>,
    started: bool,
}

impl Attention {
    /// Looks at the board, fills in `since`, and returns what is new.
    pub fn observe(&mut self, now: i64, sessions: &mut [Session]) -> Vec<Event> {
        let first = !std::mem::replace(&mut self.started, true);
        let mut told = vec![];
        for s in sessions.iter_mut() {
            let ask = s.ask.as_ref().map(|a| a.id.clone()).or(s.says.as_ref().map(|says| says.number.to_string()));
            let lamp = s.lamp();
            let seen = self.seen.entry(s.key.clone()).or_insert_with(|| Seen {
                lamp,
                since: if first { s.doing.as_ref().and_then(|d| d.at).filter(|_| matches!(lamp, Lamp::Waiting | Lamp::Idle)) } else { Some(now) },
                ask: None,
                news: (!first && lamp == Lamp::Waiting).then_some(EventKind::Waiting),
                gone: None,
                pid: None,
                tool: s.tool,
                name: String::new(),
                cwd: String::new(),
                text: String::new(),
            });
            let another = lamp == Lamp::Waiting && ask.is_some() && seen.ask.is_some() && ask != seen.ask;
            if lamp != seen.lamp || another {
                seen.news = match (seen.lamp, lamp) {
                    (_, Lamp::Waiting) => Some(EventKind::Waiting),
                    (Lamp::Working, Lamp::Idle) => Some(EventKind::Finished),
                    _ => None,
                };
                seen.since = Some(now);
            }
            (seen.lamp, seen.ask, seen.gone, seen.pid) = (lamp, ask, None, s.pid);
            seen.name.clone_from(&s.name);
            seen.cwd.clone_from(&s.cwd);
            seen.text = s.ask_line();
            s.since = seen.since;
            if let Some(kind) = seen.news.filter(|_| seen.since.is_some_and(|at| now - at >= SETTLE_MS)) {
                seen.news = None;
                told.push(seen.event(&s.key, kind, seen.since.unwrap_or(now)));
            }
        }
        let (keys, pids): (HashSet<&str>, HashSet<u32>) = (sessions.iter().map(|s| s.key.as_str()).collect(), sessions.iter().filter_map(|s| s.pid).collect());
        self.seen.retain(|key, seen| {
            if keys.contains(key.as_str()) {
                return true;
            }
            let at = *seen.gone.get_or_insert(now);
            if now - at < SETTLE_MS {
                return true;
            }
            // Its program can go on with another conversation.
            if seen.pid.is_some_and(|pid| !pids.contains(&pid)) {
                told.push(seen.event(key, EventKind::Ended, at));
            }
            false
        });
        told.sort_by(|a, b| (a.at, &a.key).cmp(&(b.at, &b.key)));
        self.events.extend(told.iter().cloned());
        self.events.drain(..self.events.len().saturating_sub(KEEP));
        told
    }

    /// Something has changed but not yet lasted long enough: look again soon.
    pub fn unsettled(&self) -> bool {
        self.seen.values().any(|s| s.news.is_some() || s.gone.is_some())
    }

    /// Oldest first.
    pub fn events(&self) -> impl Iterator<Item = &Event> {
        self.events.iter()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::signals::Says;
    use crate::status::State;
    use crate::testkit::session;
    use crate::types::{Ask, AskKind, Doing, Status};

    fn agent(id: &str, status: Status) -> Session {
        let mut s = session(id);
        (s.pid, s.status) = (Some(id.len() as u32 + 10), status);
        s
    }

    fn asking(id: &str, ask: &str) -> Session {
        let ask = Ask { id: ask.into(), kind: AskKind::Permission, tool: "Bash".into(), text: format!("run {ask}"), questions: vec![], shown: String::new(), simple: true };
        Session { ask: Some(ask), ..agent(id, Status::Waiting) }
    }

    type Told = (EventKind, i64, String);

    fn look(attention: &mut Attention, now: i64, mut sessions: Vec<Session>) -> (Vec<Told>, Vec<Option<i64>>) {
        let events = attention.observe(now, &mut sessions);
        (events.into_iter().map(|e| (e.kind, e.at, e.text)).collect(), sessions.iter().map(|s| s.since).collect())
    }

    #[test]
    fn what_was_there_at_the_start_is_not_news() {
        let mut a = Attention::default();
        let old = Session { doing: Some(Doing { text: "?".into(), at: Some(400) }), ..agent("a", Status::Waiting) };
        let working = Session { doing: old.doing.clone(), ..agent("bb", Status::Busy) };
        assert_eq!(look(&mut a, 1_000, vec![old.clone(), working]), (vec![], vec![Some(400), None]), "a quiet one is as old as its last word");
        assert_eq!(look(&mut a, 9_000, vec![old]).0, vec![]);
    }

    #[test]
    fn waiting_is_told_once_and_only_when_it_lasts() {
        let mut a = Attention::default();
        look(&mut a, 0, vec![agent("a", Status::Busy)]);
        assert_eq!(look(&mut a, 1_000, vec![asking("a", "x")]), (vec![], vec![Some(1_000)]));
        assert!(a.unsettled());
        assert_eq!(look(&mut a, 1_500, vec![agent("a", Status::Busy)]), (vec![], vec![Some(1_500)]), "it went on by itself");
        look(&mut a, 2_000, vec![asking("a", "x")]);
        assert_eq!(look(&mut a, 3_600, vec![asking("a", "x")]), (vec![(EventKind::Waiting, 2_000, "run x".into())], vec![Some(2_000)]));
        assert!(!a.unsettled());
        assert_eq!(look(&mut a, 9_000, vec![asking("a", "x")]).0, vec![]);
        // The next question, without a look in between while it worked.
        assert_eq!(look(&mut a, 10_000, vec![asking("a", "y")]), (vec![], vec![Some(10_000)]));
        assert_eq!(look(&mut a, 12_000, vec![asking("a", "y")]).0, vec![(EventKind::Waiting, 10_000, "run y".into())]);
        assert_eq!(a.events().count(), 2);
    }

    #[test]
    fn reading_the_question_later_is_not_a_second_question() {
        let mut a = Attention::default();
        look(&mut a, 0, vec![agent("a", Status::Busy)]);
        look(&mut a, 1_000, vec![agent("a", Status::Waiting)]);
        assert_eq!(look(&mut a, 3_000, vec![asking("a", "x")]).0.len(), 1);
        assert_eq!(look(&mut a, 6_000, vec![asking("a", "x")]), (vec![], vec![Some(1_000)]));
    }

    #[test]
    fn a_second_question_in_the_terminal_is_news() {
        let mut a = Attention::default();
        let says = |number| Session { says: Some(Says { state: State::Blocked, need: None, text: format!("no. {number}"), number }), ..agent("a", Status::Waiting) };
        look(&mut a, 0, vec![agent("a", Status::Busy)]);
        look(&mut a, 1_000, vec![says(1)]);
        assert_eq!(look(&mut a, 3_000, vec![says(1)]).0, vec![(EventKind::Waiting, 1_000, "no. 1".into())]);
        look(&mut a, 4_000, vec![says(3)]);
        assert_eq!(look(&mut a, 6_000, vec![says(3)]).0, vec![(EventKind::Waiting, 4_000, "no. 3".into())]);
    }

    #[test]
    fn work_that_ends_is_finished() {
        let mut a = Attention::default();
        look(&mut a, 0, vec![agent("a", Status::Busy), agent("bb", Status::Open)]);
        let done = Session { doing: Some(Doing { text: "All done.".into(), at: None }), ..agent("a", Status::Idle) };
        look(&mut a, 1_000, vec![done.clone(), agent("bb", Status::Idle)]);
        assert_eq!(look(&mut a, 3_000, vec![done, agent("bb", Status::Idle)]).0, vec![(EventKind::Finished, 1_000, "All done.".into())]);
    }

    #[test]
    fn an_end_is_told_but_not_a_new_conversation_in_the_same_program() {
        let mut a = Attention::default();
        look(&mut a, 0, vec![agent("a", Status::Idle), agent("bb", Status::Idle)]);
        // The same program (pid 11) goes on under another key.
        let next = Session { pid: Some(11), ..agent("ccc", Status::Idle) };
        assert_eq!(look(&mut a, 1_000, vec![next.clone()]).0, vec![]);
        assert_eq!(look(&mut a, 3_000, vec![next.clone()]).0, vec![(EventKind::Ended, 1_000, String::new())], "only the second one ended");
        assert_eq!(look(&mut a, 9_000, vec![next]).0, vec![]);
    }

    #[test]
    fn one_failed_look_is_not_an_end() {
        let mut a = Attention::default();
        look(&mut a, 0, vec![asking("a", "x")]);
        look(&mut a, 1_000, vec![]);
        assert_eq!(look(&mut a, 2_000, vec![asking("a", "x")]).0, vec![]);
        assert_eq!(look(&mut a, 9_000, vec![asking("a", "x")]).0, vec![]);
    }

    #[test]
    fn a_new_agent_that_waits_at_once_is_news() {
        let mut a = Attention::default();
        look(&mut a, 0, vec![]);
        look(&mut a, 1_000, vec![asking("a", "x")]);
        assert_eq!(look(&mut a, 3_000, vec![asking("a", "x")]).0.len(), 1);
    }

    #[test]
    fn the_list_does_not_grow_for_ever() {
        let mut a = Attention::default();
        look(&mut a, 0, vec![asking("a", "start")]);
        for i in 1..200 {
            look(&mut a, i * 10_000, vec![asking("a", &i.to_string())]);
            look(&mut a, i * 10_000 + 2_000, vec![asking("a", &i.to_string())]);
        }
        assert_eq!(a.events().count(), KEEP);
        assert_eq!(a.events().last().unwrap().text, "run 199");
    }
}
