//! The custom Bit's looks: icon and templated text on the Bar, the output's lines when open.

use mochi_core::command::Action;
use mochi_glaze::TextSize;
use mochi_ui::{Node, Tone, glyph};

pub fn closed(icon: Option<char>, text: &str) -> Node {
    let text = Node::text(text).max_width(280.0).into();
    match icon {
        Some(g) => Node::row([Node::icon(g), text]),
        None => text,
    }
}

/// The text as a Blob activity or peek: narrower than on the Bar.
pub fn compact(icon: Option<char>, text: &str) -> Node {
    let text = Node::text(text).max_width(180.0).into();
    match icon {
        Some(g) => Node::row([Node::icon_sized(g, TextSize::Body, Tone::Accent), text]),
        None => text,
    }
}

pub fn waiting(icon: Option<char>) -> Node {
    let dots = Node::text("…").tone(Tone::Muted).into();
    match icon {
        Some(g) => Node::row([Node::icon(g), dots]),
        None => dots,
    }
}

pub fn failed() -> Node {
    Node::row([
        Node::icon_sized(glyph::WARNING, TextSize::Body, Tone::Warning),
        Node::text("error").tone(Tone::Muted).into(),
    ])
}

/// The output's lines (or the error) with a refresh button.
pub fn details(id: &str, lines: &[&str], error: Option<&str>) -> Node {
    let children: Vec<Node> = match error {
        Some(error) => vec![Node::text(error).tone(Tone::Warning).max_width(420.0).into()],
        None if lines.is_empty() => vec![Node::text("No output").tone(Tone::Muted).into()],
        None => lines.iter().map(|line| Node::text(*line).max_width(420.0).into()).collect(),
    };
    Node::column([
        Node::card(Node::column(children)),
        Node::icon_button(glyph::REFRESH, "Refresh", Action::command(format!("bit.{id}.refresh"))),
    ])
}
