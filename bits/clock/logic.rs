//! Clock arithmetic: Windows date/time pictures, calendar dates and the month grid.

use mochi_core::time::{LocalTime, LocaleNames};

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

pub fn is_leap(year: u16) -> bool {
    (year.is_multiple_of(4) && !year.is_multiple_of(100)) || year.is_multiple_of(400)
}

pub fn days_in_month(year: u16, month: u8) -> u8 {
    match month {
        2 if is_leap(year) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// Day of the week, 0 for Sunday (Sakamoto's method).
pub fn weekday(year: u16, month: u8, day: u8) -> u8 {
    const T: [u32; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    let y = u32::from(year) - u32::from(month < 3);
    ((y + y / 4 - y / 100 + y / 400 + T[usize::from(month - 1)] + u32::from(day)) % 7) as u8
}

/// The month `delta` months from `(year, month)`.
pub fn step_month(year: u16, month: u8, delta: i32) -> (u16, u8) {
    let index = i32::from(year) * 12 + i32::from(month) - 1 + delta;
    ((index.div_euclid(12)) as u16, (index.rem_euclid(12) + 1) as u8)
}

/// The month's days laid out in weeks starting at `first_weekday`: None for the blanks before the 1st.
pub fn month_cells(year: u16, month: u8, first_weekday: u8) -> Vec<Option<u8>> {
    let blanks = (weekday(year, month, 1) + 7 - first_weekday % 7) % 7;
    let mut cells = vec![None; usize::from(blanks)];
    cells.extend((1..=days_in_month(year, month)).map(Some));
    cells
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(hour: u8, minute: u8, second: u8) -> LocalTime {
        LocalTime { year: 2026, month: 2, day: 5, weekday: 4, hour, minute, second }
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
    fn knows_when_seconds_are_needed() {
        assert!(uses_seconds(&parse("HH:mm:ss")));
        assert!(!uses_seconds(&parse("HH:mm 'sec'")));
    }

    #[test]
    fn calendar_arithmetic() {
        assert_eq!(weekday(2026, 2, 1), 0);
        assert_eq!(weekday(2026, 12, 16), 3);
        assert_eq!(days_in_month(2024, 2), 29);
        assert_eq!(days_in_month(2100, 2), 28);
        assert_eq!(step_month(2026, 1, -1), (2025, 12));
        assert_eq!(step_month(2026, 12, 1), (2027, 1));
        assert_eq!(step_month(2026, 5, 0), (2026, 5));
    }

    #[test]
    fn month_grid_follows_first_weekday() {
        let sunday_first = month_cells(2026, 2, 0);
        assert_eq!(sunday_first[0], Some(1));
        assert_eq!(sunday_first.len(), 28);
        let monday_first = month_cells(2026, 2, 1);
        assert_eq!(&monday_first[..7], &[None, None, None, None, None, None, Some(1)]);
        assert_eq!(monday_first.last(), Some(&Some(28)));
    }
}
