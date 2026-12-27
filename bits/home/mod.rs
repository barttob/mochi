//! The home Bit: the Blob's first tab. At rest it shows the date and time; open, a greeting over a card from each
//! other tab (`Bit::glance`), which the Blob collects, since Bits do not know each other.

mod config;
mod logic;
mod view;

use mochi_core::events::{Event, Need};
use mochi_core::time::{LocalTime, LocaleNames};
use mochi_ui::Node;

use crate::bit::{Bit, BitContext, Click, Kind, Response};
use crate::options::{OptionError, Options};
use mochi_core::picture::{Piece, parse, render, uses_seconds};

pub(crate) use view::CARD;
pub use view::with_cards;

pub const KIND: Kind = Kind {
    name: "home",
    summary: "The Blob's first tab: the date and time, and what its other tabs have to say at a glance",
    create,
    sample: || vec![Event::Time(LocalTime::on_date(2026, 12, 16, 9, 41).unwrap_or_default())],
};

fn create(options: &Options, ctx: &BitContext) -> Result<Box<dyn Bit>, OptionError> {
    config::read(options)?;
    Ok(Box::new(Home { time: parse(&ctx.locale.short_time), locale: ctx.locale.clone(), now: None }))
}

struct Home {
    time: Vec<Piece>,
    locale: LocaleNames,
    now: Option<LocalTime>,
}

impl Home {
    fn write(&self, pieces: &[Piece]) -> Option<String> {
        Some(render(pieces, self.now.as_ref()?, &self.locale))
    }

    fn date(&self, picture: &str) -> Option<String> {
        self.write(&parse(picture))
    }
}

impl Bit for Home {
    fn title(&self) -> String {
        "Home".into()
    }

    fn needs(&self) -> Vec<Need> {
        vec![Need::Clock { seconds: uses_seconds(&self.time) }]
    }

    fn update(&mut self, event: &Event) -> bool {
        let Event::Time(now) = event else { return false };
        let before = (self.write(&self.time), self.date("dMMMMyyyy"));
        self.now = Some(*now);
        (self.write(&self.time), self.date("dMMMMyyyy")) != before
    }

    fn closed(&self) -> Node {
        let time = self.write(&self.time).zip(self.date("ddd d MMM"));
        view::closed(time.as_ref().map(|(time, date)| (time.as_str(), date.as_str())))
    }

    fn open(&self) -> Option<Node> {
        let greeting = logic::greeting(self.now?.hour);
        Some(view::header(greeting, &self.date("dddd d MMMM")?, &self.write(&self.time)?))
    }

    fn click(&self, _: Click) -> Response {
        Response::Nothing
    }
}

#[cfg(test)]
mod tests {
    use mochi_core::command::{Action, Invocation};
    use mochi_ui::glyph;

    use super::*;
    use crate::bit::{Art, Glance, Tile};

    fn bit() -> Box<dyn Bit> {
        create(&Options::new(), &BitContext { id: "home", locale: &LocaleNames::english() }).unwrap()
    }

    #[test]
    fn shows_the_time_and_greets() {
        let mut bit = bit();
        assert!(bit.open().is_none(), "nothing to say before the time is known");
        let at = |hour, minute| Event::Time(LocalTime::on_date(2026, 12, 16, hour, minute).unwrap());
        assert!(bit.update(&at(9, 41)));
        assert!(!bit.update(&at(9, 41)));
        assert_eq!(bit.closed().texts(), ["Wed 16 Dec", "09:41"]);
        assert_eq!(bit.open().unwrap().texts(), ["Good morning", "Wednesday 16 December", "09:41"]);
        assert!(bit.update(&at(18, 0)));
        assert_eq!(bit.open().unwrap().texts()[0], "Good evening");
    }

    #[test]
    fn small_cards_open_their_tab() {
        let tile = Tile { line: "4:32".into(), ..Tile::new(glyph::CLOCK, "Timer") };
        let cards = [("mine".to_string(), Glance::Tile(tile))];
        let node = with_cards(Node::text("hi").into(), cards);
        assert_eq!(node.texts(), ["hi", "Timer", "4:32"]);
        assert_eq!(node.actions(), [Action::Command(Invocation::with_arg("blob.tab", "mine"))]);
    }

    #[test]
    fn rings_show_only_where_a_card_has_room() {
        let ring = |n: usize| {
            let tile = Tile { line: "4:32".into(), art: Art::Ring(0.5), ..Tile::new(glyph::CLOCK, "Timer") };
            (n.to_string(), Glance::Tile(tile))
        };
        // Of seven, the last has a row to itself.
        for (cards, rings) in [(2, 2), (7, 1), (9, 0)] {
            let mut found = 0;
            with_cards(Node::text("hi").into(), (0..cards).map(ring))
                .visit(&mut |node| found += usize::from(matches!(node, Node::Ring { .. })));
            assert_eq!(found, rings, "{cards} cards");
        }
    }
}
