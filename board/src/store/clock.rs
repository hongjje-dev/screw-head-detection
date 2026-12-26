//! 날짜와 시각 값(마이크로초까지).
//! 더하기와 빼기, 기록에 쓰는 여러 글자 모양, 보드의 지금 시각을 준다.

use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DateTime {
    pub year: i32,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
    pub micro: u32,
}

const DAY_US: i64 = 86_400_000_000;

fn days_from_civil(y: i32, m: u32, d: u32) -> i64 {
    let y = y as i64 - (m <= 2) as i64;
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m as i64 + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn civil_from_days(z: i64) -> (i32, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    ((yoe + era * 400 + (m <= 2) as i64) as i32, m, d)
}

fn month_days(y: i32, m: u32) -> u32 {
    match m {
        2 if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

impl DateTime {
    pub fn new(year: i32, month: u32, day: u32, hour: u32, minute: u32, second: u32, micro: u32) -> Option<DateTime> {
        let ok = (1..=9999).contains(&year) && (1..=12).contains(&month) && day >= 1 && day <= month_days(year, month) && hour < 24 && minute < 60 && second < 60 && micro < 1_000_000;
        ok.then_some(DateTime { year, month, day, hour, minute, second, micro })
    }

    pub fn to_micros(self) -> i64 {
        days_from_civil(self.year, self.month, self.day) * DAY_US + ((self.hour as i64 * 60 + self.minute as i64) * 60 + self.second as i64) * 1_000_000 + self.micro as i64
    }

    pub fn from_micros(us: i64) -> DateTime {
        let (days, rest) = (us.div_euclid(DAY_US), us.rem_euclid(DAY_US));
        let (year, month, day) = civil_from_days(days);
        let secs = rest / 1_000_000;
        DateTime { year, month, day, hour: (secs / 3600) as u32, minute: (secs / 60 % 60) as u32, second: (secs % 60) as u32, micro: (rest % 1_000_000) as u32 }
    }

    pub fn add_micros(self, us: i64) -> DateTime {
        DateTime::from_micros(self.to_micros() + us)
    }

    pub fn minus(self, other: DateTime) -> i64 {
        self.to_micros() - other.to_micros()
    }

    pub fn compact(self) -> String {
        format!("{:04}{:02}{:02}-{:02}{:02}{:02}", self.year, self.month, self.day, self.hour, self.minute, self.second)
    }

    pub fn day_name(self) -> String {
        format!("{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }

    pub fn iso_seconds(self) -> String {
        format!("{}T{:02}:{:02}:{:02}", self.day_name(), self.hour, self.minute, self.second)
    }

    pub fn bad_stamp(self) -> String {
        self.compact().replace('-', "_")
    }

    pub fn now_local() -> DateTime {
        let mut ts = libc::timespec { tv_sec: 0, tv_nsec: 0 };
        let mut tm: libc::tm = unsafe { std::mem::zeroed() };
        unsafe {
            libc::clock_gettime(libc::CLOCK_REALTIME, &mut ts);
            libc::localtime_r(&ts.tv_sec, &mut tm);
        }
        DateTime {
            year: tm.tm_year + 1900,
            month: (tm.tm_mon + 1) as u32,
            day: tm.tm_mday as u32,
            hour: tm.tm_hour as u32,
            minute: tm.tm_min as u32,
            second: tm.tm_sec.min(59) as u32,
            micro: (ts.tv_nsec / 1000) as u32,
        }
    }
}

impl fmt::Display for DateTime {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {:02}:{:02}:{:02}", self.day_name(), self.hour, self.minute, self.second)?;
        if self.micro != 0 {
            write!(f, ".{:06}", self.micro)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dt(y: i32, mo: u32, d: u32, h: u32, mi: u32, s: u32, us: u32) -> DateTime {
        DateTime::new(y, mo, d, h, mi, s, us).unwrap()
    }

    #[test]
    fn micros_round_trip_across_years_and_leap_days() {
        for t in [dt(1970, 1, 1, 0, 0, 0, 0), dt(2024, 9, 20, 18, 15, 30, 408000), dt(2024, 2, 29, 23, 59, 59, 999999), dt(2000, 3, 1, 0, 0, 0, 1), dt(1, 1, 1, 0, 0, 0, 0), dt(9999, 12, 31, 23, 59, 59, 999999)] {
            assert_eq!(DateTime::from_micros(t.to_micros()), t);
        }
        assert_eq!(dt(1970, 1, 2, 0, 0, 0, 0).to_micros(), DAY_US);
        assert_eq!(dt(2026, 3, 1, 0, 0, 0, 0).add_micros(-1), dt(2026, 2, 28, 23, 59, 59, 999999));
        assert_eq!(dt(2024, 3, 1, 0, 0, 0, 0).add_micros(-DAY_US), dt(2024, 2, 29, 0, 0, 0, 0));
        assert_eq!(dt(2024, 12, 31, 23, 59, 59, 999500).add_micros(1000), dt(2025, 1, 1, 0, 0, 0, 500));
    }

    #[test]
    fn rejects_impossible_dates() {
        assert!(DateTime::new(2026, 2, 29, 0, 0, 0, 0).is_none());
        assert!(DateTime::new(2026, 4, 31, 0, 0, 0, 0).is_none());
        assert!(DateTime::new(2026, 1, 1, 24, 0, 0, 0).is_none());
        assert!(DateTime::new(2026, 1, 1, 0, 0, 60, 0).is_none());
        assert!(DateTime::new(0, 1, 1, 0, 0, 0, 0).is_none());
        assert!(DateTime::new(1900, 2, 29, 0, 0, 0, 0).is_none() && DateTime::new(2000, 2, 29, 0, 0, 0, 0).is_some());
    }

    #[test]
    fn formats_like_python_strftime() {
        let t = dt(2026, 1, 2, 3, 4, 5, 6000);
        assert_eq!(t.compact(), "20260102-030405");
        assert_eq!(t.day_name(), "2026-01-02");
        assert_eq!(t.iso_seconds(), "2026-01-02T03:04:05");
        assert_eq!(t.bad_stamp(), "20260102_030405");
        assert_eq!(t.to_string(), "2026-01-02 03:04:05.006000");
        assert_eq!(dt(2026, 1, 2, 3, 4, 5, 0).to_string(), "2026-01-02 03:04:05");
    }

    #[test]
    fn order_is_time_order() {
        assert!(dt(2026, 1, 2, 0, 0, 0, 0) > dt(2026, 1, 1, 23, 59, 59, 999999));
        assert_eq!(dt(2026, 1, 2, 0, 0, 1, 0).minus(dt(2026, 1, 1, 23, 59, 59, 0)), 2_000_000);
    }
}
