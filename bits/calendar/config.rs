//! The calendar Bit's options.

use std::time::Duration;

use crate::options::{self, OptionError, Options};

#[derive(Debug, PartialEq, Eq)]
pub struct Config {
    /// ICS addresses to fetch, `webcal:` already turned into `https:`.
    pub links: Vec<String>,
    /// How often to fetch them again.
    pub every_ms: u32,
}

impl Config {
    pub fn read(options: &Options) -> Result<Self, OptionError> {
        options::only(options, &["links", "every"])?;
        let links = match options.get("links") {
            None => Vec::new(),
            Some(toml::Value::Array(values)) => values.iter().map(link).collect::<Result<_, _>>()?,
            Some(_) => {
                return Err(OptionError::new("links", "must be a list of addresses, e.g. [\"https://…/basic.ics\"]"));
            }
        };
        let every =
            options::duration(options, "every", Duration::from_secs(60))?.unwrap_or(Duration::from_secs(15 * 60));
        let every_ms = u32::try_from(every.as_millis()).map_err(|_| OptionError::new("every", "is too long"))?;
        Ok(Self { links, every_ms })
    }
}

/// An `http(s)://` or `webcal(s)://` address, as `http(s)://`.
fn link(value: &toml::Value) -> Result<String, OptionError> {
    let text = value.as_str().map(str::trim).unwrap_or_default();
    let lower = text.to_ascii_lowercase();
    let address = if let Some(rest) =
        ["webcals://", "webcal://"].iter().find_map(|p| lower.starts_with(p).then(|| &text[p.len()..]))
    {
        format!("https://{rest}")
    } else if lower.starts_with("https://") || lower.starts_with("http://") {
        text.to_string()
    } else {
        return Err(OptionError::new("links", format!("\"{text}\" is not an http(s) or webcal address")));
    };
    Ok(address)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> Result<Config, OptionError> {
        Config::read(&toml::from_str(text).unwrap())
    }

    #[test]
    fn defaults() {
        assert_eq!(read("").unwrap(), Config { links: Vec::new(), every_ms: 15 * 60 * 1000 });
    }

    #[test]
    fn reads_links_and_interval() {
        let config = read("links = [\"webcal://example.com/a.ics\", \"https://x.org/b.ics\"]\nevery = \"5m\"").unwrap();
        assert_eq!(config.links, ["https://example.com/a.ics", "https://x.org/b.ics"]);
        assert_eq!(config.every_ms, 300_000);
    }

    #[test]
    fn explains_bad_values() {
        assert_eq!(read("links = \"https://x\"").unwrap_err().key.as_deref(), Some("links"));
        assert!(read("links = [\"ftp://x\"]").unwrap_err().message.contains("ftp://x"));
        assert!(read("links = [3]").unwrap_err().message.contains("not an http(s)"));
        assert!(read("every = \"30s\"").unwrap_err().message.contains("at least"));
        assert_eq!(read("colour = 1").unwrap_err().key.as_deref(), Some("colour"));
    }
}
