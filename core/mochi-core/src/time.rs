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

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::parse_duration;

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
