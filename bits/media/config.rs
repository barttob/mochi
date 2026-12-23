//! The media Bit's options: whether bars move beside what plays, and whether to look up synced lyrics online.

use crate::options::{self, OptionError, Options};

#[derive(Debug, PartialEq, Eq)]
pub struct Config {
    /// Show moving bars beside what plays.
    pub bars: bool,
    /// Fetch lyrics from lrclib.net, sending the artist, title, album and length of what plays.
    pub lyrics: bool,
}

pub fn read(options: &Options) -> Result<Config, OptionError> {
    options::only(options, &["bars", "lyrics"])?;
    Ok(Config {
        bars: options::boolean(options, "bars")?.unwrap_or(true),
        lyrics: options::boolean(options, "lyrics")?.unwrap_or(false),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> Result<Config, OptionError> {
        read(&toml::from_str(text).unwrap())
    }

    #[test]
    fn lyrics_are_off_and_bars_on_unless_told_otherwise() {
        assert_eq!(parse(""), Ok(Config { bars: true, lyrics: false }));
        assert_eq!(parse("lyrics = true\nbars = false"), Ok(Config { bars: false, lyrics: true }));
        assert_eq!(parse("bars = 5").unwrap_err().key.as_deref(), Some("bars"));
        assert_eq!(parse("lyrics = \"yes\"").unwrap_err().key.as_deref(), Some("lyrics"));
        assert_eq!(parse("karaoke = true").unwrap_err().key.as_deref(), Some("karaoke"));
    }
}
