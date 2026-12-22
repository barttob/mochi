//! The Desktops Bit's looks: small dots with a longer one for the desktop shown, and a desktop's name beside its dot.

use mochi_core::desktops::Desktops;
use mochi_ui::{ItemState, Node, Tone};

const DOT: f32 = 6.0;
const CURRENT: f32 = 18.0;

pub fn closed(state: &Desktops) -> Node {
    let dot = |(i, desktop): (usize, &mochi_core::desktops::Desktop)| {
        let current = i == state.current;
        let (width, tone) = if current { (CURRENT, Tone::Normal) } else { (DOT, Tone::Muted) };
        Node::item(Node::Progress { value: 1.0, width, tone }, (i + 1).to_string(), &desktop.name, ItemState::Plain)
    };
    Node::Row { children: state.list.iter().enumerate().map(dot).collect(), gap: Some(0.0) }
}

pub fn peek(state: &Desktops, key: &str) -> Option<Node> {
    let index = key.parse::<usize>().ok()?.checked_sub(1)?;
    Some(Node::text(&state.list.get(index)?.name).bold().into())
}
