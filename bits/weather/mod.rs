//! The weather Bit: now, the next hours and the next days at one place, from Open-Meteo. It asks nobody until
//! mochi.toml names a place.

mod config;
mod logic;
mod view;

use mochi_core::events::{Event, Need, Source};
use mochi_core::time::LocaleNames;
use mochi_ui::{Node, glyph};

use crate::bit::{Bit, BitContext, Glance, Kind, Tile};
use crate::options::{OptionError, Options};
use config::{Config, Place};
use logic::{Forecast, Spot};

pub const KIND: Kind = Kind {
    name: "weather",
    summary: "The weather at a place you name, from Open-Meteo: now, the next hours and the next days",
    create,
    sample,
};

/// An answer for Krakow, as the sample shows it.
const SAMPLE: &str = r#"{"current":{"time":"2026-12-16T09:30","temperature_2m":3.4,"apparent_temperature":-0.4,
"weather_code":2,"is_day":1,"wind_speed_10m":11.2,"relative_humidity_2m":81},
"hourly":{"time":["2026-12-16T09:00","2026-12-16T10:00","2026-12-16T11:00","2026-12-16T12:00","2026-12-16T13:00",
"2026-12-16T14:00"],"temperature_2m":[3.1,3.9,4.6,5.2,4.8,4.1],"weather_code":[2,1,0,3,61,63],"is_day":[1,1,1,1,1,1],
"precipitation_probability":[0,0,5,20,55,70]},
"daily":{"time":["2026-12-16","2026-12-17","2026-12-18","2026-12-19","2026-12-20"],"weather_code":[63,3,73,45,0],
"temperature_2m_max":[5.2,3.0,1.1,2.4,6.3],"temperature_2m_min":[-0.6,-1.5,-4.2,-3.1,0.2],
"precipitation_probability_max":[70,10,65,5,0]}}"#;

fn sample() -> Vec<Event> {
    let place = r#"{"results":[{"name":"Krakow","latitude":50.06143,"longitude":19.93658}]}"#;
    let answer = |key: &str, body: &str| Event::Output { key: key.into(), result: Ok(body.into()) };
    vec![answer("weather:place:Krakow", place), answer("weather:forecast:50.06,19.94,C", SAMPLE)]
}

fn create(options: &Options, ctx: &BitContext) -> Result<Box<dyn Bit>, OptionError> {
    let config = config::read(options)?;
    let spot = match &config.place {
        Some(place @ Place::At(..)) => logic::find("", place).ok(),
        _ => None,
    };
    let locale = ctx.locale.clone();
    Ok(Box::new(Weather { id: ctx.id.to_string(), config, locale, spot, forecast: None, problem: None }))
}

struct Weather {
    id: String,
    config: Config,
    locale: LocaleNames,
    /// Where the place is, once found.
    spot: Option<Spot>,
    /// The last forecast, kept when a later one fails.
    forecast: Option<Forecast>,
    /// Why the last answer was of no use.
    problem: Option<String>,
}

impl Weather {
    /// What is asked for next: where the place is, then its forecast. The key names what was asked, so an answer about
    /// a place no longer in mochi.toml is never taken for this one.
    fn question(&self) -> Option<(String, String)> {
        match (&self.spot, self.config.place.as_ref()?) {
            (Some(Spot { latitude, longitude, .. }), _) => {
                let unit = if self.config.fahrenheit { 'F' } else { 'C' };
                Some((
                    format!("{}:forecast:{latitude:.2},{longitude:.2},{unit}", self.id),
                    logic::forecast_url(*latitude, *longitude, self.config.fahrenheit),
                ))
            }
            (None, Place::Named { name, .. }) => Some((format!("{}:place:{name}", self.id), logic::search_url(name))),
            (None, Place::At(..)) => None,
        }
    }

    fn take(&mut self, answer: &str) -> Result<(), String> {
        match &self.spot {
            Some(_) => {
                self.forecast = Some(logic::read(answer).ok_or("Open-Meteo's answer could not be read")?);
            }
            None => {
                if let Some(place) = &self.config.place {
                    self.spot = Some(logic::find(answer, place)?);
                }
            }
        }
        Ok(())
    }

    fn place(&self) -> &str {
        self.spot.as_ref().map_or("", |spot| spot.name.as_str())
    }
}

impl Bit for Weather {
    fn title(&self) -> String {
        "Weather".into()
    }

    fn needs(&self) -> Vec<Need> {
        let ask = |(key, url)| Need::Output { key, source: Source::Url(url), every_ms: self.config.every_ms };
        self.question().map(ask).into_iter().collect()
    }

    fn update(&mut self, event: &Event) -> bool {
        let Event::Output { key, result } = event else { return false };
        if self.question().is_none_or(|(asked, _)| asked != *key) {
            return false;
        }
        let before = (self.spot.clone(), self.forecast.clone(), self.problem.clone());
        self.problem = match result {
            Ok(answer) => self.take(answer).err(),
            Err(problem) => Some(problem.clone()),
        };
        before != (self.spot.clone(), self.forecast.clone(), self.problem.clone())
    }

    fn closed(&self) -> Node {
        view::closed(self.forecast.as_ref())
    }

