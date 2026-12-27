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
    let memory = match load.pressure {
        // The word of a Mac, which keeps to two marks itself. One that could not be read must hold nobody.
        Some(level) => matches!(level, 2 | 4),
        None => is(Held::Memory, load.mem, MEM_HIGH, MEM_LOW),
    };
    if memory {
        Some(Held::Memory)
    } else {
        load.cpu.filter(|cpu| is(Held::Cpu, *cpu, CPU_HIGH, CPU_LOW)).map(|_| Held::Cpu)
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
        let l = |cpu, mem| Load { cpu: Some(cpu), mem, pressure: None };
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
        let l = |cpu, mem| Load { cpu: Some(cpu), mem, pressure: None };
        assert_eq!(full(Some(Held::Cpu), l(20.0, 87.0)), None, "memory has not been full");
        assert_eq!(full(Some(Held::Memory), l(75.0, 50.0)), None, "nor have the processors");
        assert_eq!(full(Some(Held::Memory), l(86.0, 50.0)), Some(Held::Cpu));
        assert_eq!(full(Some(Held::Cpu), l(75.0, 90.0)), Some(Held::Memory));
        // The limit of the user is none of this.
        assert_eq!(full(Some(Held::Most), l(84.0, 89.0)), None);
    }

    #[test]
    fn processors_of_which_nothing_is_known_hold_nobody() {
        for was in [None, Some(Held::Cpu)] {
            assert_eq!(full(was, Load { cpu: None, mem: 50.0, pressure: None }), None);
            assert_eq!(full(was, Load { cpu: None, mem: 95.0, pressure: None }), Some(Held::Memory), "the memory is known");
        }
    }

    #[test]
    fn where_the_system_has_a_word_for_the_memory_no_percentage_counts() {
        let l = |cpu, mem, level| Load { cpu: Some(cpu), mem, pressure: Some(level) };
        for mem in [0.0, 40.0, 87.0, 95.0, 100.0] {
            for was in [None, Some(Held::Memory), Some(Held::Cpu), Some(Held::Most)] {
                assert_eq!(full(was, l(20.0, mem, 1)), None, "normal, and {mem} percent after {was:?}");
                for level in [2, 4] {
                    assert_eq!(full(was, l(20.0, mem, level)), Some(Held::Memory), "level {level}, and {mem} percent after {was:?}");
                }
                for level in [0, 3, 200] {
                    assert_eq!(full(was, l(20.0, mem, level)), None, "{level} is no level, and holds nobody");
                }
            }
        }
        // The processors are as they are everywhere, and come after the memory.
        assert_eq!(full(None, l(99.0, 40.0, 2)), Some(Held::Memory));
        assert_eq!(full(Some(Held::Memory), l(86.0, 95.0, 1)), Some(Held::Cpu));
        assert_eq!(full(Some(Held::Memory), l(75.0, 95.0, 1)), None);
        assert_eq!(full(Some(Held::Cpu), l(75.0, 95.0, 0)), Some(Held::Cpu));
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
