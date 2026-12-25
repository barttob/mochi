//! The user's local time, other time zones' offsets, and the locale's names and formats.

use std::sync::LazyLock;

use mochi_core::time::{LocalTime, LocaleNames};
use windows::Win32::Foundation::{ERROR_SUCCESS, FILETIME, SYSTEMTIME};
use windows::Win32::Globalization::{
    GetLocaleInfoEx, LOCALE_IFIRSTDAYOFWEEK, LOCALE_RETURN_NUMBER, LOCALE_SABBREVDAYNAME1, LOCALE_SABBREVMONTHNAME1,
    LOCALE_SDAYNAME1, LOCALE_SINTLSYMBOL, LOCALE_SMONTHNAME1, LOCALE_SNAME, LOCALE_SSHORTDATE, LOCALE_SSHORTTIME,
};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::System::Time::{
    DYNAMIC_TIME_ZONE_INFORMATION, EnumDynamicTimeZoneInformation, FileTimeToSystemTime, SystemTimeToFileTime,
    SystemTimeToTzSpecificLocalTimeEx,
};
use windows::core::PCWSTR;

/// 100 ns ticks between 1601-01-01 (Windows' epoch) and 1970-01-01.
const UNIX_EPOCH_TICKS: i64 = 116_444_736_000_000_000;
const TICKS_PER_SECOND: i64 = 10_000_000;

/// One string of the user's default locale; None when Windows has none.
fn info(lctype: u32) -> Option<String> {
    let mut buffer = [0u16; 128];
    // A null locale name means the user's default locale.
    let len = unsafe { GetLocaleInfoEx(PCWSTR::null(), lctype, Some(&mut buffer)) };
    // The length counts the terminating null.
    (len > 1).then(|| String::from_utf16_lossy(&buffer[..len as usize - 1]))
}

/// The user's language and region, such as `en-GB`.
pub fn tag() -> String {
    info(LOCALE_SNAME).unwrap_or_else(|| "en-GB".into())
}

/// The code of the money the user's region uses, such as `PLN`.
pub fn currency() -> String {
    info(LOCALE_SINTLSYMBOL).map(|code| code.chars().take(3).collect()).unwrap_or_else(|| "EUR".into())
}

/// The user's day and month names, time and date formats and first day of the week. Anything Windows cannot
/// answer keeps its English value.
pub fn names() -> LocaleNames {
    let mut names = LocaleNames::english();
    for (day, (name, short)) in names.days.iter_mut().zip(names.days_short.iter_mut()).enumerate() {
        // Windows numbers day names from Monday; LocaleNames starts with Sunday.
        let windows_day = (day as u32 + 6) % 7;
        if let Some(text) = info(LOCALE_SDAYNAME1 + windows_day) {
            *name = text;
        }
        if let Some(text) = info(LOCALE_SABBREVDAYNAME1 + windows_day) {
            *short = text;
        }
    }
    for (month, (name, short)) in names.months.iter_mut().zip(names.months_short.iter_mut()).enumerate() {
        if let Some(text) = info(LOCALE_SMONTHNAME1 + month as u32) {
            *name = text;
        }
        if let Some(text) = info(LOCALE_SABBREVMONTHNAME1 + month as u32) {
            *short = text;
        }
    }
    if let Some(text) = info(LOCALE_SSHORTTIME) {
        names.short_time = text;
    }
    if let Some(text) = info(LOCALE_SSHORTDATE) {
        names.short_date = text;
    }
    let mut number = [0u16; 2];
    let lctype = LOCALE_IFIRSTDAYOFWEEK | LOCALE_RETURN_NUMBER;
    if unsafe { GetLocaleInfoEx(PCWSTR::null(), lctype, Some(&mut number)) } == 2 {
        // Windows counts 0 for Monday to 6 for Sunday; LocaleNames counts 0 for Sunday.
        let windows_day = u32::from(number[0]) | (u32::from(number[1]) << 16);
        if windows_day < 7 {
            names.first_weekday = ((windows_day + 1) % 7) as u8;
        }
    }
    names
}

/// The local date and time, to the second.
pub fn now() -> LocalTime {
    now_with_millis().0
}

/// The local date and time with its UTC offset, and the milliseconds into the current second.
pub fn now_with_millis() -> (LocalTime, u16) {
    let utc = unsafe { windows::Win32::System::SystemInformation::GetSystemTime() };
    let t = unsafe { GetLocalTime() };
    let read = |t: &windows::Win32::Foundation::SYSTEMTIME| LocalTime {
        year: t.wYear,
        month: t.wMonth as u8,
        day: t.wDay as u8,
        weekday: t.wDayOfWeek as u8,
        hour: t.wHour as u8,
        minute: t.wMinute as u8,
        second: t.wSecond as u8,
        utc_offset_minutes: 0,
    };
    // Offsets are whole quarter hours; rounding absorbs a second boundary between the two reads.
    let difference = read(&t).epoch_seconds() - read(&utc).epoch_seconds();
    let offset = ((difference as f64 / 900.0).round() * 15.0) as i16;
    (LocalTime { utc_offset_minutes: offset, ..read(&t) }, t.wMilliseconds)
}

