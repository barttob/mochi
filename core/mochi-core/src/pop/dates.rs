//! Pop's date answers: `today`, `next friday`, `in 3 weeks`, `today + 45 days`, `days until 2027-01-01`, `week`,
//! `unix 1700000000`, and the plain-words times reminders read (`tomorrow at 5pm`).

use super::Answer;
use crate::picture::{short_time, time_with_seconds};
use crate::time::{LocalTime, LocaleNames, days_in_month, step_month};
use crate::when;

const DAY: i64 = 86_400;
const WEEKDAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
const MONTHS: [&str; 12] = [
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
];
/// The most of any unit an amount may hold (`in 10000 days`), keeping dates within years 1..=9999.
const MOST: i64 = 100_000;

/// The answer to a date question in English words, worked out from `now` (the local time); None for text that is
/// not one (`notepad`). Times of day are written as `locale` has them.
pub fn answer(text: &str, now: LocalTime, locale: &LocaleNames) -> Option<Answer> {
    let text = text.trim().trim_end_matches('?').trim_end();
    let lower = text.to_lowercase();
    let tokens = tokens(&lower);
    let mut words: Vec<&str> = tokens.iter().map(String::as_str).collect();
    if let ["how", "many", rest @ ..] = words.as_slice() {
        words = rest.to_vec();
    }
    let today = day_of(now);
    let answer = match words.as_slice() {
        [] => return None,
        ["now"] | ["time"] | ["time", "now"] | ["current", "time"] | ["what", "time", "is", "it"] => {
            Some(clock_now(now, locale))
        }
        ["date"] | ["date", "today"] | ["today", "date"] | ["what", "day", "is", "it"] => {
            Some(date_answer(today, today))
        }
        ["week"] | ["week", "number" | "no" | "nr"] | ["this", "week"] | ["what", "week", "is", "it"] => {
            Some(week(today))
        }
        ["unix" | "timestamp" | "epoch"] | ["unix", "time" | "timestamp"] => Some(unix_now(now)),
        ["unix" | "timestamp" | "epoch", number] => from_unix(number, now, locale),
        ["days", "until" | "till" | "to" | "before", rest @ ..] => {
            whole(rest, today).map(|day| count(day - today, format!("until {}", long_date(day))))
        }
        ["days", "since" | "from" | "after", rest @ ..] => {
            whole(rest, today).map(|day| count(today - day, format!("since {}", long_date(day))))
        }
        ["in", rest @ ..] => shifted(rest, today, 1),
        [rest @ .., "ago"] => shifted(rest, today, -1),
        _ => None,
    };
    // Answers sit above every app, so a time alone (`evening`, `5pm`, `5 pm`) is not a question: a phrase needs a
    // day or an amount with it.
    let lone_clock = match words.as_slice() {
        [_] => true,
        [number, "am" | "pm"] => number.bytes().all(|b| b.is_ascii_digit() || b == b':'),
        _ => false,
    };
    answer
        .or_else(|| relative(&words, today))
        .or_else(|| expression(&words, today))
        .or_else(|| if lone_clock { None } else { phrase(text, now, locale) })
}

/// Words, `+`, `-`, and ISO dates kept whole.
fn tokens(text: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    for piece in text.split_whitespace() {
        let mut word = String::new();
        let mut rest = piece;
        while let Some(c) = rest.chars().next() {
            if word.is_empty()
                && let Some(length) = iso_length(rest)
            {
                tokens.push(rest[..length].to_string());
                rest = &rest[length..];
                continue;
            }
            rest = &rest[c.len_utf8()..];
            if c == '+' || c == '-' {
                if !word.is_empty() {
                    tokens.push(std::mem::take(&mut word));
                }
                tokens.push(c.to_string());
            } else if c != ',' {
                word.push(c);
            }
        }
        if !word.is_empty() {
            tokens.push(word);
        }
    }
    tokens
}

