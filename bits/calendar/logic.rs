//! Calendar arithmetic and words: which days to expand, how far away something is, and how a time reads.

use mochi_core::time::{self, LocalTime, LocaleNames};
use mochi_core::when;

use mochi_core::picture::short_time;

pub const DAY: i64 = 86_400;

/// A date as (year, month, day).
pub type Date = (u16, u8, u8);

pub fn date_of(t: &LocalTime) -> Date {
    (t.year, t.month, t.day)
}

/// `2026-12-24`, as `bit.<id>.day` takes it.
pub fn parse_day(text: &str) -> Option<Date> {
    LocalTime::from_iso(&format!("{}T00:00", text.trim())).map(|t| date_of(&t))
}

pub fn format_day((year, month, day): Date) -> String {
    format!("{year:04}-{month:02}-{day:02}")
}

/// Midnight starting `date`, on `now`'s clock.
pub fn midnight((year, month, day): Date, now: &LocalTime) -> LocalTime {
    let t = LocalTime::on_date(year, month, day, 0, 0).unwrap_or_default();
    LocalTime { utc_offset_minutes: now.utc_offset_minutes, ..t }
}

/// The seven days of the week `day` is in, starting on `first_weekday` (0 is Sunday).
pub fn week(day: Date, first_weekday: u8, now: &LocalTime) -> [Date; 7] {
    let day = midnight(day, now);
    let back = i64::from((day.weekday + 7 - first_weekday % 7) % 7);
    std::array::from_fn(|i| date_of(&day.plus_seconds((i as i64 - back) * DAY)))
}

/// The spans to expand repeating events over: the shown month and the week either side of today (which holds this
/// week, whichever day it starts on), joined when they touch.
pub fn windows(shown: (u16, u8), now: &LocalTime) -> Vec<(LocalTime, LocalTime)> {
    let (next_year, next_month) = time::step_month(shown.0, shown.1, 1);
    let month = (midnight((shown.0, shown.1, 1), now), midnight((next_year, next_month, 1), now));
    let today = now.start_of_day();
    let soon = (today.plus_seconds(-6 * DAY), today.plus_seconds(7 * DAY));
    let (first, second) = if month.0.epoch_seconds() <= soon.0.epoch_seconds() { (month, soon) } else { (soon, month) };
    if second.0.epoch_seconds() <= first.1.epoch_seconds() {
        let end = if first.1.epoch_seconds() >= second.1.epoch_seconds() { first.1 } else { second.1 };
        vec![(first.0, end)]
    } else {
        vec![first, second]
    }
}

/// Whole minutes until `start`, rounded up (0 once it is this minute, negative after).
pub fn minutes_until(start: &LocalTime, now: &LocalTime) -> i64 {
    (start.epoch_seconds() - now.epoch_seconds() + 59).div_euclid(60)
}

/// `Standup in 4 min`, or `Standup now`.
pub fn starting(summary: &str, minutes: i64) -> String {
    match minutes {
        ..=0 => format!("{summary} now"),
        _ => format!("{summary} in {minutes} min"),
    }
}

/// Whether a link opens an online meeting.
pub fn is_meeting(url: &str) -> bool {
    const MEETINGS: [&str; 6] =
        ["teams.microsoft.com", "teams.live.com", "zoom.us", "zoomgov.com", "meet.google.com", "webex.com"];
    let host = url.split("://").nth(1).unwrap_or(url).split(['/', '?']).next().unwrap_or_default();
    MEETINGS.iter().any(|m| host == *m || host.strip_suffix(m).is_some_and(|rest| rest.ends_with('.')))
}

/// `Join` for online meetings, `Open` for other links.
pub fn link_label(url: &str) -> &'static str {
    if is_meeting(url) { "Join" } else { "Open" }
}

/// `Today 17:00`, `Tomorrow 09:00`, `Friday 09:00` within a week, else `Thu 24 Dec 09:00` (with the year when it is
/// not this one).
pub fn describe(at: &LocalTime, now: &LocalTime, locale: &LocaleNames) -> String {
    let days = at.start_of_day().epoch_seconds().div_euclid(DAY) - now.start_of_day().epoch_seconds().div_euclid(DAY);
    let clock = short_time(at, locale);
    let weekday = usize::from(at.weekday % 7);
    match days {
        0 => format!("Today {clock}"),
        1 => format!("Tomorrow {clock}"),
        2..=6 => format!("{} {clock}", locale.days[weekday]),
        _ => {
            let month = &locale.months_short[usize::from(at.month.clamp(1, 12) - 1)];
            let year = if at.year == now.year { String::new() } else { format!(" {}", at.year) };
            format!("{} {} {month}{year} {clock}", locale.days_short[weekday], at.day)
        }
    }
}

