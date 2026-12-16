//! Reading when something should happen from plain English words, such as "call Ana tomorrow at 5pm".

use crate::time::LocalTime;

const DAY: i64 = 86_400;
const MONTHS: [&str; 12] = [
    "january",
    "february",
    "march",
    "april",
    "may",
    "june",
    "july",
    "august",
    "september",
    "october",
    "november",
    "december",
];
const WEEKDAYS: [&str; 7] = ["sunday", "monday", "tuesday", "wednesday", "thursday", "friday", "saturday"];

/// Finds a time written in plain words anywhere in `text` (`in 20 min`, `at 5pm`, `tomorrow`, `friday`, `on 24 dec`
/// …) and returns it with the rest of the text, filler such as `remind me to` removed. A day without a time means
/// 9:00; a time already past today without a day means tomorrow. The result keeps `now`'s UTC offset. None when no
/// time is named or no text is left.
pub fn parse(text: &str, now: LocalTime) -> Option<(LocalTime, String)> {
    let words: Vec<&str> = text.split_whitespace().collect();
    let keys: Vec<String> = words.iter().map(|w| key(w)).collect();
    let mut used = vec![false; words.len()];
    let mut found = Found::default();
    let mut i = 0;
    while i < keys.len() {
        match read(&keys, i, &mut found) {
            0 => i += 1,
            n => {
                used[i..i + n].fill(true);
                i += n;
            }
        }
    }
    // A leftover `on` or `at` belonged to the time that follows it.
    for j in 0..keys.len().saturating_sub(1) {
        if !used[j] && used[j + 1] && matches!(keys[j].as_str(), "on" | "at" | "by") {
            used[j] = true;
        }
    }
    let at = resolve(&found, now)?;
    let rest: Vec<&str> = words.iter().zip(&used).filter(|(_, used)| !**used).map(|(w, _)| *w).collect();
    let rest = tidy(&rest);
    (!rest.is_empty()).then_some((LocalTime { second: 0, utc_offset_minutes: now.utc_offset_minutes, ..at }, rest))
}

/// What the words said, before it is turned into one time.
#[derive(Default)]
struct Found {
    /// Seconds from now (`in 20 min`).
    relative: Option<i64>,
    day: Option<Day>,
    /// Hour, minute, and whether `am`/`pm` or a 24-hour hour made it unambiguous.
    time: Option<(u8, u8, bool)>,
    /// The hour a part of the day means (`morning` is 9).
    part: Option<u8>,
    /// `afternoon`, `evening` or `tonight`: an ambiguous hour below 12 is after noon.
    later: bool,
}

enum Day {
    /// Days from today: 0 today, 1 tomorrow.
    Offset(i64),
    /// The coming weekday (0 Sunday); `next` never means today.
    Weekday { weekday: u8, next: bool },
    /// A date; without a year, the next time it comes.
    Date { year: Option<u16>, month: u8, day: u8 },
}

/// A word for matching: lower case, without trailing punctuation.
fn key(word: &str) -> String {
    word.trim_end_matches([',', '.', '!', '?', ';', ':']).to_lowercase()
}

/// Reads a time phrase starting at word `i` into `found`; returns how many words it took (0: none).
fn read(keys: &[String], i: usize, found: &mut Found) -> usize {
    let word = keys[i].as_str();
    let next = keys.get(i + 1).map(String::as_str);
    match word {
        "in" => {
            if let Some((n, seconds)) = amount(&keys[i + 1..]) {
                found.relative = Some(found.relative.unwrap_or(0) + seconds);
                return 1 + n;
            }
            if next == Some("the")
                && let Some(n) = part(keys.get(i + 2).map(String::as_str), found)
            {
                return 2 + n;
            }
            0
        }
        "at" => match clock(&keys[i + 1..], true) {
            Some((n, time)) => {
                found.time = Some(time);
                1 + n
            }
            None => 0,
        },
        "on" => match weekday(next, true).map(|weekday| Day::Weekday { weekday, next: false }) {
            Some(day) => {
                found.day = Some(day);
                2
            }
            None => date(&keys[i + 1..], found).map_or(0, |n| 1 + n),
        },
        "next" => match weekday(next, true) {
            Some(weekday) => {
                found.day = Some(Day::Weekday { weekday, next: true });
                2
            }
            None => 0,
        },
        "this" => {
            if let Some(weekday) = weekday(next, true) {
                found.day = Some(Day::Weekday { weekday, next: false });
                return 2;
            }
            part(next, found).map_or(0, |n| 1 + n)
        }
        "today" => {
            found.day = Some(Day::Offset(0));
            1
        }
        "tomorrow" | "tmrw" => {
            found.day = Some(Day::Offset(1));
            1
        }
        "tonight" => {
            found.day = Some(Day::Offset(0));
            part(Some(word), found).unwrap_or(0)
        }
        _ => {
            if let Some(n) = part(Some(word), found) {
                return n;
            }
            if let Some(weekday) = weekday(Some(word), false) {
                found.day = Some(Day::Weekday { weekday, next: false });
                return 1;
            }
            if let Some((n, time)) = clock(&keys[i..], false) {
                found.time = Some(time);
                return n;
            }
            date(&keys[i..], found).unwrap_or(0)
        }
    }
}

