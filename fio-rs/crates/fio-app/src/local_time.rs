//! The wall clock in the user's time zone (`time.localtime`, `strftime`),
//! for what a save says of when it was made. Rust's standard library knows
//! UTC only, so the zone is asked of the system.

use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LocalTime {
    pub year: i32,
    /// 1..=12
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
}

/// `time.localtime(t)`.
pub fn local(t: SystemTime) -> LocalTime {
    let secs = match t.duration_since(UNIX_EPOCH) {
        Ok(d) => d.as_secs() as i64,
        Err(e) => -(e.duration().as_secs() as i64),
    };
    zoned(secs).unwrap_or_else(|| utc(secs))
}

#[cfg(unix)]
fn zoned(secs: i64) -> Option<LocalTime> {
    let t = secs as libc::time_t;
    let mut tm = std::mem::MaybeUninit::<libc::tm>::zeroed();
    // SAFETY: both pointers are to live locals, and a zeroed `tm` is valid.
    let tm = unsafe {
        if libc::localtime_r(&t, tm.as_mut_ptr()).is_null() {
            return None;
        }
        tm.assume_init()
    };
    Some(LocalTime {
        year: tm.tm_year + 1900,
        month: tm.tm_mon as u32 + 1,
        day: tm.tm_mday as u32,
        hour: tm.tm_hour as u32,
        minute: tm.tm_min as u32,
        second: tm.tm_sec as u32,
    })
}

#[cfg(windows)]
fn zoned(secs: i64) -> Option<LocalTime> {
    use windows_sys::Win32::Foundation::SYSTEMTIME;
    use windows_sys::Win32::System::Time::SystemTimeToTzSpecificLocalTime;
    let u = utc(secs);
    let from = SYSTEMTIME {
        wYear: u.year as u16,
        wMonth: u.month as u16,
        wDayOfWeek: 0,
        wDay: u.day as u16,
        wHour: u.hour as u16,
        wMinute: u.minute as u16,
        wSecond: u.second as u16,
        wMilliseconds: 0,
    };
    let mut to = from;
    // SAFETY: the times are live locals; a null zone is the current one.
    if unsafe { SystemTimeToTzSpecificLocalTime(std::ptr::null(), &from, &mut to) } == 0 {
        return None;
    }
    Some(LocalTime {
        year: to.wYear as i32,
        month: to.wMonth as u32,
        day: to.wDay as u32,
        hour: to.wHour as u32,
        minute: to.wMinute as u32,
        second: to.wSecond as u32,
    })
}

#[cfg(not(any(unix, windows)))]
fn zoned(_secs: i64) -> Option<LocalTime> {
    None
}

/// Seconds since 1970 as a UTC date (Howard Hinnant's `civil_from_days`).
fn utc(secs: i64) -> LocalTime {
    let (days, rem) = (secs.div_euclid(86_400), secs.rem_euclid(86_400) as u32);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    LocalTime {
        year: (yoe + era * 400 + i64::from(month <= 2)) as i32,
        month: month as u32,
        day: (doy - (153 * mp + 2) / 5 + 1) as u32,
        hour: rem / 3600,
        minute: rem / 60 % 60,
        second: rem % 60,
    }
}

impl LocalTime {
    /// `%Y-%m-%dT%H:%M:%S`: a save's `saved_at`.
    pub fn iso(&self) -> String {
        let LocalTime { year, month, day, hour, minute, second } = self;
        format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}")
    }

    /// `%d %b %Y  %H:%M`: a save slot's label.
    pub fn slot(&self) -> String {
        const MONTHS: [&str; 12] =
            ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
        let month = MONTHS[(self.month as usize).clamp(1, 12) - 1];
        format!("{:02} {month} {:04}  {:02}:{:02}", self.day, self.year, self.hour, self.minute)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_read_as_python_writes_them() {
        let t = utc(1_791_554_523);
        assert_eq!(t.iso(), "2026-10-09T14:02:03");
        assert_eq!(t.slot(), "09 Oct 2026  14:02");
        assert_eq!(utc(951_782_400).iso(), "2000-02-29T00:00:00");
        assert_eq!(utc(-1).iso(), "1969-12-31T23:59:59");
    }

    /// The system's zone is within a day of UTC, to the second.
    #[test]
    fn local_time_is_utc_moved_by_a_zone() {
        let t = local(UNIX_EPOCH + std::time::Duration::from_secs(1_791_554_523));
        assert_eq!(t.second, 3);
        assert!((8..=10).contains(&t.day) && t.month == 10 && t.year == 2026);
    }
}
