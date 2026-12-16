//! The pocket Bit's options: none yet, so any key is an error naming it.

use crate::options::{self, OptionError, Options};

#[derive(Debug, PartialEq, Eq)]
pub struct Config;

impl Config {
    pub fn read(options: &Options) -> Result<Self, OptionError> {
        options::only(options, &[])?;
        Ok(Self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> Result<Config, OptionError> {
        Config::read(&toml::from_str(text).unwrap())
    }

    #[test]
    fn has_no_options() {
        assert_eq!(read("").unwrap(), Config);
        assert_eq!(read("keep = 5").unwrap_err().key, Some("keep".into()));
    }
}
