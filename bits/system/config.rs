//! The system Bit's options: how often to sample and which readings the Bar shows.

use std::time::Duration;

use mochi_core::events::SystemDetail;

use crate::options::{self, OptionError, Options};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Item {
    Cpu,
    Memory,
    Network,
    /// The busiest graphics card.
    Gpu,
    /// The graphics card's.
    Temperature,
    /// How full the drive with Windows on it is.
    Disk,
}

const ITEMS: [(&str, Item); 6] = [
    ("cpu", Item::Cpu),
    ("memory", Item::Memory),
    ("network", Item::Network),
    ("gpu", Item::Gpu),
    ("temperature", Item::Temperature),
    ("disk", Item::Disk),
];

/// `"cpu", "memory", …`.
fn names() -> String {
    ITEMS.map(|(name, _)| format!("\"{name}\"")).join(", ")
}

#[derive(Debug)]
pub struct Config {
    pub every_ms: u32,
    pub show: Vec<Item>,
}

impl Config {
    /// The costly readings the closed look shows.
    pub fn detail(&self) -> SystemDetail {
        SystemDetail {
            network: self.show.contains(&Item::Network),
            gpus: self.show.iter().any(|item| matches!(item, Item::Gpu | Item::Temperature)),
        }
    }

    pub fn read(options: &Options) -> Result<Self, OptionError> {
        options::only(options, &["every", "show"])?;
        let every = options::duration(options, "every", Duration::from_millis(500))?.unwrap_or(Duration::from_secs(2));
        let every_ms = u32::try_from(every.as_millis()).map_err(|_| OptionError::new("every", "is too long"))?;
        let show = match options.get("show") {
            None => vec![Item::Cpu, Item::Memory],
            Some(toml::Value::Array(values)) => {
                let mut show = Vec::new();
                for value in values {
                    let known = ITEMS.iter().find(|(name, _)| value.as_str() == Some(name));
                    let Some((_, item)) = known else {
                        let value = value.as_str().map_or_else(|| "each entry".into(), |text| format!("\"{text}\""));
                        return Err(OptionError::new("show", format!("{value} is not one of {}", names())));
                    };
                    if !show.contains(item) {
                        show.push(*item);
                    }
                }
                if show.is_empty() {
                    return Err(OptionError::new("show", format!("must list at least one of {}", names())));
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
        let c = read("show = [\"gpu\", \"temperature\", \"disk\", \"gpu\"]").unwrap();
        assert_eq!(c.show, [Item::Gpu, Item::Temperature, Item::Disk]);
    }

    #[test]
    fn errors_name_the_option() {
        assert_eq!(read("every = \"100ms\"").unwrap_err().key.as_deref(), Some("every"));
        let error = read("show = [\"fans\"]").unwrap_err();
        assert_eq!(error.key.as_deref(), Some("show"));
        assert!(error.message.starts_with("\"fans\" is not one of \"cpu\", \"memory\""), "{error}");
        assert_eq!(read("show = []").unwrap_err().key.as_deref(), Some("show"));
        assert_eq!(read("show = \"cpu\"").unwrap_err().key.as_deref(), Some("show"));
        assert_eq!(read("disk = true").unwrap_err().key.as_deref(), Some("disk"));
    }
}
