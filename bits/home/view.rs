//! The home Bit's looks: the date and time at rest, and the greeting with the other tabs' cards under it when open.

use mochi_core::command::{Action, Invocation};
use mochi_glaze::TextSize;
use mochi_ui::{Align, Node, Tone};

use super::logic::{self, Row};
use crate::bit::{Glance, Tile};
use crate::lane;

/// How wide the home tab is; a wide card has `CARD` for its content.
const WIDTH: f32 = 364.0;
pub(crate) const CARD: f32 = WIDTH - 20.0;
const GAP: f32 = 8.0;

pub fn closed(time: Option<(&str, &str)>) -> Node {
    let Some((time, date)) = time else { return Node::text("…").tone(Tone::Muted).into() };
    Node::Row {
        children: vec![Node::text(date).tone(Tone::Muted).into(), Node::text(time).bold().into()],
        gap: Some(8.0),
    }
}

/// The greeting and the date, and the time at the right.
pub fn header(greeting: &str, date: &str, time: &str) -> Node {
    let clock = 104.0;
    let words = WIDTH - 12.0 - clock;
    let greeting = Node::Column {
        children: vec![
            Node::text(greeting).size(TextSize::Subtitle).heading().max_width(words).into(),
            Node::text(date).size(TextSize::Caption).tone(Tone::Muted).max_width(words).into(),
        ],
        gap: Some(1.0),
        align: Align::Start,
    };
    let time = Node::text(time).size(TextSize::Title).bold().max_width(clock).into();
    Node::Row { children: vec![lane(words, greeting, Align::Start), lane(clock, time, Align::End)], gap: Some(0.0) }
}

/// `header` with the cards of the Blob's other tabs under it, each with its Bit's id.
pub fn with_cards(header: Node, cards: impl IntoIterator<Item = (String, Glance)>) -> Node {
    let mut children = vec![header];
    children.extend(logic::rows(cards).into_iter().map(|row| match row {
        Row::Wide(node) => node,
        Row::Small(row) => {
            let width = (WIDTH - GAP * (row.len() - 1) as f32) / row.len() as f32;
            let row = row.into_iter().map(|(id, card)| tile(&id, card, width));
            Node::Row { children: row.collect(), gap: Some(GAP) }
        }
    }));
    Node::Column { children, gap: Some(GAP), align: Align::Centre }
}

/// A small card that opens its Bit's tab: its name with a note at the right if there is room, and a line under them.
fn tile(id: &str, mut card: Tile, width: f32) -> Node {
    let inner = width - 2.0 * mochi_ui::layout::BUTTON_PAD;
    if width < 150.0 {
        card.note.clear();
    }
    let note_width = if card.note.is_empty() { 0.0 } else { 62.0 };
    let small = |text: &str| Node::text(text).size(TextSize::Caption).tone(Tone::Muted);
    let name = Node::Row {
        children: vec![
            Node::icon_sized(card.icon, TextSize::Caption, Tone::Accent),
            small(&card.title).bold().max_width(inner - note_width - 24.0).into(),
        ],
        gap: Some(6.0),
    };
    let mut top = vec![lane(inner - note_width, name, Align::Start)];
    if !card.note.is_empty() {
        top.push(lane(note_width, small(&card.note).max_width(note_width).into(), Align::End));
    }
    let line = Node::text(&card.line).max_width(inner);
    let line = if card.idle { line.tone(Tone::Muted) } else { line.bold() };
    let face = Node::Column {
        children: vec![Node::Spacer(3.0), Node::Row { children: top, gap: Some(0.0) }, line.into(), Node::Spacer(3.0)],
        gap: Some(3.0),
        align: Align::Start,
    };
    let label = format!("{}: {}", card.title, card.line);
    Node::cell(Node::button(face, label, Action::Command(Invocation::with_arg("blob.tab", id))))
}
