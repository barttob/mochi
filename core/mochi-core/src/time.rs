//! Wall-clock time as the Clock Bit shows it, and the locale's names for days and months.

/// Local date and time. `weekday` is 0 for Sunday, as Windows counts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LocalTime {
    pub year: u16,
    pub month: u8,
    pub day: u8,
    pub weekday: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
    /// Minutes the local clock is ahead of UTC (negative behind), e.g. 60 for Central European Time.
    pub utc_offset_minutes: i16,
}

impl LocalTime {
    /// Seconds since 1970-01-01 00:00 on the local clock (not UTC): for ordering and differences of local times.
    pub fn epoch_seconds(&self) -> i64 {
        let days = days_from_civil(i64::from(self.year), u32::from(self.month), u32::from(self.day));
        days * 86_400 + i64::from(self.hour) * 3600 + i64::from(self.minute) * 60 + i64::from(self.second.min(59))
    }

    /// The local time `seconds` after 1970-01-01 00:00, with its weekday.
    pub fn from_epoch_seconds(seconds: i64) -> Self {
        let (days, rest) = (seconds.div_euclid(86_400), seconds.rem_euclid(86_400));
        let (year, month, day) = civil_from_days(days);
        Self {
            year: year as u16,
            month: month as u8,
            day: day as u8,
            // 1970-01-01 was a Thursday.
            weekday: (days + 4).rem_euclid(7) as u8,
            hour: (rest / 3600) as u8,
            minute: (rest % 3600 / 60) as u8,
            second: (rest % 60) as u8,
            utc_offset_minutes: 0,
        }
    }

    /// This time moved by `seconds`, keeping its UTC offset.
    pub fn plus_seconds(&self, seconds: i64) -> Self {
        Self { utc_offset_minutes: self.utc_offset_minutes, ..Self::from_epoch_seconds(self.epoch_seconds() + seconds) }
    }

    /// The local time of `utc_seconds` (seconds since 1970-01-01 00:00 UTC) at this time's UTC offset.
    pub fn local_of_utc(&self, utc_seconds: i64) -> Self {
        let local = utc_seconds + i64::from(self.utc_offset_minutes) * 60;
        Self { utc_offset_minutes: self.utc_offset_minutes, ..Self::from_epoch_seconds(local) }
    }

    /// `hour:minute` on a date of the proleptic Gregorian calendar, with its weekday and no UTC offset; None when
    /// the date or time does not exist.
    pub fn on_date(year: u16, month: u8, day: u8, hour: u8, minute: u8) -> Option<Self> {
        let valid =
            (1..=12).contains(&month) && (1..=days_in_month(year, month)).contains(&day) && hour < 24 && minute < 60;
        valid.then(|| {
            let midnight = days_from_civil(i64::from(year), u32::from(month), u32::from(day)) * 86_400;
            Self::from_epoch_seconds(midnight + i64::from(hour) * 3600 + i64::from(minute) * 60)
        })
    }

    /// Midnight at the start of this day.
    pub fn start_of_day(&self) -> Self {
        Self { hour: 0, minute: 0, second: 0, ..*self }
    }

    /// `2026-12-17T17:05`, the form reminders are saved in (seconds are dropped).
    pub fn to_iso(&self) -> String {
        format!("{:04}-{:02}-{:02}T{:02}:{:02}", self.year, self.month, self.day, self.hour, self.minute)
    }

    /// Reads `to_iso`'s form, with or without `:ss`.
    pub fn from_iso(text: &str) -> Option<Self> {
        let (date, time) = text.trim().split_once('T')?;
        let mut d = date.split('-').map(str::parse::<u32>);
        let (year, month, day) = (d.next()?.ok()?, d.next()?.ok()?, d.next()?.ok()?);
        let mut t = time.split(':').map(str::parse::<u32>);
        let (hour, minute) = (t.next()?.ok()?, t.next()?.ok()?);
        let second = t.next().transpose().ok()?.unwrap_or(0);
        let valid = d.next().is_none()
            && t.next().is_none()
            && (1..=u32::from(u16::MAX)).contains(&year)
            && (1..=12).contains(&month)
            && (1..=days_in_month(year as u16, month as u8) as u32).contains(&day)
            && hour < 24
            && minute < 60
            && second < 60;
        valid.then(|| {
            let midnight = days_from_civil(i64::from(year), month, day) * 86_400;
            Self::from_epoch_seconds(midnight + i64::from(hour * 3600 + minute * 60 + second))
        })
    }
}

