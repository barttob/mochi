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
