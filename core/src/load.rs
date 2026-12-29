//! How much of the computer is in use: its processors and its memory.

use serde::Serialize;
use std::time::Instant;
use sysinfo::{System, MINIMUM_CPU_UPDATE_INTERVAL};

/// The computer is nearly full from `HIGH` on, and until it is below `LOW` again: see `queue::full`. The two for the
/// memory do not count on a Mac. There the system's own word does: see `Load::pressure`.
pub const MEM_HIGH: f32 = 90.0;
pub const MEM_LOW: f32 = 85.0;
pub const CPU_HIGH: f32 = 85.0;
pub const CPU_LOW: f32 = 70.0;

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Load {
    /// Percent of all processors in use, or nothing when there is no number of that. That is so before there were two
    /// looks at them, and in a reading that comes too soon after the last one to have a new number.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cpu: Option<f32>,
    /// Percent of the memory that is not available, by the system's own measure. Windows says how much is available. A
    /// Mac says how much it counts as free, in whole percents: all but what can never move and what is compressed
    /// already. Only when it does not say is it, as `sysinfo` has it, all but what is active, inactive or free. On a
    /// Mac it decides nothing: the system compresses and swaps long before it would be at `MEM_HIGH`.
    pub mem: f32,
    /// What a Mac says of the pressure on its memory, the one that its Activity Monitor draws: 1 normal, 2 warning, 4
    /// critical. It alone decides there whether memory is nearly full, and it has a lower mark of its own for being
    /// normal again. Anything else is no level: see `level`. Other systems have no such word, and there `mem` decides.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pressure: Option<u8>,
}

/// Asks the system for these numbers, and never for its processes.
pub struct LoadMeter {
    /// None on a system that `sysinfo` does not know: then there is no number of the processors.
    system: Option<System>,
    /// The last look at the processors.
    looked: Instant,
}

impl Default for LoadMeter {
    fn default() -> Self {
        Self::new()
    }
}

impl LoadMeter {
    /// Takes the first look at the processors. What the system says of them then is worth nothing: a Mac gives the
    /// mean since it was started, and Windows 100 percent. So nobody hears it.
    pub fn new() -> Self {
        let mut system = System::new().ok();
        if let Some(system) = system.as_mut() {
            system.refresh_cpu_usage();
        }
        LoadMeter { system, looked: Instant::now() }
    }

    /// The memory now, and what the processors did since the last look at them. Nothing of them when that was only a
    /// moment ago: a number from too short a time is as wrong as the first one, and must hold nobody.
    pub fn read(&mut self) -> Load {
        let due = self.looked.elapsed() > MINIMUM_CPU_UPDATE_INTERVAL;
        let cpu = self.system.as_mut().filter(|_| due).map(|system| {
            system.refresh_cpu_usage();
            self.looked = Instant::now();
            system.global_cpu_usage()
        });
        let mem = in_use(system_free(), || {
            let Some(system) = self.system.as_mut() else { return 0.0 };
            system.refresh_memory();
            let (all, free) = (system.total_memory(), system.available_memory());
            if all > 0 { (all.saturating_sub(free) as f64 * 100.0 / all as f64) as f32 } else { 0.0 }
        });
        Load { cpu, mem, pressure: system_pressure() }
    }
}

/// A number that a Mac has under this name.
#[cfg(target_os = "macos")]
fn number(name: &std::ffi::CStr) -> Option<i32> {
    let mut number: std::ffi::c_int = 0;
    let mut size = size_of_val(&number);
    // SAFETY: the name ends with a zero, and the size is that of the number.
    let failed = unsafe { libc::sysctlbyname(name.as_ptr(), (&raw mut number).cast(), &mut size, std::ptr::null_mut(), 0) };
    (failed == 0 && size == size_of_val(&number)).then_some(number)
}

/// Percent of the memory that a Mac itself counts as free: what the last line of its command `memory_pressure` says.
#[cfg(target_os = "macos")]
fn system_free() -> Option<i32> {
    number(c"kern.memorystatus_level")
}
#[cfg(not(target_os = "macos"))]
fn system_free() -> Option<i32> {
    None
}

/// What a Mac says of the pressure on its memory: see `Load::pressure`.
#[cfg(target_os = "macos")]
fn system_pressure() -> Option<u8> {
    Some(level(number(c"kern.memorystatus_vm_pressure_level")))
}
#[cfg(not(target_os = "macos"))]
fn system_pressure() -> Option<u8> {
    None
}

/// 0 when the system did not say. That is no level, so it holds nobody, and the percentages stay out of it too.
#[cfg(any(target_os = "macos", test))]
fn level(said: Option<i32>) -> u8 {
    said.and_then(|said| said.try_into().ok()).unwrap_or(0)
}

/// Percent in use, from the percent that the system counts as free. `otherwise`: when it does not say, or says what
/// cannot be.
fn in_use(free: Option<i32>, otherwise: impl FnOnce() -> f32) -> f32 {
    free.filter(|free| (0..=100).contains(free)).map_or_else(otherwise, |free| (100 - free) as f32)
}

