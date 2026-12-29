//! The clock Bit's looks: the time on the Bar and a month calendar when open.

use mochi_core::command::Action;
use mochi_core::time::{self, LocalTime, LocaleNames};
use mochi_glaze::TextSize;
use mochi_ui::node::GroupStyle;
use mochi_ui::{Align, Node, Tone, glyph};

use crate::lane;

pub(super) fn settings() -> Action {
    Action::Open("ms-settings:dateandtime".into())
}

pub fn closed(text: Option<&str>, default_format: bool) -> Node {
    let Some(text) = text else { return Node::text("…").tone(Tone::Muted).into() };
    if default_format && let Some((time, date)) = text.rsplit_once("  ") {
        return Node::Row {
            children: vec![
                Node::icon_sized(glyph::CLOCK, TextSize::Caption, Tone::Muted),
                Node::text(time).bold().into(),
                Node::text(date).tone(Tone::Muted).into(),
            ],
            gap: Some(7.0),
        };
    }
    Node::text(text).bold().into()
}

/// The local clock stays on today while the calendar browses other months.
pub fn calendar(id: &str, shown: (u16, u8), now: LocalTime, clock: String, date: String, locale: &LocaleNames) -> Node {
    let offset = time::utc_offset(now.utc_offset_minutes.into());
    let header = Node::Column {
        children: vec![
            Node::text(date).into(),
            Node::text(clock).size(TextSize::Display).bold().into(),
            Node::text(offset).size(TextSize::Caption).tone(Tone::Muted).into(),
        ],
        gap: Some(2.0),
        align: Align::Centre,
    };
    let grid = crate::month::grid(id, shown.0, shown.1, locale, |day| {
        let text = Node::text(day.to_string());
        if shown == (now.year, now.month) && day == now.day {
            // Filled, as the chosen day is in the Calendar Bit: with some colours an accent tint is fainter than the
            // days around it.
            let face = Node::Column {
                children: vec![Node::Spacer(6.0), lane(38.0, text.bold().into(), Align::Centre), Node::Spacer(6.0)],
                gap: Some(0.0),
                align: Align::Centre,
            };
            Node::Group { style: GroupStyle::Filled, content: Box::new(face) }
        } else {
            // Reserve the same row height even in months with no highlighted date.
            Node::Column {
                children: vec![Node::Spacer(6.0), text.into(), Node::Spacer(6.0)],
                gap: Some(0.0),
                align: Align::Centre,
            }
        }
    });
    let face = Node::row([
        Node::icon_sized(glyph::SETTINGS, TextSize::Caption, Tone::Muted),
        Node::text("Date and time settings").tone(Tone::Muted).into(),
    ]);
    let more = Node::button(face, "Date and time settings", settings());
    Node::Column { children: vec![header, grid, more], gap: Some(10.0), align: Align::Centre }
}