/// The length of a `yyyy-m-d` date at the start of `text`.
fn iso_length(text: &str) -> Option<usize> {
    let bytes = text.as_bytes();
    let digits = |from: usize| bytes[from.min(bytes.len())..].iter().take_while(|b| b.is_ascii_digit()).count();
    let year = digits(0);
    if year != 4 || bytes.get(4) != Some(&b'-') {
        return None;
    }
    let month = digits(5);
    if !(1..=2).contains(&month) || bytes.get(5 + month) != Some(&b'-') {
        return None;
    }
    let day = digits(6 + month);
    (1..=2).contains(&day).then_some(6 + month + day)
}

/// Days since 1970-01-01 of a local time's date.
fn day_of(time: LocalTime) -> i64 {
    time.start_of_day().epoch_seconds().div_euclid(DAY)
}

fn date_of(day: i64) -> LocalTime {
    LocalTime::from_epoch_seconds(day * DAY)
}

fn iso(day: i64) -> String {
    let t = date_of(day);
    format!("{:04}-{:02}-{:02}", t.year, t.month, t.day)
}

/// `Friday 1 January 2027`.
fn long_date(day: i64) -> String {
    let t = date_of(day);
    format!("{} {} {} {}", WEEKDAYS[usize::from(t.weekday)], t.day, MONTHS[usize::from(t.month - 1)], t.year)
}

/// `today`, `tomorrow`, `in 14 days (2 weeks)`, `3 days ago`.
fn from_today(days: i64) -> String {
    let weeks = if days % 7 == 0 && days.abs() >= 14 { format!(" ({} weeks)", days.abs() / 7) } else { String::new() };
    match days {
        0 => "today".to_string(),
        1 => "tomorrow".to_string(),
        -1 => "yesterday".to_string(),
        d if d > 0 => format!("in {d} days{weeks}"),
        d => format!("{} days ago{weeks}", -d),
    }
}

fn date_answer(day: i64, today: i64) -> Answer {
    Answer { title: long_date(day), subtitle: from_today(day - today), copy: iso(day) }
}

/// A number of days: `14 days`.
fn count(days: i64, subtitle: String) -> Answer {
    let unit = if days.abs() == 1 { "day" } else { "days" };
    Answer { title: format!("{days} {unit}"), subtitle, copy: days.to_string() }
}

fn clock_now(now: LocalTime, locale: &LocaleNames) -> Answer {
    let time = short_time(&now, locale);
    Answer { title: time.clone(), subtitle: long_date(day_of(now)), copy: time }
}

/// The ISO week: weeks start on Monday, and week 1 holds the year's first Thursday.
fn week(day: i64) -> Answer {
    let from_monday = i64::from((date_of(day).weekday + 6) % 7);
    let monday = day - from_monday;
    let thursday = date_of(monday + 3);
    let first = LocalTime::on_date(thursday.year, 1, 1, 0, 0).map_or(monday, day_of);
    let number = (monday + 3 - first) / 7 + 1;
    let short = |day: i64| {
        let t = date_of(day);
        format!("{} {} {}", WEEKDAYS[usize::from(t.weekday)], t.day, MONTHS[usize::from(t.month - 1)])
    };
    Answer {
        title: format!("Week {number}"),
        subtitle: format!("{} to {} {}", short(monday), short(monday + 6), date_of(monday + 6).year),
        copy: number.to_string(),
    }
}

fn unix_now(now: LocalTime) -> Answer {
    let seconds = now.epoch_seconds() - i64::from(now.utc_offset_minutes) * 60;
    Answer { title: seconds.to_string(), subtitle: "Unix time now".to_string(), copy: seconds.to_string() }
}

/// A Unix time in seconds (or milliseconds, when it has 13 digits or more) as a local date and time.
fn from_unix(number: &str, now: LocalTime, locale: &LocaleNames) -> Option<Answer> {
    let value: i64 = number.parse().ok()?;
    let seconds = if value.abs() >= 100_000_000_000 { value / 1000 } else { value };
    if !(0..=253_402_300_799).contains(&seconds) {
        return None;
    }
    let t = now.local_of_utc(seconds);
    Some(Answer {
        title: format!("{} {}", long_date(day_of(t)), time_with_seconds(&t, locale)),
        subtitle: format!("Unix {value}"),
        copy: format!("{} {:02}:{:02}:{:02}", iso(day_of(t)), t.hour, t.minute, t.second),
    })
}

/// How far a date moves: whole months (years are 12) and days.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Shift {
    months: i64,
    days: i64,
}

