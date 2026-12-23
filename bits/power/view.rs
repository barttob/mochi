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

pub fn closed(state: &PowerState) -> Node {
    let Some((icon, percent, tone)) = logic::battery(state) else {
        return Node::icon_sized(glyph::POWER, TextSize::Body, Tone::Accent);
    };
    Node::row([Node::icon_sized(icon, TextSize::Body, tone), Node::text(format!("{percent}%")).bold().into()])
}

pub fn open(state: &PowerState) -> Node {
    let title = Node::text("Power").size(TextSize::Title).heading().into();
    let mut status = Vec::with_capacity(2);
    if state.keep_awake {
        status.push(Node::text("Keep awake").size(TextSize::Caption).tone(Tone::Accent).bold().into());
    }
    if let Some(mode) = state.mode {
        status.push(Node::text(logic::mode_name(mode)).tone(Tone::Muted).into());
    }
    let header = Node::Row {
        children: vec![lane(124.0, title, Align::Start), lane(WIDTH - 124.0, Node::row(status), Align::End)],
        gap: Some(0.0),
    };
    let mut children = vec![header];
    if let Some((icon, percent, tone)) = logic::battery(state) {
        let source = if state.charging {
            "Charging"
        } else if state.on_battery {
            "On battery"
        } else {
            "Plugged in"
        };
        let mut info = vec![Node::icon_sized(icon, TextSize::Subtitle, tone), Node::text(source).bold().into()];
        if state.saver {
            info.push(Node::text("Saver on").size(TextSize::Caption).tone(Tone::Muted).into());
        }
        let level = Node::text(format!("{percent}%")).size(TextSize::Title).bold().into();
        let row = Node::Row {
            children: vec![lane(INNER - 80.0, Node::row(info), Align::Start), lane(80.0, level, Align::End)],
            gap: Some(0.0),
        };
        children.push(Node::card(Node::Column {
            children: vec![row, Node::Progress { value: f32::from(percent) / 100.0, width: INNER, tone }],
            gap: Some(8.0),
            align: Align::Start,
        }));
    }
    let (&(gear, label, command), session) = logic::ENTRIES.split_last().expect("settings follows the session actions");
    for group in session.chunks(3) {
        let buttons = group.iter().map(|&(icon, label, command)| {
            let tone = if icon == glyph::POWER { Tone::Warning } else { Tone::Accent };
            let tile = Node::Group {
                style: GroupStyle::Tile(tone),
                content: Box::new(Node::icon_sized(icon, TextSize::Subtitle, tone)),
            };
            let content = Node::Column {
                children: vec![tile, Node::text(label).bold().into()],
                gap: Some(6.0),
                align: Align::Centre,
            };
            Node::button(lane(100.0, content, Align::Centre), label, Action::command(command))
        });
        children.push(Node::card(Node::Wrap { children: buttons.collect(), gap: Some(4.0) }));
    }
    let settings = Node::Row {
        children: vec![
            Node::icon_sized(gear, TextSize::Body, Tone::Accent),
            lane(298.0, Node::text(label).bold().into(), Align::Start),
            Node::icon_sized(glyph::CHEVRON_RIGHT, TextSize::Caption, Tone::Muted),
        ],
        gap: Some(10.0),
    };
    children.push(Node::button(settings, label, Action::command(command)));
    Node::Column { children, gap: Some(10.0), align: Align::Centre }
}
