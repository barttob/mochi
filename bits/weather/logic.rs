//! Open-Meteo's addresses and answers: finding a place, its forecast, and what the weather codes mean.

use mochi_core::json::{self, Json};
use mochi_core::time::LocalTime;

use super::config::Place;
use crate::format::percent_encode;

/// A place on the map.
#[derive(Clone, Debug, PartialEq)]
pub struct Spot {
    /// Empty when only its coordinates are known.
    pub name: String,
    pub latitude: f64,
    pub longitude: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Forecast {
    /// When `now` was, on the clock there.
    pub at: LocalTime,
    pub now: Now,
    /// The hours to come, this one first.
    pub hours: Vec<Hour>,
    /// Today first.
    pub days: Vec<Day>,
}

/// Temperatures are in the units asked for.
#[derive(Clone, Debug, PartialEq)]
pub struct Now {
    pub sky: Sky,
    pub temperature: i32,
    pub feels: i32,
    pub wind: i32,
    pub humidity: i32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Hour {
    pub at: LocalTime,
    pub sky: Sky,
    pub temperature: i32,
    /// The chance of rain or snow, in percent.
    pub rain: i32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Day {
    /// 0 for Sunday.
    pub weekday: u8,
    pub sky: Sky,
    pub low: i32,
    pub high: i32,
    pub rain: i32,
}

/// A WMO weather code, by day or by night.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sky {
    pub code: i32,
    pub day: bool,
}

impl Sky {
    pub fn words(self) -> &'static str {
        match self.code {
            0 => "Clear",
            1 => "Mostly clear",
            2 => "Partly cloudy",
            3 => "Overcast",
            45 | 48 => "Fog",
            51 | 53 | 55 => "Drizzle",
            56 | 57 => "Freezing drizzle",
            61 => "Light rain",
            63 => "Rain",
            65 => "Heavy rain",
            66 | 67 => "Freezing rain",
            71 => "Light snow",
            73 | 77 => "Snow",
            75 => "Heavy snow",
            80..=82 => "Showers",
            85 | 86 => "Snow showers",
            95 => "Thunderstorm",
            96 | 99 => "Thunderstorm with hail",
            _ => "",
        }
    }

    /// An emoji; the selector after some makes Windows draw them in colour. Fog is a cloud too: its own emoji is a white
    /// square.
    pub fn icon(self) -> &'static str {
        match self.code {
            0 | 1 if !self.day => "\u{1F319}",
            0 | 1 => "\u{2600}\u{FE0F}",
            2 if self.day => "\u{26C5}",
            51..=67 | 80..=82 => "\u{1F327}\u{FE0F}",
            71..=77 | 85 | 86 => "\u{1F328}\u{FE0F}",
            95..=99 => "\u{26C8}\u{FE0F}",
            _ => "\u{2601}\u{FE0F}",
        }
    }
}

/// Where to look a name up.
pub fn search_url(name: &str) -> String {
    let name = percent_encode(name);
    format!("https://geocoding-api.open-meteo.com/v1/search?name={name}&count=20&language=en&format=json")
}

/// Two decimals are about a kilometre: enough for weather, and no more than the server has to know.
pub fn forecast_url(latitude: f64, longitude: f64, fahrenheit: bool) -> String {
    let units = if fahrenheit { "&temperature_unit=fahrenheit&wind_speed_unit=mph" } else { "" };
    format!(
        "https://api.open-meteo.com/v1/forecast?latitude={latitude:.2}&longitude={longitude:.2}\
         &current=temperature_2m,apparent_temperature,weather_code,is_day,wind_speed_10m,relative_humidity_2m\
         &hourly=temperature_2m,weather_code,is_day,precipitation_probability\
         &daily=weather_code,temperature_2m_max,temperature_2m_min,precipitation_probability_max\
         &forecast_hours=6&forecast_days=5&timezone=auto{units}"
    )
}

/// The best known place an answer to `search_url` has for `place`, in its region if it names one.
pub fn find(answer: &str, place: &Place) -> Result<Spot, String> {
    let (name, region) = match place {
        Place::At(latitude, longitude) => {
            return Ok(Spot { name: String::new(), latitude: *latitude, longitude: *longitude });
        }
        Place::Named { name, region } => (name, region.as_ref().map(|region| region.to_lowercase())),
    };
    let answer = json::parse(answer).ok_or("Open-Meteo's answer could not be read")?;
    let found = answer.get("results").map(Json::items).unwrap_or_default().iter().find(|result| {
        let Some(region) = &region else { return true };
        let is = |key| result.get(key).and_then(Json::as_str).is_some_and(|text| text.to_lowercase() == *region);
        ["country", "country_code", "admin1", "admin2"].into_iter().any(is)
    });
    let spot = found.and_then(|result| {
        let number = |key| result.get(key).and_then(Json::as_f64);
        let name = result.get("name").and_then(Json::as_str)?.to_string();
        Some(Spot { name, latitude: number("latitude")?, longitude: number("longitude")? })
    });
    spot.ok_or_else(|| format!("There is no place called \"{name}\"{}", region.map_or("", |_| " there")))
}