pub fn is_leap_year(year: u16) -> bool {
    (year.is_multiple_of(4) && !year.is_multiple_of(100)) || year.is_multiple_of(400)
}

pub fn days_in_month(year: u16, month: u8) -> u8 {
    match month {
        2 if is_leap_year(year) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// Day of the week, 0 for Sunday (Sakamoto's method).
pub fn weekday(year: u16, month: u8, day: u8) -> u8 {
    const T: [u32; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    let y = u32::from(year) - u32::from(month < 3);
    ((y + y / 4 - y / 100 + y / 400 + T[usize::from(month - 1)] + u32::from(day)) % 7) as u8
}

/// The month `delta` months from `(year, month)`.
pub fn step_month(year: u16, month: u8, delta: i32) -> (u16, u8) {
    let index = i32::from(year) * 12 + i32::from(month) - 1 + delta;
    ((index.div_euclid(12)) as u16, (index.rem_euclid(12) + 1) as u8)
}

/// The month's days laid out in weeks starting at `first_weekday`: None for the blanks before the 1st.
pub fn month_cells(year: u16, month: u8, first_weekday: u8) -> Vec<Option<u8>> {
    let blanks = (weekday(year, month, 1) + 7 - first_weekday % 7) % 7;
    let mut cells = vec![None; usize::from(blanks)];
    cells.extend((1..=days_in_month(year, month)).map(Some));
    cells
}

/// Days from 1970-01-01 to a date of the proleptic Gregorian calendar (Howard Hinnant's algorithm).
fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let yoe = year - era * 400;
    let month = i64::from(month);
    let doy = (153 * (if month > 2 { month - 3 } else { month + 9 }) + 2) / 5 + i64::from(day) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(month <= 2), month, day)
}

/// `UTC+9`, `UTC+5:30`, `UTC-3`, `UTC`.
pub fn utc_offset(minutes: i32) -> String {
    let (sign, size) = (if minutes < 0 { '-' } else { '+' }, minutes.unsigned_abs());
    match (size / 60, size % 60) {
        (0, 0) => "UTC".to_string(),
        (hours, 0) => format!("UTC{sign}{hours}"),
        (hours, rest) => format!("UTC{sign}{hours}:{rest:02}"),
    }
}

/// The user's locale, read once from Windows. Day arrays start with Sunday.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocaleNames {
    pub days: [String; 7],
    pub days_short: [String; 7],
    pub months: [String; 12],
    pub months_short: [String; 12],
    /// Windows format pictures, e.g. `HH:mm` and `dd/MM/yyyy`.
    pub short_time: String,
    pub short_date: String,
    /// 0 for Sunday, 1 for Monday.
    pub first_weekday: u8,
}

impl LocaleNames {
    /// English names and ISO-style formats; used in tests and when Windows cannot be asked.
    pub fn english() -> Self {
        let s = |names: &[&str]| names.iter().map(|n| n.to_string()).collect::<Vec<_>>();
        let days = s(&["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"]);
        let months = s(&[
            "January",
            "February",
            "March",
            "April",
            "May",
            "June",
            "July",
            "August",
            "September",
            "October",
            "November",
            "December",
        ]);
        let short = |v: &[String]| v.iter().map(|n| n[..3].to_string()).collect::<Vec<_>>();
        Self {
            days_short: short(&days).try_into().expect("7 days"),
            days: days.try_into().expect("7 days"),
            months_short: short(&months).try_into().expect("12 months"),
            months: months.try_into().expect("12 months"),
            short_time: "HH:mm".into(),
            short_date: "yyyy-MM-dd".into(),
            first_weekday: 1,
        }
    }
}

/// A duration written `"500ms"`, `"30s"`, `"5m"` or `"1h"`, as mochi.toml writes them.
pub fn parse_duration(text: &str) -> Option<std::time::Duration> {
    let split = text.find(|c: char| !c.is_ascii_digit()).filter(|&i| i > 0)?;
    let number: u64 = text[..split].parse().ok()?;
    let seconds = |factor: u64| Some(std::time::Duration::from_secs(number.checked_mul(factor)?));
    match &text[split..] {
        "ms" => Some(std::time::Duration::from_millis(number)),
        "s" => seconds(1),
        "m" => seconds(60),
        "h" => seconds(3600),
        _ => None,
    }
}

