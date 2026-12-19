//! The Pings Bit's options: how much history to keep, whether to save it, and when to keep quiet.

use mochi_core::pings::QuietHours;

use crate::options::{self, OptionError, Options};

#[derive(Debug, PartialEq, Eq)]
pub struct Config {
    /// Past notifications kept, newest first.
    pub keep: u16,
    /// Keep the history on disk between runs, encrypted for the user.
    pub save: bool,
    /// A daily span without peeks.
    pub quiet_hours: Option<QuietHours>,
    /// No peeks during a focus session's focus phase.
    pub quiet_in_focus: bool,
    /// No peeks while a fullscreen app, a game or a presentation is in front.
    pub quiet_in_fullscreen: bool,
}

const KNOWN: &[&str] = &["keep", "save", "quiet_hours", "quiet_in_focus", "quiet_in_fullscreen"];
const KEEP: std::ops::RangeInclusive<i64> = 1..=500;

impl Config {
    pub fn read(options: &Options) -> Result<Self, OptionError> {
        options::only(options, KNOWN)?;
        let keep = match options.get("keep") {
            None => 100,
            Some(toml::Value::Integer(n)) if KEEP.contains(n) => *n as u16,
            Some(_) => return Err(OptionError::new("keep", "must be a whole number from 1 to 500")),
        };
        let quiet_hours = match options::string(options, "quiet_hours")? {
            None => None,
            Some(text) => Some(QuietHours::parse(&text).ok_or_else(|| {
                OptionError::new("quiet_hours", format!("\"{text}\" is not a span like \"22:00-07:00\""))
            })?),
        };
        Ok(Self {
            keep,
            save: options::boolean(options, "save")?.unwrap_or(false),
            quiet_hours,
            quiet_in_focus: options::boolean(options, "quiet_in_focus")?.unwrap_or(true),
            quiet_in_fullscreen: options::boolean(options, "quiet_in_fullscreen")?.unwrap_or(true),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> Result<Config, OptionError> {
        Config::read(&toml::from_str(text).unwrap())
    }

    #[test]
    fn reads_options_and_defaults() {
        let defaults =
            Config { keep: 100, save: false, quiet_hours: None, quiet_in_focus: true, quiet_in_fullscreen: true };
        assert_eq!(read("").unwrap(), defaults);
        let text = "keep = 500\nsave = true\nquiet_hours = \"22:00-07:30\"\nquiet_in_focus = false\n\
                    quiet_in_fullscreen = false";
        assert_eq!(
            read(text).unwrap(),
            Config {
                keep: 500,
                save: true,
                quiet_hours: Some(QuietHours { start: 22 * 60, end: 7 * 60 + 30 }),
                quiet_in_focus: false,
                quiet_in_fullscreen: false,
            }
        );
    }

    #[test]
    fn errors_name_the_option() {
        let key = |text: &str| read(text).unwrap_err().key;
        for bad in ["keep = 0", "keep = 501", "keep = \"50\""] {
            assert_eq!(key(bad), Some("keep".into()), "{bad}");
        }
        for bad in ["quiet_hours = \"night\"", "quiet_hours = \"22:00-22:00\"", "quiet_hours = 22"] {
            assert_eq!(key(bad), Some("quiet_hours".into()), "{bad}");
        }
        assert_eq!(key("save = 1"), Some("save".into()));
        assert_eq!(key("quiet_in_focus = \"yes\""), Some("quiet_in_focus".into()));
        assert_eq!(key("sound = true"), Some("sound".into()));
    }
}
