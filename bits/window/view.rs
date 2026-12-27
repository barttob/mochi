//! The window Bit's looks: icon and title on the Bar, window controls when open.

use mochi_core::events::WindowSummary;
use mochi_glaze::TextSize;
use mochi_ui::node::GroupStyle;
use mochi_ui::{Align, Node, Tone, glyph};

use super::logic;
use crate::lane;

const WIDTH: f32 = 376.0;
const DETAILS: f32 = WIDTH - 20.0 - 44.0 - 12.0;

pub fn closed(window: Option<&WindowSummary>) -> Node {
    let Some(window) = window else {
        return Node::row([
            Node::icon_sized(glyph::APP, TextSize::Body, Tone::Muted),
            Node::text("Desktop").tone(Tone::Muted).into(),
        ]);
    };
    let icon = match window.icon {
        Some(icon) => Node::AppIcon { icon, size: 18.0 },
        None => Node::icon_sized(glyph::APP, TextSize::Body, Tone::Accent),
    };
    let mut children = Vec::with_capacity(if window.topmost { 3 } else { 2 });
    children.push(icon);
    if window.topmost {
        children.push(Node::icon_sized(glyph::PIN, TextSize::Caption, Tone::Accent));
    }
    children.push(Node::text(logic::label(window)).bold().max_width(280.0).into());
    Node::Row { children, gap: Some(7.0) }
}

pub fn open(window: &WindowSummary) -> Node {
    let icon = match window.icon {
        Some(icon) => Node::AppIcon { icon, size: 32.0 },
        None => Node::icon_sized(glyph::APP, TextSize::Title, Tone::Accent),
    };
    let tile = Node::Group { style: GroupStyle::Tile(Tone::Accent), content: Box::new(icon) };
    let title = logic::label(window);
    let mut metadata = Vec::with_capacity(3);
    let app = window.app.trim();
    if !app.is_empty() && app != title {
        metadata.push(Node::text(app).size(TextSize::Caption).tone(Tone::Muted).max_width(130.0).into());
    }
    let size = if window.maximised { "Maximised" } else { "Windowed" };
    metadata.push(Node::text(size).size(TextSize::Caption).tone(Tone::Muted).into());
    if window.topmost {
        metadata.push(Node::text("On top").size(TextSize::Caption).tone(Tone::Accent).bold().into());
    }
    let details = Node::Column {
        children: vec![
            Node::text(title).size(TextSize::Subtitle).bold().max_width(DETAILS).into(),
            Node::Wrap { children: metadata, gap: Some(10.0) },
        ],
        gap: Some(4.0),
        align: Align::Start,
    };
    let header = Node::card(Node::Row { children: vec![tile, lane(DETAILS, details, Align::Start)], gap: Some(12.0) });

    let (size_icon, size_label) =
        if window.maximised { (glyph::RESTORE, "Restore") } else { (glyph::MAXIMISE, "Maximise") };
    let (pin_icon, pin_label) = if window.topmost { (glyph::UNPIN, "Unpin") } else { (glyph::PIN, "Keep on top") };
    let controls = [
        (glyph::MINIMISE, "Minimise", "minimise"),
        (size_icon, size_label, "maximise"),
        (pin_icon, pin_label, "pin"),
        (glyph::CLOSE, "Close", "close"),
    ];
    let buttons = controls.into_iter().map(|(icon, label, verb)| {
        let tone = if icon == glyph::CLOSE { Tone::Warning } else { Tone::Accent };
        let face = Node::Column {
            children: vec![
                Node::icon_sized(icon, TextSize::Subtitle, tone),
                Node::text(label).bold().size(TextSize::Caption).into(),
            ],
            gap: Some(6.0),
            align: Align::Centre,
        };
        Node::Button {
            content: Box::new(lane(70.0, face, Align::Centre)),
            label: label.into(),
            action: logic::action(verb, window),
            filled: icon == glyph::UNPIN,
            on: None,
        }
    });
    let actions = Node::card(Node::Wrap { children: buttons.collect(), gap: Some(4.0) });
    Node::Column { children: vec![header, actions], gap: Some(10.0), align: Align::Centre }
}