/// How far a time zone is from UTC, now and after its next clock changes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ZoneOffsets {
    /// Its Windows key, such as `Tokyo Standard Time`.
    pub zone: String,
    /// Minutes ahead of UTC from each of these Unix times on, earliest first; never empty.
    pub offsets: Vec<(i64, i32)>,
}

impl ZoneOffsets {
    const DAY: i64 = 86_400;
    const DAYS: i64 = 400;

    /// Finds the changes in the 400 days after `now` by asking `offset_of` for the offset at a time; None when it does
    /// not know the zone.
    pub fn read(zone: &str, now: i64, offset_of: impl Fn(i64) -> Option<i32>) -> Option<Self> {
        let mut offsets = vec![(now, offset_of(now)?)];
        for day in 0..Self::DAYS {
            let (mut before, mut after) = (now + day * Self::DAY, now + (day + 1) * Self::DAY);
            let (old, new) = (offset_of(before)?, offset_of(after)?);
            if old == new {
                continue;
            }
            while after - before > 1 {
                let middle = before + (after - before) / 2;
                if offset_of(middle)? == old { before = middle } else { after = middle }
            }
            offsets.push((after, new));
        }
        Some(Self { zone: zone.to_string(), offsets })
    }

    /// The offset at a Unix time.
    pub fn at(&self, utc: i64) -> i32 {
        let next = self.offsets.partition_point(|(from, _)| *from <= utc);
        self.offsets[next.saturating_sub(1)].1
    }
}

/// The longest timer: a day, in seconds.
pub const LONGEST_TIMER: i64 = 24 * 3600;
/// How long a focus session may be, in seconds.
pub const FOCUS_LENGTHS: std::ops::RangeInclusive<i64> = 60..=4 * 3600;

/// Reads a length as people type it, in seconds: `90s`, `10 min`, `1h 30m`, `2 hours`, or a plain number of
/// minutes (`25`). Between a second and a day.
pub fn parse_length(text: &str) -> Option<i64> {
    let text: String = text.chars().filter(|c| !c.is_whitespace()).collect::<String>().to_ascii_lowercase();
    if !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit()) {
        let seconds = text.parse::<i64>().ok()?.checked_mul(60)?;
        return (1..=LONGEST_TIMER).contains(&seconds).then_some(seconds);
    }
    let mut total = 0i64;
    let mut rest = text.as_str();
    while !rest.is_empty() {
        let unit = rest.find(|c: char| !c.is_ascii_digit())?;
        let end = rest[unit..].find(|c: char| c.is_ascii_digit()).map_or(rest.len(), |i| unit + i);
        let factor = match &rest[unit..end] {
            "s" | "sec" | "secs" | "second" | "seconds" => 1,
            "m" | "min" | "mins" | "minute" | "minutes" => 60,
            "h" | "hr" | "hrs" | "hour" | "hours" => 3600,
            _ => return None,
        };
        total = total.checked_add(rest[..unit].parse::<i64>().ok()?.checked_mul(factor)?)?;
        rest = &rest[end..];
    }
    (1..=LONGEST_TIMER).contains(&total).then_some(total)
}