/// `morning`, `afternoon`, `evening` or `tonight`.
fn part(word: Option<&str>, found: &mut Found) -> Option<usize> {
    let (hour, later) = match word? {
        "morning" => (9, false),
        "afternoon" => (14, true),
        "evening" => (18, true),
        "tonight" | "night" => (20, true),
        _ => return None,
    };
    found.part = Some(hour);
    found.later = later;
    Some(1)
}

/// `20 min`, `an hour`, `2h`, `3 days`: words taken and seconds.
fn amount(keys: &[String]) -> Option<(usize, i64)> {
    let first = keys.first()?.as_str();
    let unit = |word: &str| -> Option<i64> {
        Some(match word {
            "m" | "min" | "mins" | "minute" | "minutes" => 60,
            "h" | "hr" | "hrs" | "hour" | "hours" => 3600,
            "d" | "day" | "days" => DAY,
            "w" | "week" | "weeks" => 7 * DAY,
            _ => return None,
        })
    };
    let number = match first {
        "a" | "an" | "one" => Some(1),
        _ => first.parse::<i64>().ok().filter(|n| (0..=100_000).contains(n)),
    };
    if let Some(number) = number {
        return Some((2, number * unit(keys.get(1)?)?));
    }
    let split = first.find(|c: char| !c.is_ascii_digit()).filter(|&s| s > 0)?;
    let number: i64 = first[..split].parse().ok().filter(|n| (0..=100_000).contains(n))?;
    Some((1, number * unit(&first[split..])?))
}

/// `5pm`, `5 pm`, `5:30 pm`, `17:00`, `noon`, `midnight`, and a bare hour (`5`) when `after_at`: words taken and
/// (hour, minute, unambiguous).
fn clock(keys: &[String], after_at: bool) -> Option<(usize, (u8, u8, bool))> {
    let first = keys.first()?.as_str();
    match first {
        "noon" | "midday" => return Some((1, (12, 0, true))),
        "midnight" => return Some((1, (0, 0, true))),
        _ => {}
    }
    let meridiem = |word: &str| match word {
        "am" | "a.m" => Some(false),
        "pm" | "p.m" => Some(true),
        _ => None,
    };
    let digits = first.trim_end_matches(|c: char| c.is_ascii_alphabetic() || c == '.');
    let (n, pm) = match meridiem(&first[digits.len()..]) {
        Some(pm) => (1, Some(pm)),
        None if digits.len() < first.len() => return None,
        None => match keys.get(1).and_then(|w| meridiem(w)) {
            Some(pm) => (2, Some(pm)),
            None => (1, None),
        },
    };
    let (hour, minute) = match digits.split_once(':') {
        Some((h, m)) if m.len() == 2 => (h.parse::<u8>().ok()?, m.parse::<u8>().ok()?),
        Some(_) => return None,
        None if pm.is_some() || after_at => (digits.parse::<u8>().ok()?, 0),
        None => return None,
    };
    if minute >= 60 || hour >= 24 || digits.len() > 5 {
        return None;
    }
    match pm {
        Some(pm) if (1..=12).contains(&hour) => Some((n, (hour % 12 + if pm { 12 } else { 0 }, minute, true))),
        Some(_) => None,
        None => Some((n, (hour, minute, hour == 0 || hour > 12))),
    }
}

/// A weekday name; abbreviations only when `short` (after `on`, `next` or `this`), since `sat` and `sun` are words.
fn weekday(word: Option<&str>, short: bool) -> Option<u8> {
    let word = word?;
    if let Some(i) = WEEKDAYS.iter().position(|d| *d == word) {
        return Some(i as u8);
    }
    if !short || word.len() < 3 {
        return None;
    }
    let extra = matches!(word, "tues" | "weds" | "thur" | "thurs");
    WEEKDAYS.iter().position(|d| (word.len() == 3 || extra) && d.starts_with(word)).map(|i| i as u8)
}

fn month(word: &str) -> Option<u8> {
    let word = if word == "sept" { "sep" } else { word };
    let index = MONTHS.iter().position(|m| *m == word || (word.len() == 3 && m.starts_with(word)))?;
    Some(index as u8 + 1)
}

