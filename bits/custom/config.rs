//! The custom Bit's options: where its text comes from, how often, and how it is shown.

use std::time::Duration;

use mochi_core::events::Source;
use mochi_ui::glyph;

use crate::options::{self, OptionError, Options};

#[derive(Debug)]
pub struct Config {
    pub source: Source,
    /// 0: fetch once at start and on refresh.
    pub every_ms: u32,
    pub text: String,
    pub tooltip: Option<String>,
    pub icon: Option<char>,
    pub details: bool,
    /// Its tab's name in the Blob.
    pub title: Option<String>,
    /// Show the text as a Blob activity while it is not empty.
    pub live: bool,
    /// Peek in the Blob when the text changes.
    pub peek: bool,
}

const KNOWN: &[&str] =
    &["source", "file", "url", "every", "text", "icon", "tooltip", "details", "title", "live", "peek"];

impl Config {
    pub fn read(options: &Options) -> Result<Self, OptionError> {
        options::only(options, KNOWN)?;
        let given: Vec<(&str, String)> = ["source", "file", "url"]
            .into_iter()
            .map(|key| Ok(options::string(options, key)?.map(|value| (key, value))))
            .collect::<Result<Vec<_>, OptionError>>()?
            .into_iter()
            .flatten()
            .collect();
        let source = match given.as_slice() {
            [] => return Err(OptionError { key: None, message: "set one of source, file or url".into() }),
            [(key, value)] if value.trim().is_empty() => return Err(OptionError::new(key, "must not be empty")),
            [("source", line)] => Source::Command(line.clone()),
            [("file", path)] => Source::File(path.clone()),
            [(_, url)] => {
                let lower = url.to_ascii_lowercase();
                if !lower.starts_with("http://") && !lower.starts_with("https://") {
                    return Err(OptionError::new("url", "must start with http:// or https://"));
                }
                Source::Url(url.clone())
            }
            [_, (second, _), ..] => {
                return Err(OptionError::new(second, "set only one of source, file or url"));
            }
        };
        let every_ms = match options::duration(options, "every", Duration::from_secs(1))? {
            None => 0,
            Some(every) => u32::try_from(every.as_millis()).map_err(|_| OptionError::new("every", "is too long"))?,
        };
        let icon = match options::string(options, "icon")? {
            None => None,
            Some(text) => Some(glyph::parse(&text).ok_or_else(|| {
                OptionError::new("icon", format!("\"{text}\" is not a character or a hex code point like \"E705\""))
            })?),
        };
        Ok(Self {
            source,
            every_ms,
            text: options::string(options, "text")?.unwrap_or_else(|| "{output}".into()),
            tooltip: options::string(options, "tooltip")?,
            icon,
            details: options::boolean(options, "details")?.unwrap_or(false),
            title: options::string(options, "title")?,
            live: options::boolean(options, "live")?.unwrap_or(false),
            peek: options::boolean(options, "peek")?.unwrap_or(false),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> Result<Config, OptionError> {
        Config::read(&toml::from_str(text).unwrap())
    }

    fn key(text: &str) -> Option<String> {
        read(text).unwrap_err().key
    }

    #[test]
    fn reads_sources_and_defaults() {
        let c = read("source = \"echo hi\"").unwrap();
        assert_eq!(c.source, Source::Command("echo hi".into()));
        assert_eq!((c.every_ms, c.text.as_str(), c.tooltip, c.icon, c.details), (0, "{output}", None, None, false));
        let c = read("url = \"https://x.test/a\"\nevery = \"5m\"\nicon = \"E774\"\ndetails = true").unwrap();
        assert_eq!(c.source, Source::Url("https://x.test/a".into()));
        assert_eq!((c.every_ms, c.icon, c.details), (300_000, Some('\u{E774}'), true));
        assert_eq!((c.title, c.live, c.peek), (None, false, false));
        let c = read("source = \"a\"\ntitle = \"VPN\"\nlive = true\npeek = true").unwrap();
        assert_eq!((c.title.as_deref(), c.live, c.peek), (Some("VPN"), true, true));
        assert_eq!(read("file = \"C:\\\\a.txt\"").unwrap().source, Source::File("C:\\a.txt".into()));
    }

    #[test]
    fn errors_name_the_option() {
        assert!(read("").unwrap_err().message.contains("one of source, file or url"));
        assert_eq!(key("source = \"a\"\nurl = \"https://b\""), Some("url".into()));
        assert_eq!(key("url = \"ftp://b\""), Some("url".into()));
        assert_eq!(key("source = \" \""), Some("source".into()));
        assert_eq!(key("source = \"a\"\nevery = \"500ms\""), Some("every".into()));
        assert_eq!(key("source = \"a\"\nicon = \"nope\""), Some("icon".into()));
        assert_eq!(key("source = \"a\"\ndetails = \"yes\""), Some("details".into()));
        assert_eq!(key("source = \"a\"\nlive = 1"), Some("live".into()));
        assert_eq!(key("source = \"a\"\ncolour = \"red\""), Some("colour".into()));
    }
}