/// A length in words: `5 min`, `1 h 30 min`, `45 s`.
pub fn length_words(seconds: i64) -> String {
    let s = seconds.max(0);
    let parts = [(s / 3600, "h"), (s / 60 % 60, "min"), (s % 60, "s")];
    let text: Vec<String> = parts.iter().filter(|(n, _)| *n > 0).map(|(n, unit)| format!("{n} {unit}")).collect();
    if text.is_empty() { "0 s".into() } else { text.join(" ") }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn local_time_arithmetic() {
        let t = LocalTime {
            year: 2026,
            month: 12,
            day: 31,
            weekday: 4,
            hour: 23,
            minute: 59,
            second: 30,
            ..Default::default()
        };
        assert_eq!(LocalTime::from_epoch_seconds(t.epoch_seconds()), t);
        let warsaw = LocalTime { utc_offset_minutes: 60, ..t };
        assert_eq!(warsaw.local_of_utc(t.epoch_seconds()).hour, 0, "23:59 UTC is past midnight in Warsaw");
        assert_eq!(warsaw.plus_seconds(1).utc_offset_minutes, 60);
        let next = t.plus_seconds(45);
        assert_eq!((next.year, next.month, next.day, next.weekday, next.minute, next.second), (2027, 1, 1, 5, 0, 15));
        assert_eq!(LocalTime::from_epoch_seconds(0).weekday, 4, "1970-01-01 was a Thursday");
        let leap = LocalTime::from_iso("2028-02-29T08:05").unwrap();
        assert_eq!((leap.weekday, leap.to_iso()), (2, "2028-02-29T08:05".to_string()));
        assert_eq!(LocalTime::from_iso("2026-12-17T17:05:09").unwrap().second, 9);
        for bad in [
            "2027-02-29T00:00",
            "2026-13-01T00:00",
            "2026-12-17 17:05",
            "2026-12-17T24:00",
            "65536-01-01T00:00",
            "0000-01-01T00:00",
            "2026-12-17-1T00:00",
            "2026-12-17T00:00:00:00",
            "x",
        ] {
            assert_eq!(LocalTime::from_iso(bad), None, "{bad}");
        }
        assert_eq!(t.start_of_day().epoch_seconds() % 86_400, 0);
    }

    #[test]
    fn calendar_arithmetic() {
        assert_eq!(weekday(2026, 2, 1), 0);
        assert_eq!(weekday(2026, 12, 16), 3);
        assert_eq!(days_in_month(2024, 2), 29);
        assert_eq!(days_in_month(2100, 2), 28);
        assert!(is_leap_year(2000) && !is_leap_year(1900));
        assert_eq!(step_month(2026, 1, -1), (2025, 12));
        assert_eq!(step_month(2026, 12, 1), (2027, 1));
        assert_eq!(step_month(2026, 5, 0), (2026, 5));
        let christmas = LocalTime::on_date(2026, 12, 24, 9, 30).unwrap();
        assert_eq!((christmas.weekday, christmas.to_iso()), (4, "2026-12-24T09:30".to_string()));
        assert_eq!(LocalTime::on_date(2027, 2, 29, 9, 0), None);
        assert_eq!(LocalTime::on_date(2026, 12, 24, 24, 0), None);
    }

    #[test]
    fn month_grid_follows_first_weekday() {
        let sunday_first = month_cells(2026, 2, 0);
        assert_eq!(sunday_first[0], Some(1));
        assert_eq!(sunday_first.len(), 28);
        let monday_first = month_cells(2026, 2, 1);
        assert_eq!(&monday_first[..7], &[None, None, None, None, None, None, Some(1)]);
        assert_eq!(monday_first.last(), Some(&Some(28)));
    }

    #[test]
    fn finds_clock_changes_to_the_second() {
        let (spring, autumn) = (10_000_123, 25_000_001);
        let summer = |utc| Some(if (spring..autumn).contains(&utc) { 60 } else { 0 });
        let zone = ZoneOffsets::read("London", 1_000_000, summer).unwrap();
        assert_eq!(zone.offsets, [(1_000_000, 0), (spring, 60), (autumn, 0)]);
        assert_eq!([0, spring - 1, spring, autumn - 1, autumn].map(|utc| zone.at(utc)), [0, 0, 60, 60, 0]);
        assert_eq!(ZoneOffsets::read("Nowhere", 0, |_| None), None);
    }

    #[test]
    fn reads_lengths_as_typed() {
        for (text, seconds) in [
            ("90s", 90),
            ("5m", 300),
            ("10 min", 600),
            ("1 hour 30 minutes", 5400),
            ("1h30m", 5400),
            ("1m 30s", 90),
            ("25", 1500),
            (" 2H ", 7200),
            ("24h", LONGEST_TIMER),
        ] {
            assert_eq!(parse_length(text), Some(seconds), "{text}");
        }
        for bad in ["", "soon", "5x", "m5", "0", "0m", "1h30", "25h", "500ms", "-5", "1440m1s", "99999999999999999999h"]
        {
            assert_eq!(parse_length(bad), None, "{bad}");
        }
        assert_eq!([0, 45, 300, 5400].map(length_words), ["0 s", "45 s", "5 min", "1 h 30 min"]);
    }

    #[test]
    fn reads_durations() {
        assert_eq!(parse_duration("250ms"), Some(Duration::from_millis(250)));
        assert_eq!(parse_duration("30s"), Some(Duration::from_secs(30)));
        assert_eq!(parse_duration("5m"), Some(Duration::from_secs(300)));
        assert_eq!(parse_duration("1h"), Some(Duration::from_secs(3600)));
        for bad in ["", "s", "5", "5 s", "soon", "-1s", "1.5s"] {
            assert_eq!(parse_duration(bad), None, "{bad:?}");
        }
    }
}
