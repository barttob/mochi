//! The weather Bit's options: where, in which units and how often. Without a place it asks nobody.

use std::time::Duration;

use crate::options::{self, OptionError, Options};

#[derive(Clone, Debug, PartialEq)]
pub enum Place {
    /// A name to look up, and the country or region it is in, if given.
    Named { name: String, region: Option<String> },
    /// Latitude and longitude.
    At(f64, f64),
}

#[derive(Debug, PartialEq)]
pub struct Config {
    pub place: Option<Place>,
    pub fahrenheit: bool,
    pub every_ms: u32,
}

pub fn read(options: &Options) -> Result<Config, OptionError> {
    options::only(options, &["place", "units", "every"])?;
    let place = options::string(options, "place")?.filter(|text| !text.trim().is_empty());
    let fahrenheit = match options::string(options, "units")?.as_deref() {
        None | Some("celsius") => false,
        Some("fahrenheit") => true,
        Some(_) => return Err(OptionError::new("units", "must be celsius or fahrenheit")),
    };
    let every = options::duration(options, "every", Duration::from_secs(600))?.unwrap_or(Duration::from_secs(1800));
    let every_ms = u32::try_from(every.as_millis()).map_err(|_| OptionError::new("every", "is too long"))?;
    Ok(Config { place: place.map(|text| parse(&text)).transpose()?, fahrenheit, every_ms })
}

/// `Kraków`, `Springfield, Illinois` or `50.06, 19.94`.
fn parse(text: &str) -> Result<Place, OptionError> {
    let (first, second) = match text.split_once(',') {
        Some((first, second)) => (first.trim(), Some(second.trim()).filter(|text| !text.is_empty())),
        None => (text.trim(), None),
    };
    if let Some(second) = second
        && let (Ok(latitude), Ok(longitude)) = (first.parse::<f64>(), second.parse::<f64>())
    {
        if !(-90.0..=90.0).contains(&latitude) || !(-180.0..=180.0).contains(&longitude) {
            return Err(OptionError::new("place", "latitude goes from -90 to 90 and longitude from -180 to 180"));
        }
        return Ok(Place::At(latitude, longitude));
    }
    if first.chars().count() < 2 {
        return Err(OptionError::new("place", "must be a city, or latitude and longitude such as \"50.06, 19.94\""));
    }
    Ok(Place::Named { name: first.into(), region: second.map(String::from) })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn place(text: &str) -> Result<Option<Place>, OptionError> {
        read(&toml::from_str(&format!("place = \"{text}\"")).unwrap()).map(|config| config.place)
    }

    #[test]
    fn has_no_place_unless_told() {
        let none = Config { place: None, fahrenheit: false, every_ms: 1_800_000 };
        assert_eq!(read(&Options::new()).unwrap(), none);
        assert_eq!(place(" ").unwrap(), None);
    }

    #[test]
    fn reads_names_and_coordinates() {
        let named = |name: &str, region: Option<&str>| {
            Some(Place::Named { name: name.into(), region: region.map(String::from) })
        };
        assert_eq!(place("Kraków").unwrap(), named("Kraków", None));
        assert_eq!(place("Springfield, Illinois").unwrap(), named("Springfield", Some("Illinois")));
        assert_eq!(place("50.06, -19.94").unwrap(), Some(Place::At(50.06, -19.94)));
        for bad in ["95, 10", "10, 181", "nan, 3", "x"] {
            assert_eq!(place(bad).unwrap_err().key.as_deref(), Some("place"), "{bad}");
        }
    }

    #[test]
    fn explains_bad_values() {
        for (text, key) in [("units = \"kelvin\"", "units"), ("every = \"5m\"", "every"), ("city = \"x\"", "city")] {
            assert_eq!(read(&toml::from_str(text).unwrap()).unwrap_err().key.as_deref(), Some(key));
        }
    }
}
