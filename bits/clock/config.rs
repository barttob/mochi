//! The clock Bit's options.

use mochi_core::time::LocaleNames;

use crate::options::{self, OptionError, Options};

#[derive(Debug)]
pub struct Config {
    /// A Windows picture, e.g. `HH:mm  ddd d MMM`.
    pub format: String,
    pub default_format: bool,
}

impl Config {
    pub fn read(options: &Options, locale: &LocaleNames) -> Result<Self, OptionError> {
        options::only(options, &["format"])?;
        let format = match options::string(options, "format")? {
            Some(format) if format.trim().is_empty() => return Err(OptionError::new("format", "must not be empty")),
            Some(format) => format,
            None => format!("{}  ddd d MMM", locale.short_time),
        };
        Ok(Self { format, default_format: !options.contains_key("format") })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_to_the_locale_time() {
        let config = Config::read(&Options::new(), &LocaleNames::english()).unwrap();
        assert_eq!(config.format, "HH:mm  ddd d MMM");
    }

    #[test]
    fn errors_name_the_option() {
        let options: Options = toml::from_str("format = 3").unwrap();
        assert_eq!(Config::read(&options, &LocaleNames::english()).unwrap_err().key.as_deref(), Some("format"));
        let options: Options = toml::from_str("formt = \"HH\"").unwrap();
        assert_eq!(Config::read(&options, &LocaleNames::english()).unwrap_err().key.as_deref(), Some("formt"));
    }
}