/// Reads an answer to `forecast_url`.
pub fn read(answer: &str) -> Option<Forecast> {
    let answer = json::parse(answer)?;
    let whole = |value: &Json| value.as_f64().map(|number| number.round() as i32);
    let current = answer.get("current")?;
    let now = |key: &str| current.get(key).and_then(whole);
    let hourly = answer.get("hourly")?;
    let daily = answer.get("daily")?;
    let cell = |table: &Json, key: &str, i: usize| table.get(key)?.items().get(i).and_then(whole);
    let times = |table: &Json| -> Option<Vec<String>> {
        Some(table.get("time")?.items().iter().filter_map(|time| time.as_str().map(String::from)).collect())
    };
    let hours = times(hourly)?.into_iter().enumerate().filter_map(|(i, time)| {
        Some(Hour {
            at: LocalTime::from_iso(&time)?,
            sky: Sky { code: cell(hourly, "weather_code", i)?, day: cell(hourly, "is_day", i)? == 1 },
            temperature: cell(hourly, "temperature_2m", i)?,
            // Some models have no probabilities.
            rain: cell(hourly, "precipitation_probability", i).unwrap_or(0),
        })
    });
    let days = times(daily)?.into_iter().enumerate().filter_map(|(i, date)| {
        Some(Day {
            weekday: LocalTime::from_iso(&format!("{date}T00:00"))?.weekday,
            sky: Sky { code: cell(daily, "weather_code", i)?, day: true },
            low: cell(daily, "temperature_2m_min", i)?,
            high: cell(daily, "temperature_2m_max", i)?,
            rain: cell(daily, "precipitation_probability_max", i).unwrap_or(0),
        })
    });
    Some(Forecast {
        at: LocalTime::from_iso(current.get("time")?.as_str()?)?,
        now: Now {
            sky: Sky { code: now("weather_code")?, day: now("is_day")? == 1 },
            temperature: now("temperature_2m")?,
            feels: now("apparent_temperature")?,
            wind: now("wind_speed_10m")?,
            humidity: now("relative_humidity_2m")?,
        },
        hours: hours.collect(),
        days: days.collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(name: &str, region: Option<&str>) -> Place {
        Place::Named { name: name.into(), region: region.map(String::from) }
    }

    #[test]
    fn finds_places() {
        let answer = r#"{"results":[
            {"name":"Krakow","latitude":50.06143,"longitude":19.93658,"country_code":"PL","country":"Poland"},
            {"name":"Krakow","latitude":44.76166,"longitude":-88.25149,"country_code":"US","admin1":"Wisconsin"}]}"#;
        assert_eq!(find(answer, &named("Kraków", None)).unwrap().latitude, 50.06143);
        assert_eq!(find(answer, &named("Krakow", Some("wisconsin"))).unwrap().longitude, -88.25149);
        assert_eq!(find(answer, &named("Krakow", Some("US"))).unwrap().longitude, -88.25149);
        let missing = |answer, region| find(answer, &named("Krakow", region)).unwrap_err();
        assert_eq!(missing(answer, Some("Spain")), "There is no place called \"Krakow\" there");
        assert_eq!(missing(r#"{"generationtime_ms":0.5}"#, None), "There is no place called \"Krakow\"");
        assert!(missing("<html>", None).contains("could not be read"));
    }

    #[test]
    fn addresses_carry_only_what_is_needed() {
        assert!(search_url("Kraków").contains("name=Krak%C3%B3w&"));
        let url = forecast_url(50.06143, -19.93658, true);
        assert!(url.contains("latitude=50.06&longitude=-19.94&"), "{url}");
        assert!(url.ends_with("&temperature_unit=fahrenheit&wind_speed_unit=mph"));
        assert!(!url.contains(' '), "{url}");
        assert!(!forecast_url(0.0, 0.0, false).contains("unit"));
    }

    #[test]
    fn reads_a_forecast() {
        let forecast = read(super::super::SAMPLE).unwrap();
        assert_eq!(forecast.at.to_iso(), "2026-12-16T09:30");
        assert_eq!((forecast.now.temperature, forecast.now.feels), (3, 0));
        assert_eq!(forecast.now.sky, Sky { code: 2, day: true });
        assert_eq!((forecast.hours.len(), forecast.days.len()), (6, 5));
        assert_eq!((forecast.hours[4].at.hour, forecast.hours[4].rain), (13, 55));
        assert_eq!(forecast.days[0].weekday, 3);
        assert_eq!((forecast.days[2].low, forecast.days[2].high), (-4, 1));
        for bad in ["", "{}", r#"{"error":true,"reason":"x"}"#] {
            assert_eq!(read(bad), None, "{bad}");
        }
        let without = super::super::SAMPLE.replace("precipitation_probability", "other");
        assert_eq!(read(&without).unwrap().hours[4].rain, 0, "not every model has probabilities");
    }

    #[test]
    fn every_code_has_words_and_an_icon() {
        for code in [0, 1, 2, 3, 45, 48, 51, 53, 55, 56, 57, 61, 63, 65, 66, 67, 71, 73, 75, 77, 80, 81, 82, 85, 86] {
            assert!(!Sky { code, day: true }.words().is_empty(), "{code}");
        }
        let icon = |code, day| Sky { code, day }.icon();
        assert_ne!(icon(0, true), icon(0, false), "no sun at night");
        assert_ne!(icon(2, true), icon(2, false));
        assert_ne!(icon(63, true), icon(73, true));
    }
}
