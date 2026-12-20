//! The system Bit's looks: chosen readings on the Bar, CPU, memory and network details when open.

use mochi_core::command::Action;
use mochi_glaze::TextSize;
use mochi_ui::node::GroupStyle;
use mochi_ui::{Align, Node, Tone, glyph};

use super::config::Item;
use super::logic::Shown;
use crate::lane;

const WIDTH: f32 = 376.0;
const INNER: f32 = WIDTH - 20.0;
const GAP: f32 = 10.0;

fn usage_tone(percent: u8) -> Tone {
    if percent >= 90 { Tone::Warning } else { Tone::Accent }
}

fn meter(percent: u8, width: f32) -> Node {
    Node::Progress { value: f32::from(percent) / 100.0, width, tone: usage_tone(percent) }
}

pub fn closed(shown: Option<&Shown>, items: &[Item]) -> Node {
    let Some(shown) = shown else { return Node::text("…").tone(Tone::Muted).into() };
    let readings = items.iter().map(|item| {
        let (icon, value) = match item {
            Item::Cpu => (glyph::PROCESSOR, shown.cpu),
            Item::Memory => (glyph::MEMORY, shown.memory),
            Item::Network => {
                return Node::row([
                    Node::icon_sized(glyph::DOWNLOAD, TextSize::Caption, Tone::Accent),
                    Node::text(&shown.down).bold().into(),
                ]);
            }
        };
        let reading = Node::Column {
            children: vec![Node::text(format!("{value}%")).bold().size(TextSize::Caption).into(), meter(value, 32.0)],
            gap: Some(2.0),
            align: Align::Centre,
        };
        Node::Row { children: vec![Node::icon_sized(icon, TextSize::Body, usage_tone(value)), reading], gap: Some(5.0) }
    });
    Node::Row { children: readings.collect(), gap: Some(GAP) }
}

pub fn open(shown: &Shown) -> Node {
    let title = Node::text("System").size(TextSize::Title).bold().into();
    let task_manager = Node::button(
        Node::row([
            Node::text("Task Manager").bold().into(),
            Node::icon_sized(glyph::CHEVRON_RIGHT, TextSize::Caption, Tone::Muted),
        ]),
        "Task Manager",
        Action::Open("taskmgr.exe".into()),
    );
    let header = Node::Wrap {
        children: vec![lane(210.0, title, Align::Start), lane(WIDTH - 210.0, task_manager, Align::End)],
        gap: Some(0.0),
    };
    let memory = format!("{} / {} GB", shown.memory_used, shown.memory_total);
    let usage = Node::card(Node::Column {
        children: vec![
            resource(glyph::PROCESSOR, "CPU", shown.cpu, None),
            resource(glyph::MEMORY, "Memory", shown.memory, Some(memory)),
        ],
        gap: Some(16.0),
        align: Align::Start,
    });
    let network = Node::Wrap {
        children: vec![
            transfer(glyph::DOWNLOAD, "Download", &shown.down),
            transfer(glyph::UPLOAD, "Upload", &shown.up),
        ],
        gap: Some(GAP),
    };
    Node::Column { children: vec![header, usage, network], gap: Some(GAP), align: Align::Start }
}

fn resource(icon: char, label: &str, percent: u8, detail: Option<String>) -> Node {
    let tone = usage_tone(percent);
    let tile =
        Node::Group { style: GroupStyle::Tile(tone), content: Box::new(Node::icon_sized(icon, TextSize::Body, tone)) };
    let mut title = vec![tile, Node::text(label).size(TextSize::Subtitle).bold().into()];
    if let Some(detail) = detail {
        title.push(Node::text(detail).size(TextSize::Caption).tone(Tone::Muted).max_width(144.0).into());
    }
    let value = Node::text(format!("{percent}%")).size(TextSize::Title).bold();
    let value = if tone == Tone::Warning { value.tone(tone) } else { value };
    let row = Node::Row {
        children: vec![lane(INNER - 80.0, Node::row(title), Align::Start), lane(80.0, value.into(), Align::End)],
        gap: Some(0.0),
    };
    Node::Column { children: vec![row, meter(percent, INNER)], gap: Some(8.0), align: Align::Start }
}

fn transfer(icon: char, label: &str, rate: &str) -> Node {
    let width = (WIDTH - GAP) / 2.0 - 20.0;
    let heading = Node::row([
        Node::icon_sized(icon, TextSize::Body, Tone::Accent),
        Node::text(label).bold().tone(Tone::Muted).into(),
    ]);
    Node::card(Node::Column {
        children: vec![
            lane(width, heading, Align::Start),
            Node::text(rate).size(TextSize::Title).bold().max_width(width).into(),
        ],
        gap: Some(6.0),
        align: Align::Start,
    })
}
