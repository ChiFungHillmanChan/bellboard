//! How much of the computer is in use: its processors and its memory.

use serde::Serialize;
use std::time::Instant;
use sysinfo::{System, MINIMUM_CPU_UPDATE_INTERVAL};

/// The computer is nearly full from `HIGH` on, and until it is below `LOW` again: see `queue::full`. For the memory
/// that is the system's own measure, on a Mac another one than on Windows: see `Load::mem`.
pub const MEM_HIGH: f32 = 90.0;
pub const MEM_LOW: f32 = 85.0;
pub const CPU_HIGH: f32 = 85.0;
pub const CPU_LOW: f32 = 70.0;

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Load {
    /// Percent of all processors in use.
    pub cpu: f32,
    /// Percent of the memory that is not available, by the system's own measure. Windows says how much is available. A
    /// Mac says how much it counts as free, in whole percents: all but what can never move and what is compressed
    /// already. Only when it does not say is it, as `sysinfo` has it, what is free, inactive or can be thrown away,
    /// less what the compressor takes, which makes far more of the memory in use.
    pub mem: f32,
}

/// Asks the system for these two numbers, and never for its processes.
pub struct LoadMeter {
    system: System,
    /// The last look at the processors, and what they did between the two last ones.
    looked: Instant,
    cpu: f32,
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
        let mut system = System::new();
        system.refresh_cpu_usage();
        LoadMeter { system, looked: Instant::now(), cpu: 0.0 }
    }

    /// The memory now, and what the processors did since the last call. When that was only a moment ago they have
    /// what they had then, and right after `new` they are not in use: a number from too short a time is as wrong as
    /// the first one, and must hold nobody.
    pub fn read(&mut self) -> Load {
        if self.looked.elapsed() > MINIMUM_CPU_UPDATE_INTERVAL {
            self.system.refresh_cpu_usage();
            (self.looked, self.cpu) = (Instant::now(), self.system.global_cpu_usage());
        }
        let mem = in_use(system_free(), || {
            self.system.refresh_memory();
            let (all, free) = (self.system.total_memory(), self.system.available_memory());
            if all > 0 { (all.saturating_sub(free) as f64 * 100.0 / all as f64) as f32 } else { 0.0 }
        });
        Load { cpu: self.cpu, mem }
    }
}

/// Percent of the memory that a Mac itself counts as free: what the last line of its command `memory_pressure` says.
#[cfg(target_os = "macos")]
fn system_free() -> Option<i32> {
    let mut free: std::ffi::c_int = 0;
    let mut size = size_of_val(&free);
    // SAFETY: the name ends with a zero, and the size is that of the number.
    let failed = unsafe { libc::sysctlbyname(c"kern.memorystatus_level".as_ptr(), (&raw mut free).cast(), &mut size, std::ptr::null_mut(), 0) };
    (failed == 0 && size == size_of_val(&free)).then_some(free)
}
#[cfg(not(target_os = "macos"))]
fn system_free() -> Option<i32> {
    None
}

/// Percent in use, from the percent that the system counts as free. `otherwise`: when it does not say, or says what
/// cannot be.
fn in_use(free: Option<i32>, otherwise: impl FnOnce() -> f32) -> f32 {
    free.filter(|free| (0..=100).contains(free)).map_or_else(otherwise, |free| (100 - free) as f32)
}

/// One moment of work says little, so what was there before counts for more than half.
pub fn smooth(old: Option<Load>, new: Load) -> Load {
    let part = |old: f32, new: f32| old * 0.7 + new * 0.3;
    old.map_or(new, |old| Load { cpu: part(old.cpu, new.cpu), mem: part(old.mem, new.mem) })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn a_new_sample_moves_the_load_by_a_part() {
        let l = |cpu, mem| Load { cpu, mem };
        assert_eq!(smooth(None, l(40.0, 60.0)), l(40.0, 60.0));
        let s = smooth(Some(l(100.0, 0.0)), l(0.0, 100.0));
        assert!((s.cpu - 70.0).abs() < 0.01 && (s.mem - 30.0).abs() < 0.01);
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
    fn the_processors_are_not_in_use_before_there_were_two_looks_at_them() {
        let mut meter = LoadMeter::new();
        let made = meter.looked;
        let first = meter.read();
        assert!(first.cpu == 0.0 || meter.looked > made + MINIMUM_CPU_UPDATE_INTERVAL, "{first:?}");
        assert!(first.mem > 0.0 && first.mem <= 100.0, "{first:?}");
        while meter.looked.elapsed() <= MINIMUM_CPU_UPDATE_INTERVAL {
            std::hint::spin_loop(); // so one processor is in use
        }
        let load = meter.read();
        assert!(load.cpu > 0.0 && load.cpu <= 100.0, "{load:?}");
    }

    /// Windows has no number for a time that is too short, and `sysinfo` says 100 percent then.
    #[test]
    fn two_looks_in_a_row_say_the_same_of_the_processors() {
        let mut meter = LoadMeter { looked: Instant::now() + Duration::from_secs(60), cpu: 12.5, ..LoadMeter::new() };
        assert_eq!((meter.read().cpu, meter.read().cpu), (12.5, 12.5));
    }
}
