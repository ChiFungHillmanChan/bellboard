//! This computer's own time: what its clock shows, with summer time.

/// A minute, by its date and its time. The same one can come twice, when the clock is set back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Local {
    pub year: i32,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
    /// 0 is Sunday.
    pub weekday: u8,
}

/// What the clock of this computer shows at a time, in seconds since 1970.
#[cfg(unix)]
pub fn local(secs: i64) -> Local {
    // SAFETY: all of it is numbers and a pointer that may be null, so zeros are one.
    let mut t: libc::tm = unsafe { std::mem::zeroed() };
    // SAFETY: both live until the call returns. It keeps neither, and leaves `t` alone when it fails.
    unsafe { libc::localtime_r(&secs, &mut t) };
    Local { year: t.tm_year + 1900, month: t.tm_mon as u8 + 1, day: t.tm_mday as u8, hour: t.tm_hour as u8, minute: t.tm_min as u8, weekday: t.tm_wday as u8 }
}

/// What the clock of this computer shows at a time, in seconds since 1970.
#[cfg(windows)]
pub fn local(secs: i64) -> Local {
    use windows_sys::Win32::Foundation::{FILETIME, SYSTEMTIME};
    use windows_sys::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
    // Windows counts in tenths of a microsecond, from 1601.
    let ticks = (secs.max(0) as u64 + 11_644_473_600) * 10_000_000;
    let ticks = FILETIME { dwLowDateTime: ticks as u32, dwHighDateTime: (ticks >> 32) as u32 };
    let none = SYSTEMTIME { wYear: 0, wMonth: 0, wDayOfWeek: 0, wDay: 0, wHour: 0, wMinute: 0, wSecond: 0, wMilliseconds: 0 };
    let (mut london, mut here) = (none, none);
    // SAFETY: all of them live until the calls return. Null stands for the zone of this computer.
    let known = unsafe { FileTimeToSystemTime(&ticks, &mut london) != 0 && SystemTimeToTzSpecificLocalTime(std::ptr::null(), &london, &mut here) != 0 };
    let t = if known { here } else { london };
    Local { year: t.wYear.into(), month: t.wMonth as u8, day: t.wDay as u8, hour: t.wHour as u8, minute: t.wMinute as u8, weekday: t.wDayOfWeek as u8 }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The 15th of January 2026, 12:00 in London. No place on earth changes its clock in that week.
    const NOON: i64 = 1_768_478_400;

    /// This is right in every time zone.
    #[test]
    fn the_time_goes_on_as_on_a_clock() {
        let (now, next, week) = (local(NOON), local(NOON + 60), local(NOON + 7 * 86_400));
        assert_eq!((now.minute + 1) % 60, next.minute);
        assert_eq!(local(NOON + 59), now, "a minute has 60 seconds");
        assert_eq!((week.weekday, week.hour, week.minute), (now.weekday, now.hour, now.minute));
        assert_ne!(week.day, now.day);
        assert_eq!((now.year, now.month), (2026, 1));
        // It is a Thursday in London, and the clocks of the earth show from 12 hours less to 14 more.
        let hours = i64::from(now.day) * 24 + i64::from(now.hour) - (15 * 24 + 12);
        assert!((-12..=14).contains(&hours) && now.weekday == now.day - 15 + 4, "{now:?}");
        let days: Vec<u8> = (0..7).map(|day| local(NOON + day * 86_400).weekday).collect();
        let (last, first) = (days.iter().position(|day| *day == 6).unwrap(), days.iter().position(|day| *day == 0).unwrap());
        assert_eq!((last + 1) % 7, first, "a Sunday is 0, and comes after a 6: {days:?}");
    }

    /// In a program of its own, as the zone is the whole program's. The zone comes with its rules here, so that it does
    /// not depend on what this computer has of other places.
    #[cfg(unix)]
    #[test]
    fn summer_time_counts() {
        const HERE: &str = "BELLBOARD_TEST_ZONE";
        if std::env::var_os(HERE).is_none() {
            let itself = std::env::current_exe().unwrap();
            let run = std::process::Command::new(itself).args(["--exact", "clock::tests::summer_time_counts"]).env(HERE, "1").env("TZ", "GMT0BST,M3.5.0/1,M10.5.0").output().unwrap();
            assert!(run.status.success(), "{}", String::from_utf8_lossy(&run.stdout));
            return;
        }
        let shows = |secs| { let t = local(secs); (t.month, t.day, t.weekday, t.hour, t.minute) };
        let spring = 1_774_746_000; // the 29th of March 2026, 01:00 in winter time
        assert_eq!([shows(spring - 60), shows(spring)], [(3, 29, 0, 0, 59), (3, 29, 0, 2, 0)], "01:30 does not come");
        let autumn = 1_792_890_000; // the 25th of October 2026, 01:00 in winter time
        assert_eq!([shows(autumn - 1800), shows(autumn - 60), shows(autumn), shows(autumn + 1800)], [(10, 25, 0, 1, 30), (10, 25, 0, 1, 59), (10, 25, 0, 1, 0), (10, 25, 0, 1, 30)], "01:30 comes twice");
    }
}