/// One moment of work says little, so what was there before counts for more than half. Not for the pressure: the system
/// does not change its word for a moment either. Without a new number of the processors the old one stays as it is.
pub fn smooth(old: Option<Load>, new: Load) -> Load {
    let part = |old: f32, new: f32| old * 0.7 + new * 0.3;
    // One that is no number would never go away again.
    let (last, cpu) = (old.and_then(|old| old.cpu), new.cpu.filter(|cpu| cpu.is_finite()));
    let cpu = cpu.map(|cpu| last.map_or(cpu, |last| part(last, cpu))).or(last);
    Load { cpu, mem: old.map_or(new.mem, |old| part(old.mem, new.mem)), ..new }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn a_new_sample_moves_the_load_by_a_part() {
        let l = |cpu, mem| Load { cpu: Some(cpu), mem, pressure: None };
        assert_eq!(smooth(None, l(40.0, 60.0)), l(40.0, 60.0));
        let s = smooth(Some(l(100.0, 0.0)), l(0.0, 100.0));
        assert!((s.cpu.unwrap() - 70.0).abs() < 0.01 && (s.mem - 30.0).abs() < 0.01);
    }

    /// The board can look many times in a second, and each time it would have more weight.
    #[test]
    fn a_number_of_the_processors_counts_once() {
        let l = |cpu| Load { cpu, mem: 50.0, pressure: None };
        let after = |numbers: &[Option<f32>]| numbers.iter().fold(None, |old, cpu| Some(smooth(old, l(*cpu)))).unwrap().cpu;
        assert_eq!(after(&[None, None]), None, "nothing is known, and that is not 0 percent");
        assert_eq!(after(&[None, Some(100.0)]), Some(100.0), "the first number is no change from 0");
        assert_eq!(after(&[Some(20.0), Some(100.0), None, None, None, None]), Some(44.0), "a short burst is no busy computer");
        for none in [f32::NAN, f32::INFINITY] {
            assert_eq!((after(&[Some(none)]), after(&[Some(20.0), Some(none), Some(20.0)])), (None, Some(20.0)), "{none} is no number of theirs");
        }
    }

    #[test]
    fn the_word_of_the_system_counts_as_it_was_read_last() {
        let l = |pressure| Load { cpu: Some(10.0), mem: 10.0, pressure };
        for (old, new) in [(Some(1), Some(4)), (Some(4), Some(1)), (None, Some(2)), (Some(2), None)] {
            assert_eq!(smooth(Some(l(old)), l(new)).pressure, new);
        }
        assert_eq!(smooth(None, l(Some(2))).pressure, Some(2));
    }

    /// The page tells by it whether the system has such a word, and whether there is a number of the processors.
    #[test]
    fn what_is_not_known_is_not_there() {
        let text = |cpu, pressure| serde_json::to_string(&Load { cpu, mem: 2.0, pressure }).unwrap();
        assert_eq!([text(Some(1.0), None), text(Some(1.0), Some(2)), text(None, Some(1))], [r#"{"cpu":1.0,"mem":2.0}"#, r#"{"cpu":1.0,"mem":2.0,"pressure":2}"#, r#"{"mem":2.0,"pressure":1}"#]);
    }

    #[test]
    fn a_level_that_was_not_read_is_none() {
        assert_eq!([Some(1), Some(2), Some(4), Some(200)].map(level), [1, 2, 4, 200]);
        assert_eq!([None, Some(-1), Some(-254), Some(258), Some(1026)].map(level), [0; 5], "the last three end like a 2");
    }

    #[test]
    fn only_a_mac_has_a_word_for_the_pressure() {
        let level = LoadMeter::new().read().pressure;
        if cfg!(target_os = "macos") {
            assert!(matches!(level, Some(1 | 2 | 4)), "{level:?}");
        } else {
            assert_eq!(level, None);
        }
    }

    #[test]
    fn what_the_system_does_not_count_as_free_is_in_use() {
        let of = |free| in_use(free, || 12.5);
        assert_eq!((of(Some(61)), of(Some(0)), of(Some(100))), (39.0, 100.0, 0.0));
        assert_eq!((of(Some(-1)), of(Some(101)), of(None)), (12.5, 12.5, 12.5), "then the other number counts");
        assert_eq!(in_use(Some(61), || panic!("nobody asks for the other number")), 39.0);
    }

    /// The name of the number is only a text to the compiler.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_mac_says_how_much_memory_is_free() {
        let free = system_free();
        assert!(free.is_some_and(|free| (0..=100).contains(&free)), "{free:?}");
        let mem = LoadMeter::new().read().mem;
        assert!((0.0..=100.0).contains(&mem) && mem.fract() == 0.0, "the whole percents of the system: {mem}");
    }

    /// The first number that the system has for the processors is not about now, and must hold nobody.
    #[test]
    fn nothing_is_said_of_the_processors_before_there_were_two_looks_at_them() {
        let mut meter = LoadMeter::new();
        let made = meter.looked;
        let first = meter.read();
        assert!(first.cpu.is_none() || meter.looked > made + MINIMUM_CPU_UPDATE_INTERVAL, "{first:?}");
        assert!(first.mem > 0.0 && first.mem <= 100.0, "{first:?}");
        while meter.looked.elapsed() <= MINIMUM_CPU_UPDATE_INTERVAL {
            std::hint::spin_loop(); // so one processor is in use
        }
        let load = meter.read();
        assert!(load.cpu.is_some_and(|cpu| cpu > 0.0 && cpu <= 100.0), "{load:?}");
    }

    /// Windows has no number for a time that is too short, and `sysinfo` says 100 percent then.
    #[test]
    fn a_look_right_after_another_one_has_nothing_new_of_the_processors() {
        let mut meter = LoadMeter { looked: Instant::now() + Duration::from_secs(60), ..LoadMeter::new() };
        assert_eq!((meter.read().cpu, meter.read().cpu), (None, None));
    }
}
