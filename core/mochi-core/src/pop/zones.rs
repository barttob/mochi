//! Pop's times elsewhere: `time in tokyo`, `3pm in london`, `15:30 london to new york`.

use super::Answer;
use super::fuzzy::fold;
use crate::picture::short_time;
use crate::time::{LocalTime, LocaleNames, utc_offset};

/// Cities, countries and zone abbreviations (lower case, without accents) and their Windows time zone keys.
pub const ZONES: &[(&str, &str)] = &[
    ("utc", "UTC"),
    ("gmt", "UTC"),
    ("london", "GMT Standard Time"),
    ("uk", "GMT Standard Time"),
    ("britain", "GMT Standard Time"),
    ("england", "GMT Standard Time"),
    ("edinburgh", "GMT Standard Time"),
    ("manchester", "GMT Standard Time"),
    ("dublin", "GMT Standard Time"),
    ("ireland", "GMT Standard Time"),
    ("lisbon", "GMT Standard Time"),
    ("portugal", "GMT Standard Time"),
    ("bst", "GMT Standard Time"),
    ("reykjavik", "Greenwich Standard Time"),
    ("iceland", "Greenwich Standard Time"),
    ("paris", "Romance Standard Time"),
    ("france", "Romance Standard Time"),
    ("madrid", "Romance Standard Time"),
    ("barcelona", "Romance Standard Time"),
    ("spain", "Romance Standard Time"),
    ("brussels", "Romance Standard Time"),
    ("belgium", "Romance Standard Time"),
    ("copenhagen", "Romance Standard Time"),
    ("denmark", "Romance Standard Time"),
    ("berlin", "W. Europe Standard Time"),
    ("germany", "W. Europe Standard Time"),
    ("munich", "W. Europe Standard Time"),
    ("frankfurt", "W. Europe Standard Time"),
    ("hamburg", "W. Europe Standard Time"),
    ("amsterdam", "W. Europe Standard Time"),
    ("netherlands", "W. Europe Standard Time"),
    ("rome", "W. Europe Standard Time"),
    ("milan", "W. Europe Standard Time"),
    ("italy", "W. Europe Standard Time"),
    ("vienna", "W. Europe Standard Time"),
    ("austria", "W. Europe Standard Time"),
    ("zurich", "W. Europe Standard Time"),
    ("geneva", "W. Europe Standard Time"),
    ("bern", "W. Europe Standard Time"),
    ("switzerland", "W. Europe Standard Time"),
    ("stockholm", "W. Europe Standard Time"),
    ("sweden", "W. Europe Standard Time"),
    ("oslo", "W. Europe Standard Time"),
    ("norway", "W. Europe Standard Time"),
    ("prague", "Central Europe Standard Time"),
    ("czechia", "Central Europe Standard Time"),
    ("budapest", "Central Europe Standard Time"),
    ("hungary", "Central Europe Standard Time"),
    ("bratislava", "Central Europe Standard Time"),
    ("belgrade", "Central Europe Standard Time"),
    ("ljubljana", "Central Europe Standard Time"),
    ("cet", "Central Europe Standard Time"),
    ("cest", "Central Europe Standard Time"),
    ("warsaw", "Central European Standard Time"),
    ("krakow", "Central European Standard Time"),
    ("wroclaw", "Central European Standard Time"),
    ("gdansk", "Central European Standard Time"),
    ("poland", "Central European Standard Time"),
    ("zagreb", "Central European Standard Time"),
    ("sarajevo", "Central European Standard Time"),
    ("skopje", "Central European Standard Time"),
    ("athens", "GTB Standard Time"),
    ("greece", "GTB Standard Time"),
    ("bucharest", "GTB Standard Time"),
    ("romania", "GTB Standard Time"),
    ("helsinki", "FLE Standard Time"),
    ("finland", "FLE Standard Time"),
    ("kyiv", "FLE Standard Time"),
    ("kiev", "FLE Standard Time"),
    ("ukraine", "FLE Standard Time"),
    ("riga", "FLE Standard Time"),
    ("tallinn", "FLE Standard Time"),
    ("vilnius", "FLE Standard Time"),
    ("sofia", "FLE Standard Time"),
    ("eet", "FLE Standard Time"),
    ("eest", "FLE Standard Time"),
    ("istanbul", "Turkey Standard Time"),
    ("turkey", "Turkey Standard Time"),
    ("moscow", "Russian Standard Time"),
    ("st petersburg", "Russian Standard Time"),
    ("msk", "Russian Standard Time"),
    ("minsk", "Belarus Standard Time"),
    ("cairo", "Egypt Standard Time"),
    ("egypt", "Egypt Standard Time"),
    ("johannesburg", "South Africa Standard Time"),
    ("cape town", "South Africa Standard Time"),
    ("lagos", "W. Central Africa Standard Time"),
    ("nigeria", "W. Central Africa Standard Time"),
    ("nairobi", "E. Africa Standard Time"),
    ("kenya", "E. Africa Standard Time"),
    ("casablanca", "Morocco Standard Time"),
    ("jerusalem", "Israel Standard Time"),
    ("tel aviv", "Israel Standard Time"),
    ("israel", "Israel Standard Time"),
    ("dubai", "Arabian Standard Time"),
    ("abu dhabi", "Arabian Standard Time"),
    ("riyadh", "Arab Standard Time"),
    ("doha", "Arab Standard Time"),
    ("kuwait", "Arab Standard Time"),
    ("tehran", "Iran Standard Time"),
    ("baku", "Azerbaijan Standard Time"),
    ("karachi", "Pakistan Standard Time"),
    ("pakistan", "Pakistan Standard Time"),
    ("delhi", "India Standard Time"),
    ("new delhi", "India Standard Time"),
    ("mumbai", "India Standard Time"),
    ("bangalore", "India Standard Time"),
    ("bengaluru", "India Standard Time"),
    ("kolkata", "India Standard Time"),
    ("chennai", "India Standard Time"),
    ("india", "India Standard Time"),
    ("ist", "India Standard Time"),
    ("kathmandu", "Nepal Standard Time"),
    ("dhaka", "Bangladesh Standard Time"),
    ("bangkok", "SE Asia Standard Time"),
    ("thailand", "SE Asia Standard Time"),
    ("hanoi", "SE Asia Standard Time"),
    ("ho chi minh city", "SE Asia Standard Time"),
    ("jakarta", "SE Asia Standard Time"),
    ("singapore", "Singapore Standard Time"),
    ("kuala lumpur", "Singapore Standard Time"),
    ("manila", "Singapore Standard Time"),
    ("hong kong", "China Standard Time"),
    ("beijing", "China Standard Time"),
    ("shanghai", "China Standard Time"),
    ("shenzhen", "China Standard Time"),
    ("china", "China Standard Time"),
    ("taipei", "Taipei Standard Time"),
    ("taiwan", "Taipei Standard Time"),
    ("seoul", "Korea Standard Time"),
    ("korea", "Korea Standard Time"),
    ("kst", "Korea Standard Time"),
    ("tokyo", "Tokyo Standard Time"),
    ("osaka", "Tokyo Standard Time"),
    ("japan", "Tokyo Standard Time"),
    ("jst", "Tokyo Standard Time"),
    ("perth", "W. Australia Standard Time"),
    ("adelaide", "Cen. Australia Standard Time"),
    ("darwin", "AUS Central Standard Time"),
    ("brisbane", "E. Australia Standard Time"),
    ("sydney", "AUS Eastern Standard Time"),
    ("melbourne", "AUS Eastern Standard Time"),
    ("canberra", "AUS Eastern Standard Time"),
    ("aest", "AUS Eastern Standard Time"),
    ("aedt", "AUS Eastern Standard Time"),
    ("hobart", "Tasmania Standard Time"),
    ("auckland", "New Zealand Standard Time"),
    ("wellington", "New Zealand Standard Time"),
    ("new zealand", "New Zealand Standard Time"),
    ("nzst", "New Zealand Standard Time"),
    ("honolulu", "Hawaiian Standard Time"),
    ("hawaii", "Hawaiian Standard Time"),
    ("hst", "Hawaiian Standard Time"),
    ("anchorage", "Alaskan Standard Time"),
    ("alaska", "Alaskan Standard Time"),
    ("los angeles", "Pacific Standard Time"),
    ("la", "Pacific Standard Time"),
    ("san francisco", "Pacific Standard Time"),
    ("sf", "Pacific Standard Time"),
    ("seattle", "Pacific Standard Time"),
    ("las vegas", "Pacific Standard Time"),
    ("vancouver", "Pacific Standard Time"),
    ("california", "Pacific Standard Time"),
    ("pst", "Pacific Standard Time"),
    ("pdt", "Pacific Standard Time"),
    ("denver", "Mountain Standard Time"),
    ("calgary", "Mountain Standard Time"),
    ("edmonton", "Mountain Standard Time"),
    ("mst", "Mountain Standard Time"),
    ("mdt", "Mountain Standard Time"),
    ("phoenix", "US Mountain Standard Time"),
    ("arizona", "US Mountain Standard Time"),
    ("chicago", "Central Standard Time"),
    ("dallas", "Central Standard Time"),
    ("houston", "Central Standard Time"),
    ("austin", "Central Standard Time"),
    ("winnipeg", "Central Standard Time"),
    ("cst", "Central Standard Time"),
    ("cdt", "Central Standard Time"),
    ("mexico city", "Central Standard Time (Mexico)"),
    ("new york", "Eastern Standard Time"),
    ("nyc", "Eastern Standard Time"),
    ("ny", "Eastern Standard Time"),
    ("boston", "Eastern Standard Time"),
    ("washington", "Eastern Standard Time"),
    ("philadelphia", "Eastern Standard Time"),
    ("atlanta", "Eastern Standard Time"),
    ("miami", "Eastern Standard Time"),
    ("detroit", "Eastern Standard Time"),
    ("toronto", "Eastern Standard Time"),
    ("montreal", "Eastern Standard Time"),
    ("ottawa", "Eastern Standard Time"),
    ("est", "Eastern Standard Time"),
    ("edt", "Eastern Standard Time"),
    ("halifax", "Atlantic Standard Time"),
    ("st johns", "Newfoundland Standard Time"),
    ("bogota", "SA Pacific Standard Time"),
    ("lima", "SA Pacific Standard Time"),
    ("caracas", "Venezuela Standard Time"),
    ("santiago", "Pacific SA Standard Time"),
    ("buenos aires", "Argentina Standard Time"),
    ("argentina", "Argentina Standard Time"),
    ("sao paulo", "E. South America Standard Time"),
    ("rio de janeiro", "E. South America Standard Time"),
    ("brasilia", "E. South America Standard Time"),
    ("brazil", "E. South America Standard Time"),
];

const WEEKDAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];

/// The time somewhere else: `time in tokyo`, `tokyo time`, `now in tokyo`, `3pm in tokyo` (today here, there),
/// `3pm london in tokyo`. `now_utc` is Unix seconds, `here` the local offset in minutes ahead of UTC, and
/// `offset_of(windows_key, utc_seconds)` a zone's offset then. Times are written as `locale` has them. None for other
/// text and unknown places.
pub fn answer(
    text: &str,
    now_utc: i64,
    here: i32,
    locale: &LocaleNames,
    offset_of: &dyn Fn(&str, i64) -> Option<i32>,
) -> Option<Answer> {
    let folded: String = text.trim().trim_end_matches('?').chars().map(fold).collect();
    let words: Vec<&str> = folded.split_whitespace().collect();
    let (from, to) = match words.as_slice() {
        ["time" | "now" | "current" | "what", ..] => (None, now_in(&words)?),
        [place @ .., "time"] => (None, place_named(place)?),
        _ => {
            let split = words.iter().rposition(|w| matches!(*w, "in" | "to"))?;
            let to = place_named(&words[split + 1..])?;
            let (clock, used) = clock(&words[..split])?;
            let from = match &words[used..split] {
                [] => None,
                place => Some(place_named(place)?),
            };
            (Some((clock, from)), to)
        }
    };
    let here_now = now_utc + i64::from(here) * 60;
    // When the asked time happens, and the day and words it is measured from.
    let (utc, source_day, source) = match from {
        None => (now_utc, here_now.div_euclid(DAY), "now here".to_string()),
        Some((minutes, place)) => {
            let (offset, label) = match place {
                Some((name, key)) => (offset_of(key, now_utc)?, format!("in {name}")),
                None => (here, "here".to_string()),
            };
            let day = (now_utc + i64::from(offset) * 60).div_euclid(DAY);
            let local = day * DAY + minutes * 60;
            let asked = short_time(&LocalTime::from_epoch_seconds(local), locale);
            (local - i64::from(offset) * 60, day, format!("{asked} {label}"))
        }
    };
    let (name, key) = to;
    let offset = offset_of(key, utc)?;
    let there = LocalTime::from_epoch_seconds(utc + i64::from(offset) * 60);
    let shift = (utc + i64::from(offset) * 60).div_euclid(DAY) - source_day;
    let clock = short_time(&there, locale);
    let day = match shift {
        0 => String::new(),
        1 => ", +1 day".to_string(),
        -1 => ", -1 day".to_string(),
        n => format!(", {n:+} days"),
    };
    Some(Answer {
        title: format!("{clock} {} in {name}", WEEKDAYS[usize::from(there.weekday)]),
        subtitle: format!("{source}{day}, {}", utc_offset(offset)),
        copy: clock,
    })
}

