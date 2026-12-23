//! The world Bit's looks: the first places' times on the Bar, and every place compared with here when open.

use mochi_glaze::TextSize;
use mochi_ui::{Align, Node, Tone, glyph};

use crate::lane;

const WIDTH: f32 = 300.0;
const INNER: f32 = WIDTH - 20.0;

/// A place's clock as shown.
#[derive(Clone, Debug, PartialEq)]
pub struct Reading {
    pub name: String,
    pub time: String,
    /// `Tomorrow, 8 h ahead`.
    pub compared: String,
    pub day: bool,
}

pub fn closed(readings: &[Reading]) -> Node {
    if readings.is_empty() {
        return Node::icon_sized(glyph::GLOBE, TextSize::Body, Tone::Muted);
    }
    let place = |reading: &Reading| Node::Row {
        children: vec![
            Node::text(&reading.name).tone(Tone::Muted).max_width(90.0).into(),
            Node::text(&reading.time).bold().into(),
        ],
        gap: Some(5.0),
    };
    Node::Row { children: readings.iter().map(place).collect(), gap: Some(12.0) }
}

pub fn open(readings: &[Reading]) -> Node {
    let rows = readings.iter().map(|reading| {
        let clock = 116.0;
        let words = INNER - clock - 30.0;
        let name = Node::Column {
            children: vec![
                Node::text(&reading.name).bold().max_width(words).into(),
                Node::text(&reading.compared).size(TextSize::Caption).tone(Tone::Muted).max_width(words).into(),
            ],
            gap: Some(1.0),
            align: Align::Start,
        };
        let (sky, tone) = if reading.day { (glyph::BRIGHTNESS, Tone::Accent) } else { (glyph::SLEEP, Tone::Muted) };
        let time = Node::text(&reading.time).size(TextSize::Title).bold().max_width(clock).into();
        Node::Row {
            children: vec![
                lane(30.0, Node::icon_sized(sky, TextSize::Body, tone), Align::Start),
                lane(words, name, Align::Start),
                lane(clock, time, Align::End),
            ],
            gap: Some(0.0),
        }
    });
    Node::card(Node::Column { children: rows.collect(), gap: Some(10.0), align: Align::Start })
}
