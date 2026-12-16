//! The power Bit's looks: power glyph and battery on the Bar, the power menu when open.

use mochi_core::command::Action;
use mochi_core::events::PowerState;
use mochi_ui::{ListItem, Node, glyph};

use super::logic;

pub fn closed(state: &PowerState) -> Node {
    match logic::battery_text(state) {
        Some(text) => Node::row([Node::icon(glyph::POWER), Node::text(text).into()]),
        None => Node::icon(glyph::POWER),
    }
}

pub fn open() -> Node {
    Node::List(
        logic::ENTRIES
            .iter()
            .map(|&(g, label, command)| ListItem {
                content: Node::row([Node::icon(g), Node::text(label).into()]),
                action: Some(Action::command(command)),
                label: label.to_string(),
                selected: false,
            })
            .collect(),
    )
}