/// `24`, `24th`, `1st`: a day of the month.
fn day_number(word: &str) -> Option<u8> {
    let digits = ["st", "nd", "rd", "th"].iter().find_map(|s| word.strip_suffix(s)).unwrap_or(word);
    let day: u8 = digits.parse().ok()?;
    (digits.len() <= 2 && (1..=31).contains(&day)).then_some(day)
}

fn year_number(word: Option<&String>) -> Option<u16> {
    word?.parse().ok().filter(|y| (1970..=9999).contains(y))
}

/// `2026-12-24`, `24 dec [2027]`, `dec 24[th] [2027]`: words taken.
fn date(keys: &[String], found: &mut Found) -> Option<usize> {
    let first = keys.first()?;
    let mut iso = first.split('-');
    if let (Some(y), Some(m), Some(d), None) = (iso.next(), iso.next(), iso.next(), iso.next()) {
        let (year, month, day) = (y.parse().ok()?, m.parse().ok()?, d.parse().ok()?);
        found.day = Some(Day::Date { year: Some(year), month, day });
        return Some(1);
    }
    let second = keys.get(1)?;
    let (month, day) = match (month(first), day_number(first)) {
        (Some(month), _) => (month, day_number(second)?),
        (_, Some(day)) => (month(second)?, day),
        _ => return None,
    };
    let year = year_number(keys.get(2));
    found.day = Some(Day::Date { year, month, day });
    Some(if year.is_some() { 3 } else { 2 })
}

/// The one time `found` describes, on `now`'s local clock.
fn resolve(found: &Found, now: LocalTime) -> Option<LocalTime> {
    let explicit =
        found.time.map(
            |(hour, minute, sure)| {
                if sure || !found.later || hour >= 12 { (hour, minute) } else { (hour + 12, minute) }
            },
        );
    let clock = explicit.or(found.part.map(|hour| (hour, 0)));
    let on =
        |date: LocalTime, (hour, minute): (u8, u8)| LocalTime::on_date(date.year, date.month, date.day, hour, minute);
    let past = |t: &LocalTime| t.epoch_seconds() <= now.epoch_seconds();
    if let Some(seconds) = found.relative {
        let base = now.plus_seconds(seconds);
        return match clock {
            Some(clock) => on(base, clock),
            None => Some(base),
        };
    }
    let Some(day) = &found.day else {
        let today = on(now, clock?)?;
        return Some(if past(&today) { today.plus_seconds(DAY) } else { today });
    };
    let clock = clock.unwrap_or((9, 0));
    match *day {
        Day::Offset(days) => on(now.plus_seconds(days * DAY), clock),
        Day::Weekday { weekday, next } => {
            let ahead = i64::from((weekday + 7 - now.weekday % 7) % 7);
            let ahead = if next && ahead == 0 { 7 } else { ahead };
            let t = on(now.plus_seconds(ahead * DAY), clock)?;
            Some(if ahead == 0 && past(&t) { t.plus_seconds(7 * DAY) } else { t })
        }
        Day::Date { year: Some(year), month, day } => LocalTime::on_date(year, month, day, clock.0, clock.1),
        Day::Date { year: None, month, day } => {
            // The next time this date comes: this year unless it has gone, or the next leap year for 29 February.
            let today = (now.year, now.month, now.day);
            (now.year..now.year.saturating_add(8))
                .filter_map(|year| LocalTime::on_date(year, month, day, clock.0, clock.1))
                .find(|t| (t.year, t.month, t.day) >= today)
        }
    }
}

