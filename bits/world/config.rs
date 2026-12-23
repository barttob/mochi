//! The world Bit's options: the places whose time it shows.

use mochi_core::pop::zones;

use crate::options::{self, OptionError, Options};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    pub name: String,
    /// Its Windows time zone key.
    pub zone: String,
}

const DEFAULT: [&str; 3] = ["London", "New York", "Tokyo"];
const MOST: usize = 8;

pub fn read(options: &Options) -> Result<Vec<Place>, OptionError> {
    options::only(options, &["places"])?;
    let places = match options.get("places") {
        None => DEFAULT.iter().map(|name| place(name, name)).collect::<Result<Vec<_>, _>>()?,
        Some(toml::Value::Array(values)) => values.iter().map(entry).collect::<Result<_, _>>()?,
        Some(_) => return Err(OptionError::new("places", "must be a list, e.g. [\"London\", \"Tokyo\"]")),
    };
    if !(1..=MOST).contains(&places.len()) {
        return Err(OptionError::new("places", format!("must have 1 to {MOST} places")));
    }
    Ok(places)
}

/// `"London"`, or `{ name = "Ana", zone = "Lisbon" }`.
fn entry(value: &toml::Value) -> Result<Place, OptionError> {
    if let Some(name) = value.as_str() {
        return place(name, name);
    }
    let table = value.as_table().filter(|table| table.len() == 2);
    let text = |key| table.and_then(|table| table.get(key)).and_then(toml::Value::as_str);
    match (text("name"), text("zone")) {
        (Some(name), Some(zone)) if !name.trim().is_empty() => place(name, zone),
        _ => Err(OptionError::new("places", "each must be a city, or { name = \"Ana\", zone = \"Lisbon\" }")),
    }
}

fn place(name: &str, zone: &str) -> Result<Place, OptionError> {
    let zone = zones::key(zone).ok_or_else(|| {
        let hint = "use a large city in the same time zone: { name = \"…\", zone = \"Berlin\" }";
        OptionError::new("places", format!("does not know where \"{zone}\" is; {hint}"))
    })?;
    Ok(Place { name: name.trim().to_string(), zone: zone.to_string() })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> Result<Vec<Place>, OptionError> {
        read(&toml::from_str(text).unwrap())
    }

    #[test]
    fn reads_cities_and_named_zones() {
        assert_eq!(parse("").unwrap().len(), 3);
        let places = parse("places = [\"Kraków\", { name = \"Ana\", zone = \"lisbon\" }]").unwrap();
        let read: Vec<_> = places.iter().map(|p| (p.name.as_str(), p.zone.as_str())).collect();
        assert_eq!(read, [("Kraków", "Central European Standard Time"), ("Ana", "GMT Standard Time")]);
        assert_eq!(parse("places = [\"Tokyo Standard Time\"]").unwrap()[0].zone, "Tokyo Standard Time");
    }

    #[test]
    fn explains_bad_values() {
        assert!(parse("places = [\"Atlantis\"]").unwrap_err().message.contains("Atlantis"));
        for bad in ["places = \"London\"", "places = []", "places = [3]", "places = [{ name = \"Ana\" }]"] {
            assert_eq!(parse(bad).unwrap_err().key.as_deref(), Some("places"), "{bad}");
        }
        assert_eq!(parse("zones = []").unwrap_err().key.as_deref(), Some("zones"));
    }
}
