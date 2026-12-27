//! Whether one more agent may start now, or has to wait for a place. Nothing that runs is ever touched for it.

use crate::load::{Load, CPU_HIGH, CPU_LOW, MEM_HIGH, MEM_LOW};
use serde::Serialize;

/// Why an agent does not start yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Held {
    /// As many agents work as the user wants at the most.
    Most,
    Memory,
    Cpu,
}

/// What the computer is nearly full of, if anything. `was`: the answer of the look before.
pub fn full(was: Option<Held>, load: Load) -> Option<Held> {
    // Two marks, or it would be full and not full in turn while the load is at one of them.
    let is = |what, now: f32, high, low| now >= if was == Some(what) { low } else { high };
    if is(Held::Memory, load.mem, MEM_HIGH, MEM_LOW) {
        Some(Held::Memory)
    } else {
        is(Held::Cpu, load.cpu, CPU_HIGH, CPU_LOW).then_some(Held::Cpu)
    }
}

/// `working`: how many agents work now. `most`: how many may at the most, 0 for no limit. `hold`: whether one waits
/// while the computer is `full`.
pub fn may_start(working: usize, most: u8, hold: bool, full: Option<Held>) -> Result<(), Held> {
    if working == 0 {
        return Ok(()); // or nobody would ever start on a computer that is full of something else
    }
    if most > 0 && working >= usize::from(most) {
        return Err(Held::Most);
    }
    full.filter(|_| hold).map_or(Ok(()), Err)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_computer_is_full_from_the_high_mark_until_below_the_low_one() {
        let l = |cpu, mem| Load { cpu, mem };
        assert_eq!(full(None, l(86.0, 50.0)), Some(Held::Cpu));
        assert_eq!(full(Some(Held::Cpu), l(75.0, 50.0)), Some(Held::Cpu)); // still over LOW
        assert_eq!(full(Some(Held::Cpu), l(69.0, 50.0)), None);
        assert_eq!(full(None, l(86.0, 91.0)), Some(Held::Memory)); // memory first
        assert_eq!(full(None, l(84.0, 89.0)), None);
        // The marks themselves: full at the high one, and not free yet at the low one.
        assert_eq!(full(None, l(CPU_HIGH, 0.0)), Some(Held::Cpu));
        assert_eq!(full(None, l(0.0, MEM_HIGH)), Some(Held::Memory));
        assert_eq!(full(Some(Held::Cpu), l(CPU_LOW, 0.0)), Some(Held::Cpu));
        assert_eq!(full(Some(Held::Memory), l(0.0, MEM_LOW)), Some(Held::Memory));
        assert_eq!(full(Some(Held::Memory), l(0.0, 84.9)), None);
    }

    #[test]
    fn what_the_computer_was_full_of_says_nothing_about_the_other() {
        let l = |cpu, mem| Load { cpu, mem };
        assert_eq!(full(Some(Held::Cpu), l(20.0, 87.0)), None, "memory has not been full");
        assert_eq!(full(Some(Held::Memory), l(75.0, 50.0)), None, "nor have the processors");
        assert_eq!(full(Some(Held::Memory), l(86.0, 50.0)), Some(Held::Cpu));
        assert_eq!(full(Some(Held::Cpu), l(75.0, 90.0)), Some(Held::Memory));
        // The limit of the user is none of this.
        assert_eq!(full(Some(Held::Most), l(84.0, 89.0)), None);
    }

    #[test]
    fn the_first_agent_always_starts() {
        assert_eq!(may_start(0, 1, true, Some(Held::Memory)), Ok(())); // the first always starts
        assert_eq!(may_start(2, 2, false, None), Err(Held::Most));
        assert_eq!(may_start(1, 0, true, Some(Held::Cpu)), Err(Held::Cpu));
        assert_eq!(may_start(1, 0, false, Some(Held::Cpu)), Ok(()));
        assert_eq!(may_start(1, 2, true, None), Ok(()));
        assert_eq!(may_start(3, 2, true, Some(Held::Memory)), Err(Held::Most), "the user's own limit comes first");
        assert_eq!(may_start(9, 0, true, None), Ok(()), "0 is no limit");
    }
}
