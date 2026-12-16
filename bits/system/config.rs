//! The system Bit's options: how often to sample and which readings the Bar shows.

use std::time::Duration;

use crate::options::{self, OptionError, Options};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Item {
    Cpu,
    Memory,
    Network,
}

#[derive(Debug)]
pub struct Config {
    pub every_ms: u32,
    pub show: Vec<Item>,
}

impl Config {
    pub fn read(options: &Options) -> Result<Self, OptionError> {
        options::only(options, &["every", "show"])?;
        let every = options::duration(options, "every", Duration::from_millis(500))?.unwrap_or(Duration::from_secs(2));
        let every_ms = u32::try_from(every.as_millis()).map_err(|_| OptionError::new("every", "is too long"))?;
        let show = match options.get("show") {
            None => vec![Item::Cpu, Item::Memory],
            Some(toml::Value::Array(values)) => {
                let mut show = Vec::new();
                for value in values {
                    let item = match value.as_str() {
                        Some("cpu") => Item::Cpu,
                        Some("memory") => Item::Memory,
                        Some("network") => Item::Network,
                        _ => {
                            return Err(OptionError::new(
                                "show",
                                format!("{value:?} is not one of \"cpu\", \"memory\", \"network\""),
                            ));
                        }
                    };
                    if !show.contains(&item) {
                        show.push(item);
                    }
                }
                if show.is_empty() {
                    return Err(OptionError::new("show", "must list at least one of \"cpu\", \"memory\", \"network\""));
                }
                show
            }
            Some(_) => return Err(OptionError::new("show", "must be a list like [\"cpu\", \"memory\"]")),
        };
        Ok(Self { every_ms, show })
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
        let c = read("").unwrap();
        assert_eq!((c.every_ms, c.show), (2000, vec![Item::Cpu, Item::Memory]));
        let c = read("every = \"500ms\"\nshow = [\"network\", \"cpu\"]").unwrap();
        assert_eq!((c.every_ms, c.show), (500, vec![Item::Network, Item::Cpu]));
    }

    #[test]
    fn errors_name_the_option() {
        assert_eq!(read("every = \"100ms\"").unwrap_err().key.as_deref(), Some("every"));
        assert_eq!(read("show = [\"gpu\"]").unwrap_err().key.as_deref(), Some("show"));
        assert_eq!(read("show = []").unwrap_err().key.as_deref(), Some("show"));
        assert_eq!(read("show = \"cpu\"").unwrap_err().key.as_deref(), Some("show"));
        assert_eq!(read("disk = true").unwrap_err().key.as_deref(), Some("disk"));
    }
}
