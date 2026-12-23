//! The timers Bit's options: how long focus sessions and breaks last, and how many sessions come before a long break.

use std::time::Duration;

use crate::options::{self, OptionError, Options};

use super::logic::Lengths;

/// The longest a focus session or break may be.
const LONGEST: Duration = Duration::from_secs(*mochi_core::time::FOCUS_LENGTHS.end() as u64);

pub fn read(options: &Options) -> Result<Lengths, OptionError> {
    options::only(options, &["focus", "short_break", "long_break", "rounds"])?;
    let defaults = Lengths::default();
    let rounds = match options.get("rounds") {
        None => defaults.rounds,
        Some(toml::Value::Integer(n)) if (1..=12).contains(n) => *n as u8,
        Some(_) => return Err(OptionError::new("rounds", "must be a whole number from 1 to 12")),
    };
    Ok(Lengths {
        focus: length(options, "focus", defaults.focus)?,
        short_break: length(options, "short_break", defaults.short_break)?,
        long_break: length(options, "long_break", defaults.long_break)?,
        rounds,
    })
}

/// A length from a minute to four hours, in whole seconds.
fn length(options: &Options, key: &str, default: i64) -> Result<i64, OptionError> {
    match options::duration(options, key, Duration::from_secs(60))? {
        None => Ok(default),
        Some(d) if d > LONGEST => Err(OptionError::new(key, "must be at most 4h")),
        Some(d) if d.subsec_nanos() != 0 => Err(OptionError::new(key, "must be a whole number of seconds")),
        Some(d) => Ok(d.as_secs() as i64),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read_text(text: &str) -> Result<Lengths, OptionError> {
        read(&toml::from_str(text).unwrap())
    }

    #[test]
    fn defaults_and_values() {
        assert_eq!(read_text("").unwrap(), Lengths { focus: 1500, short_break: 300, long_break: 900, rounds: 4 });
        let lengths = read_text("focus = \"50m\"\nshort_break = \"90s\"\nlong_break = \"1h\"\nrounds = 3").unwrap();
        assert_eq!(lengths, Lengths { focus: 3000, short_break: 90, long_break: 3600, rounds: 3 });
    }

    #[test]
    fn errors_name_the_option() {
        let key = |text: &str| read_text(text).unwrap_err().key;
        assert_eq!(key("focus = \"30s\"").as_deref(), Some("focus"));
        assert_eq!(key("focus = \"5h\"").as_deref(), Some("focus"));
        assert_eq!(key("focus = \"60500ms\"").as_deref(), Some("focus"));
        assert_eq!(key("short_break = \"soon\"").as_deref(), Some("short_break"));
        assert_eq!(key("long_break = 15").as_deref(), Some("long_break"));
        assert_eq!(key("rounds = 0").as_deref(), Some("rounds"));
        assert_eq!(key("rounds = 13").as_deref(), Some("rounds"));
        assert_eq!(key("rounds = \"4\"").as_deref(), Some("rounds"));
        assert_eq!(key("pomodoro = true").as_deref(), Some("pomodoro"));
    }
}
