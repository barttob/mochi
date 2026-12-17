//! The tasks Bit's options: Win+number shortcuts, badges and progress, and window titles beside the icons.

use crate::options::{self, OptionError, Options};

#[derive(Debug, PartialEq, Eq)]
pub struct Config {
    /// Win+1 … Win+9 and Win+0 bring up (or start) the apps in order.
    pub numbers: bool,
    /// Badges and progress, by posing as the taskbar to the apps.
    pub progress: bool,
    /// Each running app's front window title beside its icon.
    pub labels: bool,
}

impl Config {
    pub fn read(options: &Options) -> Result<Self, OptionError> {
        options::only(options, &["numbers", "progress", "labels"])?;
        Ok(Self {
            numbers: options::boolean(options, "numbers")?.unwrap_or(true),
            progress: options::boolean(options, "progress")?.unwrap_or(true),
            labels: options::boolean(options, "labels")?.unwrap_or(false),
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
    fn defaults_and_values() {
        assert_eq!(read("").unwrap(), Config { numbers: true, progress: true, labels: false });
        assert_eq!(
            read("numbers = false\nprogress = false\nlabels = true").unwrap(),
            Config { numbers: false, progress: false, labels: true }
        );
    }

    #[test]
    fn errors_name_the_option() {
        assert_eq!(read("labels = \"yes\"").unwrap_err().key.as_deref(), Some("labels"));
        assert_eq!(read("number = true").unwrap_err().key.as_deref(), Some("number"));
    }
}