/// `3 days`, `a week`, `2 months`, `1 year`, `3d`: the shift read from word `i` on.
fn shift(words: &[&str], i: &mut usize) -> Option<Shift> {
    let first = *words.get(*i)?;
    let (number, unit, used) = match first {
        "a" | "an" | "one" => (1, *words.get(*i + 1)?, 2),
        _ => {
            let digits = first.bytes().take_while(u8::is_ascii_digit).count();
            let number: i64 = first[..digits].parse().ok().filter(|n| *n <= MOST)?;
            if digits == first.len() { (number, *words.get(*i + 1)?, 2) } else { (number, &first[digits..], 1) }
        }
    };
    let shift = match unit {
        "d" | "day" | "days" => Shift { days: number, months: 0 },
        "w" | "wk" | "wks" | "week" | "weeks" => Shift { days: number * 7, months: 0 },
        "mo" | "month" | "months" => Shift { days: 0, months: number },
        "y" | "yr" | "yrs" | "year" | "years" => Shift { days: 0, months: number * 12 },
        _ => return None,
    };
    *i += used;
    Some(shift)
}

/// `day` moved by `shift` forwards (`sign` 1) or back (-1); a day past the end of a shorter month becomes its last.
fn apply(day: i64, shift: Shift, sign: i64) -> Option<i64> {
    let t = date_of(day);
    let months = shift.months * sign;
    let year = i64::from(t.year) + (i64::from(t.month) - 1 + months).div_euclid(12);
    if !(1..=9999).contains(&year) {
        return None;
    }
    let (year, month) = step_month(t.year, t.month, i32::try_from(months).ok()?);
    let date = LocalTime::on_date(year, month, t.day.min(days_in_month(year, month)), 0, 0)?;
    let moved = day_of(date) + shift.days * sign;
    (moved.abs() <= 3_000_000).then_some(moved)
}

/// A day named by itself: `today`, `tomorrow`, `yesterday`, `2027-01-01`, `friday`, `next friday`, `last friday`.
fn term(words: &[&str], i: &mut usize, today: i64) -> Option<i64> {
    let word = *words.get(*i)?;
    let this = i64::from(date_of(today).weekday);
    let (day, used) = match word {
        "today" => (today, 1),
        "tomorrow" | "tmrw" => (today + 1, 1),
        "yesterday" => (today - 1, 1),
        "next" | "this" | "last" | "on" => {
            let weekday = weekday(words.get(*i + 1)?, true)?;
            let ahead = (weekday - this).rem_euclid(7);
            let day = match word {
                "next" if ahead == 0 => today + 7,
                "last" => today - (this - weekday - 1).rem_euclid(7) - 1,
                _ => today + ahead,
            };
            (day, 2)
        }
        _ if iso_length(word) == Some(word.len()) => {
            let mut parts = word.split('-').map(str::parse::<u16>);
            let (year, month, day) = (parts.next()?.ok()?, parts.next()?.ok()?, parts.next()?.ok()?);
            (day_of(LocalTime::on_date(year, u8::try_from(month).ok()?, u8::try_from(day).ok()?, 0, 0)?), 1)
        }
        _ => (today + (weekday(word, false)? - this).rem_euclid(7), 1),
    };
    *i += used;
    Some(day)
}

/// A weekday by name, 0 for Sunday; three-letter names only when `short` (after `next`), as `sat` and `sun` are words.
fn weekday(word: &str, short: bool) -> Option<i64> {
    let index = WEEKDAYS.iter().position(|d| d.eq_ignore_ascii_case(word)).or_else(|| {
        (short && (3..=5).contains(&word.len()))
            .then(|| WEEKDAYS.iter().position(|d| d.to_ascii_lowercase().starts_with(word)))
            .flatten()
    })?;
    Some(index as i64)
}

/// `in 3 weeks` (`sign` 1) or `3 days ago` (-1): `words` is the amount alone.
fn shifted(words: &[&str], today: i64, sign: i64) -> Option<Answer> {
    let mut i = 0;
    let shift = shift(words, &mut i)?;
    (i == words.len()).then(|| apply(today, shift, sign)).flatten().map(|day| date_answer(day, today))
}

