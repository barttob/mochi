//! The window Bit's looks: icon and title on the Bar, window controls when open.

use mochi_core::events::WindowSummary;
use mochi_ui::{Node, Tone, glyph};

use super::logic;

pub fn closed(window: Option<&WindowSummary>) -> Node {
    let Some(window) = window else { return Node::text("Desktop").tone(Tone::Muted).into() };
    let title = Node::text(logic::label(window)).max_width(280.0).into();
    match window.icon {
        Some(icon) => Node::row([Node::AppIcon { icon, size: 16.0 }, title]),
        None => Node::row([Node::icon(glyph::APP), title]),
    }
}

pub fn open(window: &WindowSummary) -> Node {
    let (size_glyph, size_label) =
        if window.maximised { (glyph::RESTORE, "Restore") } else { (glyph::MAXIMISE, "Maximise") };
    let (pin_glyph, pin_label) =
        if window.topmost { (glyph::UNPIN, "Stop keeping on top") } else { (glyph::PIN, "Keep on top") };
    Node::column([
        Node::text(logic::label(window)).bold().max_width(360.0).into(),
        Node::text(&window.app).tone(Tone::Muted).into(),
        Node::row([
            Node::icon_button(glyph::MINIMISE, "Minimise", logic::action("minimise", window)),
            Node::icon_button(size_glyph, size_label, logic::action("maximise", window)),
            Node::icon_button(pin_glyph, pin_label, logic::action("pin", window)),
            Node::icon_button(glyph::CLOSE, "Close", logic::action("close", window)),
        ]),
    ])
}
