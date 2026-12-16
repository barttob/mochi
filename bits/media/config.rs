//! The media Bit's options: whether to look up synced lyrics online.

use crate::options::{self, OptionError, Options};

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Config {
    /// Fetch lyrics from lrclib.net, sending the artist, title, album and length of what plays.
    pub lyrics: bool,
}

pub fn read(options: &Options) -> Result<Config, OptionError> {
    options::only(options, &["lyrics"])?;
    Ok(Config { lyrics: options::boolean(options, "lyrics")?.unwrap_or(false) })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> Result<Config, OptionError> {
        read(&toml::from_str(text).unwrap())
    }

    #[test]
    fn lyrics_are_off_unless_asked_for() {
        assert_eq!(parse(""), Ok(Config { lyrics: false }));
        assert_eq!(parse("lyrics = true"), Ok(Config { lyrics: true }));
        assert_eq!(parse("lyrics = \"yes\"").unwrap_err().key.as_deref(), Some("lyrics"));
        assert_eq!(parse("karaoke = true").unwrap_err().key.as_deref(), Some("karaoke"));
    }
}