/// A day and any shifts after it: `today + 45 days - 1 week`.
fn sum(words: &[&str], i: &mut usize, today: i64) -> Option<i64> {
    let mut day = term(words, i, today)?;
    while let Some(sign) = words.get(*i).and_then(|w| match *w {
        "+" => Some(1),
        "-" => Some(-1),
        _ => None,
    }) {
        let mut next = *i + 1;
        let Some(shift) = shift(words, &mut next) else { break };
        day = apply(day, shift, sign)?;
        *i = next;
    }
    Some(day)
}

/// A day taking all of `words`.
fn whole(words: &[&str], today: i64) -> Option<i64> {
    let mut i = 0;
    let day = sum(words, &mut i, today)?;
    (i == words.len()).then_some(day)
}

/// `3 weeks from today`, `2 days after 2027-01-01`, `10 days before friday`.
fn relative(words: &[&str], today: i64) -> Option<Answer> {
    let mut i = 0;
    let shift = shift(words, &mut i)?;
    let sign = match *words.get(i)? {
        "from" | "after" => 1,
        "before" => -1,
        _ => return None,
    };
    let day = apply(whole(&words[i + 1..], today)?, shift, sign)?;
    Some(date_answer(day, today))
}

/// A day (`today + 45 days`), or the days between two (`2027-03-01 - today`).
fn expression(words: &[&str], today: i64) -> Option<Answer> {
    let mut i = 0;
    let first = sum(words, &mut i, today)?;
    if i == words.len() {
        return Some(date_answer(first, today));
    }
    if words[i] != "-" {
        return None;
    }
    let second = whole(&words[i + 1..], today)?;
    Some(count(first - second, format!("from {} to {}", long_date(second), long_date(first))))
}

/// A whole text that reminders would read as a time (`tomorrow at 5pm`, `in 2 hours`).
fn phrase(text: &str, now: LocalTime, locale: &LocaleNames) -> Option<Answer> {
    const MARK: &str = "mochi";
    let (at, rest) = when::parse(&format!("{MARK} {text}"), now)?;
    if rest != MARK {
        return None;
    }
    Some(Answer {
        title: format!("{} {}", long_date(day_of(at)), short_time(&at, locale)),
        subtitle: duration(at.epoch_seconds() - now.epoch_seconds()),
        copy: at.to_iso(),
    })
}

