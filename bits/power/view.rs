//! The power Bit's looks: power glyph and battery on the Bar, the power menu when open.

use mochi_core::command::Action;
use mochi_core::events::PowerState;
use mochi_glaze::TextSize;
use mochi_ui::node::GroupStyle;
use mochi_ui::{Align, Node, Tone, glyph};

use super::logic;
use crate::lane;

const WIDTH: f32 = 376.0;
const INNER: f32 = WIDTH - 20.0;
/// The settings button's width.
const COG: f32 = 40.0;

pub fn closed(state: &PowerState) -> Node {
    let Some((icon, percent, tone)) = logic::battery(state) else {
        return Node::icon(glyph::POWER);
    };
    Node::row([Node::icon_sized(icon, TextSize::Body, tone), Node::text(format!("{percent}%")).bold().into()])
}

pub fn open(state: &PowerState) -> Node {
    let battery = logic::battery(state);
    let title = Node::text("Power").size(TextSize::Title).heading().into();
    let mut status = Vec::with_capacity(2);
    if state.keep_awake {
        status.push(Node::text("Keep awake").size(TextSize::Caption).tone(Tone::Accent).bold().into());
    }
    if let Some(mode) = state.mode.filter(|_| battery.is_none()) {
        status.push(Node::text(logic::mode_name(mode)).tone(Tone::Muted).into());
    }
    let header = Node::Row {
        children: vec![
            lane(124.0, title, Align::Start),
            lane(WIDTH - 124.0 - COG, Node::row(status), Align::End),
            Node::icon_button(glyph::SETTINGS, "Mochi settings", Action::command("tune.open")),
        ],
        gap: Some(0.0),
    };
    let mut children = vec![header];
    if let Some((icon, percent, tone)) = battery {
        let source = if state.charging {
            "Charging"
        } else if state.on_battery {
            "On battery"
        } else {
            "Plugged in"
        };
        let mut words = vec![
            Node::text(source).size(TextSize::Subtitle).heading().into(),
            Node::text(format!("{percent}%")).size(TextSize::Display).bold().into(),
        ];
        let mode = state.mode.map(|mode| format!("{} mode", logic::mode_name(mode)));
        let details: Vec<String> = mode.into_iter().chain(state.saver.then(|| "Saver on".into())).collect();
        if !details.is_empty() {
            words.push(Node::text(details.join("  ·  ")).size(TextSize::Caption).tone(Tone::Muted).into());
        }
        let words = Node::Column { children: words, gap: Some(3.0), align: Align::Start };
        let picture = Node::icon_sized(icon, TextSize::Display, tone);
        let row = Node::Row {
            children: vec![lane(INNER - 80.0, words, Align::Start), lane(80.0, picture, Align::End)],
            gap: Some(0.0),
        };
        children.push(Node::card(Node::Column {
            children: vec![row, Node::Progress { value: f32::from(percent) / 100.0, width: INNER, tone }],
            gap: Some(8.0),
            align: Align::Start,
        }));
    }
    let row = |entries: [logic::Entry; 3], size, icon_size| {
        let buttons = entries.map(|entry| round(entry, size, icon_size));
        Node::Wrap { children: buttons.into(), gap: Some(4.0) }
    };
    let rows = vec![row(logic::MAIN, 60.0, TextSize::Title), row(logic::OTHERS, 40.0, TextSize::Subtitle)];
    children.push(Node::card(Node::Column { children: rows, gap: Some(8.0), align: Align::Start }));
    Node::Column { children, gap: Some(10.0), align: Align::Start }
}

/// A button of the menu: its icon in a circle `size` DIPs wide, over its name.
fn round((icon, label, command): logic::Entry, size: f32, icon_size: TextSize) -> Node {
    let tone = if icon == glyph::POWER { Tone::Danger } else { Tone::Normal };
    let strut = vec![Node::Spacer(0.0), Node::Spacer(0.0)];
    let height = Node::Column { children: strut, gap: Some(size), align: Align::Start };
    let icon = Node::Row { children: vec![height, Node::icon_sized(icon, icon_size, tone)], gap: Some(0.0) };
    let disc = Node::Group { style: GroupStyle::Pill, content: Box::new(lane(size, icon, Align::Centre)) };
    let face = vec![disc, Node::text(label).bold().into()];
    let face = Node::Column { children: face, gap: Some(7.0), align: Align::Centre };
    Node::button(lane(100.0, face, Align::Centre), label, Action::command(command))
}
