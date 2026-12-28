//! The Workspaces Bit's options: how many numbers are always there.

use crate::options::{self, OptionError, Options};

/// As many as Mochi Tiles has shortcuts for.
const MOST: i64 = 9;

#[derive(Debug, PartialEq, Eq)]
pub struct Config {
    /// Numbers up to this one have a place also while there is no such workspace.
    pub slots: u32,
}

impl Config {
    pub fn read(options: &Options) -> Result<Self, OptionError> {
        options::only(options, &["slots"])?;
        let slots = match options.get("slots") {
            None => 5,
            Some(toml::Value::Integer(slots)) if (1..=MOST).contains(slots) => *slots as u32,
            Some(_) => return Err(OptionError::new("slots", format!("must be a whole number from 1 to {MOST}"))),
        };
        Ok(Self { slots })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slots_are_one_to_nine() {
        let read = |text: &str| Config::read(&text.parse().unwrap()).map(|config| config.slots);
        assert_eq!((read(""), read("slots = 9")), (Ok(5), Ok(9)));
        for wrong in ["slots = 0", "slots = 10", "slots = '5'", "slot = 5"] {
            assert!(read(wrong).is_err(), "{wrong}");
        }
    }
}