/// `in 2 h 5 min`, `in 3 days 4 h`, `1 h ago`, `now`: the two largest units.
fn duration(seconds: i64) -> String {
    let size = seconds.abs() / 60;
    let parts = [(size / 1440, "day"), (size / 60 % 24, "h"), (size % 60, "min")];
    let words: Vec<String> = parts
        .iter()
        .skip_while(|(n, _)| *n == 0)
        .take(2)
        .filter(|(n, _)| *n > 0)
        .map(|(n, unit)| match *unit {
            "day" if *n != 1 => format!("{n} days"),
            _ => format!("{n} {unit}"),
        })
        .collect();
    match (words.is_empty(), seconds > 0) {
        (true, _) => "now".to_string(),
        (false, true) => format!("in {}", words.join(" ")),
        (false, false) => format!("{} ago", words.join(" ")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Friday 18 December 2026, 14:30, an hour ahead of UTC.
    fn now() -> LocalTime {
        LocalTime { utc_offset_minutes: 60, ..LocalTime::on_date(2026, 12, 18, 14, 30).unwrap() }
    }

    fn ask(text: &str) -> Answer {
        answer(text, now(), &LocaleNames::english()).unwrap_or_else(|| panic!("{text} should be answered"))
    }

    #[test]
    fn times_are_written_as_windows_has_them() {
        let american = LocaleNames { short_time: "h:mm tt".into(), ..LocaleNames::english() };
        let ask = |text: &str| answer(text, now(), &american).unwrap();
        assert_eq!((ask("now").title.as_str(), ask("now").copy.as_str()), ("2:30 PM", "2:30 PM"));
        assert_eq!(ask("tomorrow at 5pm").title, "Saturday 19 December 2026 5:00 PM");
        let unix = ask("unix 1700000000");
        assert_eq!(unix.title, "Tuesday 14 November 2023 11:13:20 PM");
        assert_eq!(unix.copy, "2023-11-14 23:13:20", "copied for other programs to read");
    }

    fn copy(text: &str) -> String {
        ask(text).copy
    }

    #[test]
    fn days_by_name() {
        let today = ask("today");
        assert_eq!((today.title.as_str(), today.subtitle.as_str()), ("Friday 18 December 2026", "today"));
        assert_eq!(copy("date"), "2026-12-18");
        assert_eq!(copy("tomorrow"), "2026-12-19");
        assert_eq!(copy("Yesterday"), "2026-12-17");
        assert_eq!(copy("monday"), "2026-12-21");
        assert_eq!(copy("friday"), "2026-12-18");
        assert_eq!(copy("next friday"), "2026-12-25");
        assert_eq!(copy("next tue"), "2026-12-22");
        assert_eq!(copy("last friday"), "2026-12-11");
        assert_eq!(copy("last monday"), "2026-12-14");
    }

    #[test]
    fn days_moved_by_amounts() {
        let in_three_weeks = ask("in 3 weeks");
        assert_eq!(in_three_weeks.copy, "2027-01-08");
        assert_eq!(in_three_weeks.subtitle, "in 21 days (3 weeks)");
        assert_eq!(copy("3 days ago"), "2026-12-15");
        assert_eq!(copy("in a month"), "2027-01-18");
        assert_eq!(copy("today + 45 days"), "2027-02-01");
        assert_eq!(copy("today-2 weeks"), "2026-12-04");
        assert_eq!(copy("today + 1 year"), "2027-12-18");
        assert_eq!(copy("2027-01-31 + 1 month"), "2027-02-28");
        assert_eq!(copy("2 weeks from tomorrow"), "2027-01-02");
    }

    #[test]
    fn iso_dates_and_counts() {
        let new_year = ask("2027-01-01");
        assert_eq!(new_year.title, "Friday 1 January 2027");
        assert_eq!(new_year.subtitle, "in 14 days (2 weeks)");
        let until = ask("days until 2027-01-01");
        assert_eq!((until.title.as_str(), until.copy.as_str()), ("14 days", "14"));
        assert_eq!(copy("how many days since 2026-01-01"), "351");
        assert_eq!(copy("2027-03-01 - today"), "73");
    }

    #[test]
    fn clock_week_and_unix() {
        assert_eq!(ask("now").title, "14:30");
        assert_eq!(ask("time").subtitle, "Friday 18 December 2026");
        let week = ask("week number");
        assert_eq!((week.title.as_str(), week.copy.as_str()), ("Week 51", "51"));
        assert_eq!(week.subtitle, "Monday 14 December to Sunday 20 December 2026");
        let new_year = LocalTime::on_date(2027, 1, 1, 0, 0).unwrap();
        assert_eq!(answer("week", new_year, &LocaleNames::english()).unwrap().copy, "53");
        assert_eq!(copy("unix"), (LocalTime::on_date(2026, 12, 18, 13, 30).unwrap().epoch_seconds()).to_string());
        let unix = ask("unix 1700000000");
        assert_eq!(unix.title, "Tuesday 14 November 2023 23:13:20");
        assert_eq!(unix.copy, "2023-11-14 23:13:20");
        assert_eq!(copy("timestamp 1700000000000"), "2023-11-14 23:13:20");
    }

    #[test]
    fn time_phrases_from_reminders() {
        let answer = ask("tomorrow at 5pm");
        assert_eq!(answer.title, "Saturday 19 December 2026 17:00");
        assert_eq!(answer.subtitle, "in 1 day 2 h");
        assert_eq!(answer.copy, "2026-12-19T17:00");
        assert_eq!(ask("in 2 hours").subtitle, "in 2 h");
    }

    #[test]
    fn other_words_give_none() {
        for text in [
            "notepad",
            "",
            "42",
            "visual studio code",
            "in 3 bananas",
            "today + bananas",
            "sat",
            "evening",
            "morning",
            "noon",
            "tonight",
            "5pm",
            "5 pm",
            "17:30",
        ] {
            assert_eq!(answer(text, now(), &LocaleNames::english()), None, "{text}");
        }
    }
}
