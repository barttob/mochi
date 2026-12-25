//! Dates and times written with Windows' pictures, such as `HH:mm`.

use crate::time::{LocalTime, LocaleNames};

/// One piece of a parsed picture.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Piece {
    Literal(String),
    /// A field letter (`d M y h H m s t`) and how many times it was written.
    Field(char, usize),
}

/// Reads a Windows picture such as `HH:mm  ddd d MMM`; text in single quotes is literal, `''` is an apostrophe.
pub fn parse(picture: &str) -> Vec<Piece> {
    let mut pieces = Vec::new();
    let mut literal = String::new();
    let chars: Vec<char> = picture.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '\'' {
            if chars.get(i + 1) == Some(&'\'') {
                literal.push('\'');
                i += 2;
                continue;
            }
            i += 1;
            while i < chars.len() && chars[i] != '\'' {
                literal.push(chars[i]);
                i += 1;
            }
            i += 1;
        } else if matches!(c, 'd' | 'M' | 'y' | 'h' | 'H' | 'm' | 's' | 't') {
            let run = chars[i..].iter().take_while(|&&x| x == c).count();
            if !literal.is_empty() {
                pieces.push(Piece::Literal(std::mem::take(&mut literal)));
            }
            pieces.push(Piece::Field(c, run));
            i += run;
        } else {
            literal.push(c);
            i += 1;
        }
    }
    if !literal.is_empty() {
        pieces.push(Piece::Literal(literal));
    }
    pieces
}

/// True when the picture shows seconds, so the clock must tick every second.
pub fn uses_seconds(pieces: &[Piece]) -> bool {
    pieces.iter().any(|p| matches!(p, Piece::Field('s', _)))
}

/// The time of day as Windows is set to write it: `17:05` or `5:05 PM`.
pub fn short_time(time: &LocalTime, locale: &LocaleNames) -> String {
    render(&parse(&locale.short_time), time, locale)
}

/// `short_time` with the seconds after the minutes: `17:05:09` or `5:05:09 PM`.
pub fn time_with_seconds(time: &LocalTime, locale: &LocaleNames) -> String {
    let mut pieces = parse(&locale.short_time);
    if !uses_seconds(&pieces)
        && let Some(minutes) = pieces.iter().position(|piece| matches!(piece, Piece::Field('m', _)))
    {
        let between = match pieces[..minutes].last() {
            Some(Piece::Literal(text)) => text.clone(),
            _ => ":".into(),
        };
        pieces.splice(minutes + 1..minutes + 1, [Piece::Literal(between), Piece::Field('s', 2)]);
    }
    render(&pieces, time, locale)
}

/// Writes a time with a parsed picture. AM/PM designators are English: the locale does not carry them.
pub fn render(pieces: &[Piece], time: &LocalTime, locale: &LocaleNames) -> String {
    let mut out = String::new();
    let number = |out: &mut String, value: u32, run: usize| {
        if run >= 2 {
            out.push_str(&format!("{value:02}"));
        } else {
            out.push_str(&value.to_string());
        }
    };
    for piece in pieces {
        match piece {
            Piece::Literal(text) => out.push_str(text),
            Piece::Field(c, run) => {
                let run = *run;
                match c {
                    'd' => match run {
                        1 | 2 => number(&mut out, time.day.into(), run),
                        3 => out.push_str(&locale.days_short[usize::from(time.weekday % 7)]),
                        _ => out.push_str(&locale.days[usize::from(time.weekday % 7)]),
                    },
                    'M' => {
                        let index = usize::from(time.month.clamp(1, 12) - 1);
                        match run {
                            1 | 2 => number(&mut out, time.month.into(), run),
                            3 => out.push_str(&locale.months_short[index]),
                            _ => out.push_str(&locale.months[index]),
                        }
                    }
                    'y' => match run {
                        1 | 2 => number(&mut out, u32::from(time.year) % 100, run),
                        _ => out.push_str(&time.year.to_string()),
                    },
                    'h' => number(&mut out, u32::from((time.hour + 11) % 12 + 1), run),
                    'H' => number(&mut out, time.hour.into(), run),
                    'm' => number(&mut out, time.minute.into(), run),
                    's' => number(&mut out, time.second.into(), run),
                    _ => {
                        let designator = if time.hour < 12 { "AM" } else { "PM" };
                        out.push_str(if run == 1 { &designator[..1] } else { designator });
                    }
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(hour: u8, minute: u8, second: u8) -> LocalTime {
        LocalTime { year: 2026, month: 2, day: 5, weekday: 4, hour, minute, second, ..Default::default() }
    }

    fn show(picture: &str, time: &LocalTime) -> String {
        render(&parse(picture), time, &LocaleNames::english())
    }

    #[test]
    fn renders_24_and_12_hour_pictures() {
        assert_eq!(show("HH:mm", &at(7, 5, 0)), "07:05");
        assert_eq!(show("H:mm", &at(7, 5, 0)), "7:05");
        assert_eq!(show("h:mm tt", &at(0, 30, 0)), "12:30 AM");
        assert_eq!(show("hh:mm t", &at(13, 30, 0)), "01:30 P");
        assert_eq!(show("h:mm:ss tt", &at(12, 0, 9)), "12:00:09 PM");
    }

    #[test]
    fn renders_dates_padding_and_literals() {
        let t = at(9, 0, 0);
        assert_eq!(show("d/M/yy", &t), "5/2/26");
        assert_eq!(show("dd/MM/yyyy", &t), "05/02/2026");
        assert_eq!(show("ddd d MMM", &t), "Thu 5 Feb");
        assert_eq!(show("dddd d MMMM yyyy", &t), "Thursday 5 February 2026");
        assert_eq!(show("'day' d 'of' MMMM", &t), "day 5 of February");
        assert_eq!(show("HH'h' o''clock", &t), "09h o'clock");
        assert_eq!(show("[d]", &t), "[5]");
    }

    #[test]
    fn adds_seconds_to_the_short_time() {
        let write = |picture: &str| {
            let locale = LocaleNames { short_time: picture.into(), ..LocaleNames::english() };
            time_with_seconds(&at(17, 5, 9), &locale)
        };
        assert_eq!(write("HH:mm"), "17:05:09");
        assert_eq!(write("h:mm tt"), "5:05:09 PM");
        assert_eq!(write("H.mm"), "17.05.09");
        assert_eq!(write("HH:mm:ss"), "17:05:09");
    }

    #[test]
    fn knows_when_seconds_are_needed() {
        assert!(uses_seconds(&parse("HH:mm:ss")));
        assert!(!uses_seconds(&parse("HH:mm 'sec'")));
    }
}