/// Joins what is left and drops filler: a leading `remind me (to)` or `to`, and a stray `on`/`at` or punctuation at
/// either end.
fn tidy(words: &[&str]) -> String {
    let mut words = words;
    let is = |word: &str, wanted: &[&str]| wanted.contains(&key(word).as_str());
    if words.len() >= 2 && is(words[0], &["remind"]) && is(words[1], &["me"]) {
        words = &words[2..];
    }
    while let Some((first, rest)) = words.split_first()
        && is(first, &["to", "on", "at", "that"])
    {
        words = rest;
    }
    while let Some((last, rest)) = words.split_last()
        && is(last, &["to", "on", "at", "in", "by"])
    {
        words = rest;
    }
    words.join(" ").trim_matches(|c: char| c.is_whitespace() || matches!(c, ',' | ';' | ':' | '-')).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Wednesday 16 December 2026, 10:30, an hour ahead of UTC.
    fn now() -> LocalTime {
        LocalTime { utc_offset_minutes: 60, ..LocalTime::on_date(2026, 12, 16, 10, 30).unwrap() }
    }

    fn when(text: &str) -> Option<(String, String)> {
        parse(text, now()).map(|(at, rest)| {
            assert_eq!(at.utc_offset_minutes, 60, "{text}: keeps the offset");
            assert_eq!(at.second, 0);
            (at.to_iso(), rest)
        })
    }

    fn check(text: &str, iso: &str, rest: &str) {
        assert_eq!(when(text), Some((iso.to_string(), rest.to_string())), "{text}");
    }

    #[test]
    fn relative_times() {
        check("remind me to call Ana in 20 min", "2026-12-16T10:50", "call Ana");
        check("in 20 minutes tea", "2026-12-16T10:50", "tea");
        check("tea in 20min", "2026-12-16T10:50", "tea");
        check("in 2 hours stretch", "2026-12-16T12:30", "stretch");
        check("stretch in 2h", "2026-12-16T12:30", "stretch");
        check("in an hour tea", "2026-12-16T11:30", "tea");
        check("pay rent in 3 days", "2026-12-19T10:30", "pay rent");
        check("pay rent in 3 days at 5pm", "2026-12-19T17:00", "pay rent");
        check("in 1 week review", "2026-12-23T10:30", "review");
    }

    #[test]
    fn clock_times() {
        check("call Ana at 5pm", "2026-12-16T17:00", "call Ana");
        check("yoga 5:30 pm", "2026-12-16T17:30", "yoga");
        check("yoga at 5:30pm", "2026-12-16T17:30", "yoga");
        check("at 17:00 gym", "2026-12-16T17:00", "gym");
        check("gym 17:00", "2026-12-16T17:00", "gym");
        check("lunch at noon", "2026-12-16T12:00", "lunch");
        check("backup at midnight", "2026-12-17T00:00", "backup");
        check("standup at 9:15", "2026-12-17T09:15", "standup");
        check("call at 12am", "2026-12-17T00:00", "call");
        check("call at 11 a.m.", "2026-12-16T11:00", "call");
        check("buy 2 apples at 5pm", "2026-12-16T17:00", "buy 2 apples");
    }

    #[test]
    fn parts_of_the_day() {
        check("movie tonight", "2026-12-16T20:00", "movie");
        check("tomorrow morning dentist", "2026-12-17T09:00", "dentist");
        check("this afternoon review", "2026-12-16T14:00", "review");
        check("evening walk", "2026-12-16T18:00", "walk");
        check("walk in the morning", "2026-12-17T09:00", "walk");
        check("dinner at 6 in the evening", "2026-12-16T18:00", "dinner");
        check("call at 5 this evening", "2026-12-16T17:00", "call");
        check("call tonight at 9", "2026-12-16T21:00", "call");
    }

    #[test]
    fn days() {
        check("call Ana tomorrow at 5pm", "2026-12-17T17:00", "call Ana");
        check("remind me tomorrow to water plants", "2026-12-17T09:00", "water plants");
        check("Call Ana, tomorrow", "2026-12-17T09:00", "Call Ana");
        check("today at 9 standup", "2026-12-16T09:00", "standup");
        check("party friday", "2026-12-18T09:00", "party");
        check("party on fri", "2026-12-18T09:00", "party");
        check("Party on Friday at 8pm", "2026-12-18T20:00", "Party");
        check("next monday report", "2026-12-21T09:00", "report");
        check("report next mon", "2026-12-21T09:00", "report");
        check("meeting wednesday", "2026-12-23T09:00", "meeting");
        check("meeting wednesday at 11", "2026-12-16T11:00", "meeting");
        check("meeting next wednesday at 11", "2026-12-23T11:00", "meeting");
        check("meeting this thursday", "2026-12-17T09:00", "meeting");
    }

    #[test]
    fn dates() {
        for text in
            ["gifts on 24 dec", "gifts dec 24", "gifts 24 december", "gifts on December 24th", "gifts 2026-12-24"]
        {
            check(text, "2026-12-24T09:00", "gifts");
        }
        check("gifts on 24 dec 2027 at 10:00", "2027-12-24T10:00", "gifts");
        check("party 1 jan", "2027-01-01T09:00", "party");
        check("leap day feb 29", "2028-02-29T09:00", "leap day");
        check("taxes on 16 dec at 9", "2026-12-16T09:00", "taxes");
    }

    #[test]
    fn leaves_ordinary_words_alone() {
        check("I sat down at 5pm", "2026-12-16T17:00", "I sat down");
        check("I may call tomorrow", "2026-12-17T09:00", "I may call");
        check("meet at Joe's at 7pm", "2026-12-16T19:00", "meet at Joe's");
        check("look at the sun on sat", "2026-12-19T09:00", "look at the sun");
    }

    #[test]
    fn needs_a_time_and_some_text() {
        for text in ["", "dentist", "tomorrow at 5pm", "remind me to", "buy 2 apples", "x on 31 feb", "x at 25:00"] {
            assert_eq!(when(text), None, "{text:?}");
        }
    }
}