    fn open(&self) -> Option<Node> {
        let wind = if self.config.fahrenheit { "mph" } else { "km/h" };
        Some(match (&self.forecast, &self.problem) {
            (Some(forecast), problem) => view::open(self.place(), forecast, wind, problem.as_deref(), &self.locale),
            (None, _) if self.config.place.is_none() => view::message("Say where you are to see the weather", true),
            (None, Some(problem)) => view::message(problem, false),
            (None, None) => view::message("Asking for the weather…", false),
        })
    }

    fn tooltip(&self) -> Option<String> {
        let Some(forecast) = &self.forecast else { return Some("Weather".into()) };
        let place = if self.place().is_empty() { "Weather" } else { self.place() };
        let now = &forecast.now;
        let (warm, feels) = (view::degrees(now.temperature), view::degrees(now.feels));
        Some(format!("{place}: {}, {warm}, feels like {feels}", now.sky.words()))
    }

    fn glance(&self) -> Vec<Glance> {
        let Some(forecast) = &self.forecast else { return Vec::new() };
        let place = if self.place().is_empty() { "Weather" } else { self.place() };
        let today = forecast.days.first();
        let note = today.map(|day| format!("{} / {}", view::degrees(day.low), view::degrees(day.high)));
        let now = &forecast.now;
        let line = format!("{} {} {}", now.sky.icon(), view::degrees(now.temperature), now.sky.words());
        vec![Glance::Tile(Tile { note: note.unwrap_or_default(), line, ..Tile::new(glyph::CLOUD, place) })]
    }
}

#[cfg(test)]
mod tests {
    use mochi_core::command::Action;

    use super::*;

    fn bit(options: &str) -> Box<dyn Bit> {
        create(&toml::from_str(options).unwrap(), &BitContext { id: "weather", locale: &LocaleNames::english() })
            .unwrap()
    }

    fn asks(bit: &dyn Bit) -> Vec<String> {
        let url = |need| match need {
            Need::Output { source: Source::Url(url), .. } => url,
            other => panic!("unexpected {other:?}"),
        };
        bit.needs().into_iter().map(url).collect()
    }

    #[test]
    fn asks_nobody_without_a_place() {
        let mut bit = bit("");
        assert!(bit.needs().is_empty());
        for event in sample() {
            assert!(!bit.update(&event));
        }
        assert!(bit.open().unwrap().actions().contains(&Action::command("config.open")));
        assert!(bit.glance().is_empty());
    }

    #[test]
    fn finds_the_place_then_shows_its_weather() {
        let mut bit = bit("place = \"Krakow\"");
        assert!(asks(bit.as_ref())[0].starts_with("https://geocoding-api.open-meteo.com/"));
        let [place, forecast] = &sample()[..] else { panic!("two answers") };
        assert!(!bit.update(forecast), "not asked for yet");
        assert!(bit.update(place));
        assert!(asks(bit.as_ref())[0].starts_with("https://api.open-meteo.com/"));
        assert!(bit.update(forecast));
        assert!(!bit.update(forecast));
        assert_eq!(bit.closed().texts()[1], "3°");
        assert_eq!(bit.tooltip().unwrap(), "Krakow: Partly cloudy, 3°, feels like 0°");
        let [Glance::Tile(tile)] = &bit.glance()[..] else { panic!("one card") };
        assert_eq!((tile.title.as_str(), tile.note.as_str()), ("Krakow", "-1° / 5°"));

        // A failure keeps what is known and says so.
        let Event::Output { key, .. } = forecast else { unreachable!() };
        assert!(bit.update(&Event::Output { key: key.clone(), result: Err("offline".into()) }));
        let texts = bit.open().unwrap();
        assert!(texts.texts().contains(&"offline") && texts.texts().contains(&"3°"));
        assert!(bit.update(forecast));
        assert!(!bit.open().unwrap().texts().contains(&"offline"));
    }

    #[test]
    fn a_new_copy_catches_up_in_any_order() {
        let [place, forecast] = &sample()[..] else { panic!("two answers") };
        for known in [[place, forecast], [forecast, place]] {
            let mut bit = bit("place = \"Krakow\"");
            crate::catch_up(bit.as_mut(), known.into_iter());
            assert_eq!(bit.closed().texts()[1], "3°");
        }
    }

    #[test]
    fn coordinates_need_no_search_and_units_change_the_question() {
        let celsius = bit("place = \"50.06, 19.94\"");
        assert!(asks(celsius.as_ref())[0].contains("latitude=50.06&longitude=19.94"));
        let mut fahrenheit = bit("place = \"50.06, 19.94\"\nunits = \"fahrenheit\"");
        assert_ne!(celsius.needs(), fahrenheit.needs());
        assert!(!fahrenheit.update(&sample()[1]), "an answer in Celsius is not for this one");
    }

    #[test]
    fn a_place_nobody_knows_is_explained() {
        let mut bit = bit("place = \"Krakow, Spain\"");
        assert!(bit.update(&sample()[0]));
        assert_eq!(bit.open().unwrap().texts(), ["There is no place called \"Krakow\" there"]);
        assert!(asks(bit.as_ref())[0].starts_with("https://geocoding-api"));
    }
}
