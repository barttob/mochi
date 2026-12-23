//! The world Bit: what time it is in other places.

mod config;
mod logic;
mod view;

use mochi_core::events::{Event, Need};
use mochi_core::time::{LocalTime, LocaleNames, ZoneOffsets};
use mochi_ui::{Node, glyph};

use crate::bit::{Bit, BitContext, Glance, Kind, Tile};
use crate::clock::logic::{Piece, parse, render, uses_seconds};
use crate::options::{OptionError, Options};
use config::Place;
use view::Reading;

pub const KIND: Kind = Kind { name: "world", summary: "What time it is in other places", create, sample };

/// How many places show on the Bar and on the home tab.
const FEW: usize = 2;

fn sample() -> Vec<Event> {
    let zone = |zone: &str, offset| ZoneOffsets { zone: zone.into(), offsets: vec![(0, offset)] };
    let now = LocalTime::on_date(2026, 12, 16, 17, 41).unwrap_or_default();
    vec![
        Event::Zones(vec![
            zone("GMT Standard Time", 0),
            zone("Eastern Standard Time", -300),
            zone("Tokyo Standard Time", 540),
        ]),
        Event::Time(LocalTime { utc_offset_minutes: 60, ..now }),
    ]
}

fn create(options: &Options, ctx: &BitContext) -> Result<Box<dyn Bit>, OptionError> {
    Ok(Box::new(World {
        places: config::read(options)?.into_iter().map(|place| (place, None)).collect(),
        time: parse(&ctx.locale.short_time),
        locale: ctx.locale.clone(),
        now: None,
        readings: Vec::new(),
    }))
}

struct World {
    places: Vec<(Place, Option<ZoneOffsets>)>,
    time: Vec<Piece>,
    locale: LocaleNames,
    now: Option<LocalTime>,
    /// What is shown; places whose zone is not known yet are missing.
    readings: Vec<Reading>,
}

impl World {
    /// Works the readings out again; true when one changed.
    fn read(&mut self) -> bool {
        let Some(now) = self.now else { return false };
        let read = |(place, zone): &(Place, Option<ZoneOffsets>)| {
            let offset = zone.as_ref()?.at(logic::utc(&now));
            let there = logic::there(&now, offset);
            Some(Reading {
                name: place.name.clone(),
                time: render(&self.time, &there, &self.locale),
                compared: logic::compared(&now, offset),
                day: logic::is_day(&there),
            })
        };
        let readings = self.places.iter().filter_map(read).collect();
        std::mem::replace(&mut self.readings, readings) != self.readings
    }

    fn few(&self) -> &[Reading] {
        &self.readings[..self.readings.len().min(FEW)]
    }
}

impl Bit for World {
    fn title(&self) -> String {
        "World clock".into()
    }

    fn needs(&self) -> Vec<Need> {
        let mut zones: Vec<String> = self.places.iter().map(|(place, _)| place.zone.clone()).collect();
        zones.sort();
        zones.dedup();
        vec![Need::Clock { seconds: uses_seconds(&self.time) }, Need::Zones(zones)]
    }

    fn update(&mut self, event: &Event) -> bool {
        match event {
            Event::Time(now) => self.now = Some(*now),
            // Another World Bit may have asked for other zones.
            Event::Zones(zones) => {
                for (place, known) in &mut self.places {
                    if let Some(zone) = zones.iter().find(|zone| zone.zone == place.zone) {
                        *known = Some(zone.clone());
                    }
                }
            }
            _ => return false,
        }
        self.read()
    }

    fn closed(&self) -> Node {
        view::closed(self.few())
    }

    fn open(&self) -> Option<Node> {
        (!self.readings.is_empty()).then(|| view::open(&self.readings))
    }

    fn tooltip(&self) -> Option<String> {
        let lines: Vec<String> = self.readings.iter().map(|r| format!("{} {}", r.name, r.time)).collect();
        (!lines.is_empty()).then(|| lines.join("\n"))
    }

    fn glance(&self) -> Vec<Glance> {
        let tile = |r: &Reading| Glance::Tile(Tile { line: r.time.clone(), ..Tile::new(glyph::GLOBE, &r.name) });
        self.few().iter().map(tile).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bit(options: &str) -> Box<dyn Bit> {
        create(&toml::from_str(options).unwrap(), &BitContext { id: "world", locale: &LocaleNames::english() }).unwrap()
    }

    #[test]
    fn shows_the_first_places_closed_and_all_of_them_open() {
        let mut bit = bit("");
        assert!(bit.open().is_none());
        for event in sample() {
            bit.update(&event);
        }
        assert_eq!(bit.closed().texts(), ["London", "16:41", "New York", "11:41"]);
        let open = bit.open().unwrap();
        assert_eq!(open.texts()[6..], ["Tokyo", "Tomorrow, 8 h ahead", "01:41"]);
        assert_eq!(bit.glance().len(), 2);
        let mut next = LocalTime::on_date(2026, 12, 16, 17, 41).unwrap();
        (next.utc_offset_minutes, next.second) = (60, 30);
        assert!(!bit.update(&Event::Time(next)), "the same minute");
    }

    #[test]
    fn follows_a_clock_change_elsewhere() {
        let mut bit = bit("places = [\"London\"]");
        let change = LocalTime::on_date(2027, 3, 28, 1, 0).unwrap().epoch_seconds();
        let zone = ZoneOffsets { zone: "GMT Standard Time".into(), offsets: vec![(0, 0), (change, 60)] };
        bit.update(&Event::Zones(vec![zone]));
        bit.update(&Event::Time(LocalTime::on_date(2027, 3, 28, 0, 59).unwrap()));
        assert_eq!(bit.closed().texts(), ["London", "00:59"]);
        assert!(bit.update(&Event::Time(LocalTime::on_date(2027, 3, 28, 1, 0).unwrap())));
        assert_eq!(bit.closed().texts(), ["London", "02:00"]);
    }

    #[test]
    fn asks_once_for_places_that_share_a_zone() {
        let bit = bit("places = [\"Tokyo\", \"Osaka\", \"London\"]");
        let zones = ["GMT Standard Time", "Tokyo Standard Time"].map(String::from).to_vec();
        assert!(bit.needs().contains(&Need::Zones(zones)));
    }
}