/// What `reminders.add` would make of `draft`: `Tomorrow 17:00 · call Ana`, or a hint when no time is found.
pub fn preview(draft: &str, now: &LocalTime, locale: &LocaleNames) -> (String, bool) {
    match when::parse(draft, *now) {
        Some((at, text)) => (format!("{} · {text}", describe(&at, now, locale)), true),
        None => ("Add when, e.g. \"tomorrow 5pm\" or \"in 20 min\"".into(), false),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(iso: &str) -> LocalTime {
        LocalTime { utc_offset_minutes: 60, ..LocalTime::from_iso(iso).unwrap() }
    }

    #[test]
    fn describes_times_near_and_far() {
        let (now, locale) = (at("2026-12-16T10:30"), LocaleNames::english());
        assert_eq!(describe(&at("2026-12-16T17:00"), &now, &locale), "Today 17:00");
        assert_eq!(describe(&at("2026-12-17T09:05"), &now, &locale), "Tomorrow 09:05");
        assert_eq!(describe(&at("2026-12-18T09:00"), &now, &locale), "Friday 09:00");
        assert_eq!(describe(&at("2026-12-24T09:00"), &now, &locale), "Thu 24 Dec 09:00");
        assert_eq!(describe(&at("2027-01-01T00:00"), &now, &locale), "Fri 1 Jan 2027 00:00");
        assert_eq!(preview("call Ana tomorrow 5pm", &now, &locale), ("Tomorrow 17:00 · call Ana".into(), true));
        let american = LocaleNames { short_time: "h:mm tt".into(), ..LocaleNames::english() };
        assert_eq!(describe(&at("2026-12-16T17:00"), &now, &american), "Today 5:00 PM");
        assert!(!preview("call Ana", &now, &locale).1);
    }

    #[test]
    fn counts_minutes_up() {
        let now = at("2026-12-16T10:30");
        assert_eq!(minutes_until(&at("2026-12-16T10:34"), &now), 4);
        assert_eq!(minutes_until(&now, &now), 0);
        assert_eq!(minutes_until(&at("2026-12-16T10:29"), &now), -1);
        let now = LocalTime { second: 30, ..now };
        assert_eq!(minutes_until(&at("2026-12-16T10:34"), &now), 4, "3½ minutes rounds up");
        assert_eq!(starting("Standup", 4), "Standup in 4 min");
        assert_eq!(starting("Standup", 0), "Standup now");
    }

    #[test]
    fn expands_the_month_and_the_next_days() {
        let now = at("2026-12-30T10:30");
        let iso = |w: Vec<(LocalTime, LocalTime)>| w.iter().map(|(a, b)| (a.to_iso(), b.to_iso())).collect::<Vec<_>>();
        let s = |t: &str| t.to_string();
        assert_eq!(iso(windows((2026, 12), &now)), [(s("2026-12-01T00:00"), s("2027-01-06T00:00"))]);
        assert_eq!(iso(windows((2027, 1), &now)), [(s("2026-12-24T00:00"), s("2027-02-01T00:00"))]);
        assert_eq!(
            iso(windows((2027, 3), &now)),
            [(s("2026-12-24T00:00"), s("2027-01-06T00:00")), (s("2027-03-01T00:00"), s("2027-04-01T00:00"))]
        );
        assert_eq!(windows((2026, 12), &now)[0].0.utc_offset_minutes, 60);
    }

    #[test]
    fn weeks_start_where_the_locale_says_and_cross_the_year() {
        let now = at("2026-12-30T10:30");
        let ends = |day, first| {
            let week = week(day, first, &now);
            (week[0], week[6])
        };
        assert_eq!(ends((2026, 12, 30), 1), ((2026, 12, 28), (2027, 1, 3)));
        assert_eq!(ends((2026, 12, 30), 0), ((2026, 12, 27), (2027, 1, 2)));
        assert_eq!(ends((2026, 12, 27), 1), ((2026, 12, 21), (2026, 12, 27)), "Sunday ends a Monday week");
        assert_eq!(ends((2026, 12, 27), 0).0, (2026, 12, 27));
    }

    #[test]
    fn reads_days_and_links() {
        assert_eq!(parse_day("2026-12-24"), Some((2026, 12, 24)));
        assert_eq!(parse_day("2026-02-30"), None);
        assert_eq!(format_day((2026, 1, 5)), "2026-01-05");
        assert_eq!(link_label("https://teams.microsoft.com/l/meetup-join/x"), "Join");
        assert_eq!(link_label("https://us02web.zoom.us/j/1?pwd=2"), "Join");
        assert_eq!(link_label("https://example.com/zoom.us"), "Open");
    }
}
