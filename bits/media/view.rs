//! The media Bit's looks: what is playing on the Bar, track details and transport controls when open.

use mochi_core::events::MediaState;
use mochi_glaze::TextSize;
use mochi_ui::{Node, Tone, glyph};

use super::logic;

pub fn closed(state: Option<&MediaState>) -> Node {
    match state {
        None => Node::icon_sized(glyph::MUSIC, TextSize::Body, Tone::Muted),
        Some(state) => {
            Node::row([Node::icon(logic::state_glyph(state)), Node::text(logic::label(state)).max_width(260.0).into()])
        }
    }
}

/// What the Blob shows while something plays.
pub fn live(state: &MediaState) -> Node {
    Node::row([
        Node::icon_sized(glyph::MUSIC, TextSize::Body, Tone::Accent),
        Node::text(logic::label(state)).max_width(180.0).into(),
    ])
}

pub fn open(state: &MediaState) -> Node {
    let mut children = vec![Node::text(&state.title).size(TextSize::Subtitle).bold().max_width(320.0).into()];
    if !state.artist.is_empty() {
        children.push(Node::text(&state.artist).max_width(320.0).into());
    }
    let source = match (state.album.is_empty(), state.app.is_empty()) {
        (false, false) => format!("{} · {}", state.album, state.app),
        (false, true) => state.album.clone(),
        _ => state.app.clone(),
    };
    if !source.is_empty() {
        children.push(Node::text(source).tone(Tone::Muted).max_width(320.0).into());
    }
    if let (Some(value), Some(duration)) = (logic::seek_fraction(state), state.duration_ms) {
        children.push(Node::Slider { value, command: "media.seek".into(), label: "Position".into(), width: 240.0 });
        let position = logic::clock(state.position_ms.unwrap_or(0));
        children.push(Node::text(format!("{position} / {}", logic::clock(duration))).tone(Tone::Muted).into());
    }
    let buttons = logic::buttons(state);
    if !buttons.is_empty() {
        children.push(Node::row(buttons.into_iter().map(|(g, label, action)| Node::icon_button(g, label, action))));
    }
    Node::column(children)
}