const DAY: i64 = 86_400;

/// `time in tokyo`, `now in tokyo`, `current time in tokyo`, `what time is it in tokyo`: the place.
fn now_in(words: &[&str]) -> Option<(String, &'static str)> {
    let at = words.iter().position(|w| *w == "in")?;
    let lead = &words[..at];
    let fits =
        matches!(lead, ["time"] | ["now"] | ["current", "time"] | ["time", "now"] | ["what", "time", "is", "it"]);
    if fits { place_named(&words[at + 1..]) } else { None }
}

/// The Windows time zone key of a place in `ZONES`, or of one of their keys itself.
pub fn key(text: &str) -> Option<&'static str> {
    let name: String = text.trim().chars().map(fold).collect();
    ZONES.iter().find(|(place, key)| *place == name || key.eq_ignore_ascii_case(text.trim())).map(|(_, key)| *key)
}

/// A place from `ZONES` by its words: the name to show and its zone key.
fn place_named(words: &[&str]) -> Option<(String, &'static str)> {
    if words.is_empty() {
        return None;
    }
    let name = words.join(" ");
    let (_, key) = ZONES.iter().find(|(place, _)| *place == name)?;
    Some((shown(&name), *key))
}

/// `New York`, `Tokyo`, and abbreviations in capitals (`UTC`, `NYC`, `AEST`).
fn shown(name: &str) -> String {
    let short = name.len() <= 3 || (name.len() == 4 && (name.ends_with("st") || name.ends_with("dt")));
    if short {
        return name.to_uppercase();
    }
    name.split(' ')
        .map(|word| {
            let mut chars = word.chars();
            chars.next().map(|first| first.to_uppercase().chain(chars).collect::<String>()).unwrap_or_default()
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// A time of day at the start of `words` (`15:00`, `3pm`, `3 pm`, `3:30pm`, `noon`, `midnight`): minutes after
/// midnight and how many words it took.
fn clock(words: &[&str]) -> Option<(i64, usize)> {
    let first = *words.first()?;
    match first {
        "noon" | "midday" => return Some((12 * 60, 1)),
        "midnight" => return Some((0, 1)),
        _ => {}
    }
    let meridiem = |word: &str| match word {
        "am" | "a.m." => Some(false),
        "pm" | "p.m." => Some(true),
        _ => None,
    };
    let digits = first.trim_end_matches(|c: char| c.is_ascii_alphabetic() || c == '.');
    let (pm, used) = match (meridiem(&first[digits.len()..]), words.get(1).and_then(|w| meridiem(w))) {
        (Some(pm), _) => (Some(pm), 1),
        (None, _) if digits.len() < first.len() => return None,
        (None, Some(pm)) => (Some(pm), 2),
        (None, None) => (None, 1),
    };
    let (hour, minute) = match digits.split_once(':') {
        Some((h, m)) if m.len() == 2 && !h.is_empty() && h.len() <= 2 => {
            (h.parse::<i64>().ok()?, m.parse::<i64>().ok()?)
        }
        None if pm.is_some() && digits.len() <= 2 => (digits.parse::<i64>().ok()?, 0),
        _ => return None,
    };
    let hour = match pm {
        Some(pm) if (1..=12).contains(&hour) => hour % 12 + if pm { 12 } else { 0 },
        Some(_) => return None,
        None => hour,
    };
    (hour < 24 && minute < 60).then_some((hour * 60 + minute, used))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Wednesday 16 December 2026, 22:05 UTC.
    fn now_utc() -> i64 {
        LocalTime::on_date(2026, 12, 16, 22, 5).unwrap().epoch_seconds()
    }

    /// Fixed offsets, with New York on summer time after 2027.
    fn offset_of(key: &str, utc: i64) -> Option<i32> {
        Some(match key {
            "Tokyo Standard Time" => 540,
            "GMT Standard Time" => 0,
            "India Standard Time" => 330,
            "Eastern Standard Time" if utc > LocalTime::on_date(2027, 1, 1, 0, 0).unwrap().epoch_seconds() => -240,
            "Eastern Standard Time" => -300,
            "Central European Standard Time" => 60,
            _ => return None,
        })
    }

    fn ask(text: &str) -> Option<Answer> {
        answer(text, now_utc(), 60, &LocaleNames::english(), &offset_of)
    }

    #[test]
    fn times_are_written_as_windows_has_them() {
        let american = LocaleNames { short_time: "h:mm tt".into(), ..LocaleNames::english() };
        let london = answer("15:00 in london", now_utc(), 60, &american, &offset_of).unwrap();
        assert_eq!(london.title, "2:00 PM Wed in London");
        assert_eq!((london.subtitle.as_str(), london.copy.as_str()), ("3:00 PM here, UTC", "2:00 PM"));
    }

    #[test]
    fn the_time_now_elsewhere() {
        let tokyo = ask("time in Tokyo").unwrap();
        assert_eq!(tokyo.title, "07:05 Thu in Tokyo");
        assert_eq!(tokyo.subtitle, "now here, +1 day, UTC+9");
        assert_eq!(tokyo.copy, "07:05");
        assert_eq!(ask("tokyo time"), Some(tokyo.clone()));
        assert_eq!(ask("now in tokyo"), Some(tokyo));
        assert_eq!(ask("what time is it in new york?").unwrap().title, "17:05 Wed in New York");
        assert_eq!(ask("time in mumbai").unwrap().subtitle, "now here, +1 day, UTC+5:30");
    }

    #[test]
    fn a_time_here_or_there_converted() {
        let london = ask("3pm in london").unwrap();
        assert_eq!(london.title, "14:00 Wed in London");
        assert_eq!(london.subtitle, "15:00 here, UTC");
        assert_eq!(ask("15:00 in NYC").unwrap().title, "09:00 Wed in NYC");
        let from_london = ask("3:30 pm london to new york").unwrap();
        assert_eq!(from_london.title, "10:30 Wed in New York");
        assert_eq!(from_london.subtitle, "15:30 in London, UTC-5");
        assert_eq!(ask("1am tokyo in london").unwrap().subtitle, "01:00 in Tokyo, -1 day, UTC");
        assert_eq!(ask("midnight in warsaw").unwrap().copy, "00:00");
    }

    #[test]
    fn other_text_gives_none() {
        for text in ["time in atlantis", "notes in onenote", "3pm in", "25:00 in tokyo", "time in perth", "tokyo"] {
            assert_eq!(ask(text), None, "{text}");
        }
    }

    #[test]
    fn zones_are_unique_and_lower_case() {
        for (i, (place, key)) in ZONES.iter().enumerate() {
            assert_eq!(*place, place.to_lowercase());
            assert!(!key.is_empty());
            assert!(ZONES[..i].iter().all(|(other, _)| other != place), "{place} twice");
        }
        assert!(ZONES.len() >= 120);
    }
}
