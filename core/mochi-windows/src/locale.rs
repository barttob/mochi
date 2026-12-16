//! The user's local time and the locale's names and formats.

use mochi_core::time::{LocalTime, LocaleNames};
use windows::Win32::Globalization::{
    GetLocaleInfoEx, LOCALE_IFIRSTDAYOFWEEK, LOCALE_RETURN_NUMBER, LOCALE_SABBREVDAYNAME1, LOCALE_SABBREVMONTHNAME1,
    LOCALE_SDAYNAME1, LOCALE_SMONTHNAME1, LOCALE_SSHORTDATE, LOCALE_SSHORTTIME,
};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::core::PCWSTR;

/// One string of the user's default locale; None when Windows has none.
fn info(lctype: u32) -> Option<String> {
    let mut buffer = [0u16; 128];
    // A null locale name means the user's default locale.
    let len = unsafe { GetLocaleInfoEx(PCWSTR::null(), lctype, Some(&mut buffer)) };
    // The length counts the terminating null.
    (len > 1).then(|| String::from_utf16_lossy(&buffer[..len as usize - 1]))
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

#[cfg(test)]
mod tests {
    use super::*;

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
