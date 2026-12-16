//! The clipboard Bit's options: how many entries to keep, what to do with secrets, and whether to save history.

use mochi_core::events::Secrets;

use crate::options::{self, OptionError, Options};

#[derive(Debug, PartialEq, Eq)]
pub struct Config {
    /// Unpinned entries kept, newest first.
    pub keep: u16,
    pub secrets: Secrets,
    /// Keep the whole history on disk between runs, not only the pins.
    pub save: bool,
}

const KNOWN: &[&str] = &["keep", "secrets", "save"];
const KEEP: std::ops::RangeInclusive<i64> = 1..=500;

impl Config {
    pub fn read(options: &Options) -> Result<Self, OptionError> {
        options::only(options, KNOWN)?;
        let keep = match options.get("keep") {
            None => 50,
            Some(toml::Value::Integer(n)) if KEEP.contains(n) => *n as u16,
            Some(_) => return Err(OptionError::new("keep", "must be a whole number from 1 to 500")),
        };
        let secrets = match options::string(options, "secrets")?.as_deref() {
            None | Some("skip") => Secrets::Skip,
            Some("encrypt") => Secrets::Encrypt,
            Some(other) => {
                return Err(OptionError::new("secrets", format!("\"{other}\" is not \"skip\" or \"encrypt\"")));
            }
        };
        let save = options::boolean(options, "save")?.unwrap_or(false);
        Ok(Self { keep, secrets, save })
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
        assert_eq!(read("").unwrap(), Config { keep: 50, secrets: Secrets::Skip, save: false });
        assert_eq!(
            read("keep = 500\nsecrets = \"encrypt\"\nsave = true").unwrap(),
            Config { keep: 500, secrets: Secrets::Encrypt, save: true }
        );
        assert_eq!(read("keep = 1\nsecrets = \"skip\"").unwrap().keep, 1);
    }

    #[test]
    fn errors_name_the_option() {
        let key = |text: &str| read(text).unwrap_err().key;
        for bad in ["keep = 0", "keep = 501", "keep = \"50\"", "keep = 2.5"] {
            assert_eq!(key(bad), Some("keep".into()), "{bad}");
        }
        assert_eq!(key("secrets = \"show\""), Some("secrets".into()));
        assert_eq!(key("save = \"yes\""), Some("save".into()));
        assert_eq!(key("images = true"), Some("images".into()));
    }
}
