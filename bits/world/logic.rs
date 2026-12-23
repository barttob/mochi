//! What the clock says elsewhere, and how that compares with here.

use mochi_core::time::{LocalTime, length_words};

/// The time in a zone `offset` minutes ahead of UTC, when it is `now` here.
pub fn there(now: &LocalTime, offset: i32) -> LocalTime {
    LocalTime::from_epoch_seconds(utc(now) + i64::from(offset) * 60)
}

/// Unix seconds of a local time.
pub fn utc(now: &LocalTime) -> i64 {
    now.epoch_seconds() - i64::from(now.utc_offset_minutes) * 60
}

/// `Same time`, `8 h ahead`, `Tomorrow, 5 h 30 min ahead`.
pub fn compared(now: &LocalTime, offset: i32) -> String {
    let minutes = i64::from(offset) - i64::from(now.utc_offset_minutes);
    let difference = match minutes {
        0 => return "Same time".into(),
        ahead @ 1.. => format!("{} ahead", length_words(ahead * 60)),
        behind => format!("{} behind", length_words(-behind * 60)),
    };
    let day = |time: &LocalTime| time.epoch_seconds().div_euclid(86_400);
    match day(&there(now, offset)) - day(now) {
        0 => difference,
        1.. => format!("Tomorrow, {difference}"),
        _ => format!("Yesterday, {difference}"),
    }
}

/// Roughly whether the sun is up.
pub fn is_day(time: &LocalTime) -> bool {
    (6..18).contains(&time.hour)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_clocks() {
        let now = LocalTime { utc_offset_minutes: 60, ..LocalTime::on_date(2026, 12, 16, 22, 30).unwrap() };
        assert_eq!(there(&now, 540).to_iso(), "2026-12-17T06:30");
        assert_eq!(compared(&now, 540), "Tomorrow, 8 h ahead");
        assert_eq!(compared(&now, 60), "Same time");
        assert_eq!(compared(&now, -300), "6 h behind");
        let early = LocalTime { hour: 2, ..now };
        assert_eq!(compared(&early, -210), "Yesterday, 4 h 30 min behind");
        assert_eq!(compared(&early, 330), "4 h 30 min ahead");
    }
}