/// Seconds since 1970-01-01 UTC.
pub fn utc_now_seconds() -> i64 {
    match std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH) {
        Ok(since) => since.as_secs() as i64,
        Err(before) => -(before.duration().as_secs() as i64),
    }
}

/// Every time zone Windows knows, read once.
static ZONES: LazyLock<Vec<DYNAMIC_TIME_ZONE_INFORMATION>> = LazyLock::new(|| {
    let mut zones = Vec::new();
    loop {
        let mut zone = DYNAMIC_TIME_ZONE_INFORMATION::default();
        // Indexes run from 0 until Windows answers ERROR_NO_MORE_ITEMS.
        if unsafe { EnumDynamicTimeZoneInformation(zones.len() as u32, &mut zone) } != ERROR_SUCCESS.0 {
            return zones;
        }
        zones.push(zone);
    }
});

/// Local time minus UTC, in minutes, in the Windows time zone `zone` (its key, such as `Tokyo Standard Time` or
/// `UTC`) at `utc_seconds` since 1970, daylight saving included; None for a zone Windows does not know.
pub fn zone_offset_minutes(zone: &str, utc_seconds: i64) -> Option<i32> {
    let info = ZONES.iter().find(|info| {
        let key = &info.TimeZoneKeyName;
        let end = key.iter().position(|&unit| unit == 0).unwrap_or(key.len());
        String::from_utf16_lossy(&key[..end]).eq_ignore_ascii_case(zone)
    })?;
    let ticks = utc_seconds.checked_mul(TICKS_PER_SECOND)?.checked_add(UNIX_EPOCH_TICKS)?;
    let ticks = u64::try_from(ticks).ok()?;
    let utc_file = FILETIME { dwLowDateTime: ticks as u32, dwHighDateTime: (ticks >> 32) as u32 };
    let mut utc = SYSTEMTIME::default();
    unsafe { FileTimeToSystemTime(&utc_file, &mut utc) }.ok()?;
    let mut local = SYSTEMTIME::default();
    unsafe { SystemTimeToTzSpecificLocalTimeEx(Some(info), &utc, &mut local) }.ok()?;
    let mut local_file = FILETIME::default();
    unsafe { SystemTimeToFileTime(&local, &mut local_file) }.ok()?;
    let local_ticks = (u64::from(local_file.dwHighDateTime) << 32) | u64::from(local_file.dwLowDateTime);
    let difference = local_ticks as i64 - ticks as i64;
    Some((difference / (60 * TICKS_PER_SECOND)) as i32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_zone_offsets() {
        let now = utc_now_seconds();
        assert!(now > 1_700_000_000, "after November 2023");
        assert_eq!(zone_offset_minutes("UTC", now), Some(0));
        assert_eq!(zone_offset_minutes("Tokyo Standard Time", now), Some(540));
        assert_eq!(zone_offset_minutes("tokyo standard time", 0), Some(540));
        // London: 2026-01-15 is winter time, 2026-07-15 summer time.
        assert_eq!(zone_offset_minutes("GMT Standard Time", 1_768_435_200), Some(0));
        assert_eq!(zone_offset_minutes("GMT Standard Time", 1_784_073_600), Some(60));
        assert_eq!(zone_offset_minutes("India Standard Time", now), Some(330));
        assert_eq!(zone_offset_minutes("Nowhere Standard Time", now), None);
    }

    #[test]
    fn knows_every_zone_pop_names() {
        let now = utc_now_seconds();
        let unknown: Vec<&str> = mochi_core::pop::zones::ZONES
            .iter()
            .map(|(_, key)| *key)
            .filter(|key| zone_offset_minutes(key, now).is_none())
            .collect();
        assert!(unknown.is_empty(), "unknown zones: {unknown:?}");
    }

    #[test]
    fn reads_names_and_formats() {
        let names = names();
        assert!(names.days.iter().chain(&names.days_short).all(|n| !n.is_empty()));
        assert!(names.months.iter().chain(&names.months_short).all(|n| !n.is_empty()));
        assert!(!names.short_time.is_empty() && !names.short_date.is_empty());
        assert!(names.first_weekday < 7);
    }

    #[test]
    fn reads_the_time() {
        let (time, millis) = now_with_millis();
        assert!((1..=12).contains(&time.month) && (1..=31).contains(&time.day));
        assert!(time.weekday < 7 && time.hour < 24 && time.minute < 60 && time.second < 61);
        assert!(millis < 1000);
    }
}
