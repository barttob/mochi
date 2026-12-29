//! The system Bit's looks: chosen readings on the Bar; CPU, memory, graphics card, network and drive details when open.

use mochi_core::command::Action;
use mochi_glaze::TextSize;
use mochi_ui::node::GroupStyle;
use mochi_ui::{Align, Node, Tone, glyph};

use super::config::Item;
use super::logic::{Card, Drive, Shown};
use crate::lane;

const WIDTH: f32 = 376.0;
const INNER: f32 = WIDTH - 20.0;
const GAP: f32 = 10.0;

/// From here on a temperature warns: graphics cards slow themselves down a little above it.
const HOT: i32 = 85;
/// More drives than this are left to Task Manager and Explorer.
const DRIVES: usize = 8;

/// Meters show `Normal` in the accent colour, icons in the text's.
fn usage_tone(percent: u8) -> Tone {
    if percent >= 90 { Tone::Warning } else { Tone::Normal }
}

fn meter(percent: u8, width: f32) -> Node {
    Node::Progress { value: f32::from(percent) / 100.0, width, tone: usage_tone(percent) }
}

pub fn closed(shown: Option<&Shown>, items: &[Item]) -> Node {
    let Some(shown) = shown else { return Node::text("…").tone(Tone::Muted).into() };
    let readings = items.iter().map(|item| {
        let plain = |icon, size, text: String, tone| Node::Row {
            children: vec![Node::icon_sized(icon, size, tone), Node::text(text).bold().into()],
            gap: Some(5.0),
        };
        let (icon, value) = match item {
            Item::Cpu => (glyph::PROCESSOR, Some(shown.cpu)),
            Item::Memory => (glyph::MEMORY, Some(shown.memory)),
            Item::Gpu => (glyph::GRAPHICS, shown.gpu()),
            Item::Disk => (glyph::DRIVE, shown.disk()),
            Item::Temperature => {
                let Some(degrees) = shown.temperature() else {
                    return plain(glyph::THERMOMETER, TextSize::Body, "—".into(), Tone::Muted);
                };
                return plain(glyph::THERMOMETER, TextSize::Body, format!("{degrees}°"), heat_tone(degrees));
            }
            Item::Network => return plain(glyph::DOWNLOAD, TextSize::Caption, shown.down.clone(), Tone::Normal),
        };
        let Some(value) = value else { return plain(icon, TextSize::Body, "—".into(), Tone::Muted) };
        let reading = Node::Column {
            children: vec![Node::text(format!("{value}%")).bold().size(TextSize::Caption).into(), meter(value, 32.0)],
            gap: Some(2.0),
            align: Align::Centre,
        };
        Node::Row { children: vec![Node::icon_sized(icon, TextSize::Body, usage_tone(value)), reading], gap: Some(5.0) }
    });
    Node::Row { children: readings.collect(), gap: Some(GAP) }
}

fn heat_tone(degrees: i32) -> Tone {
    if degrees >= HOT { Tone::Warning } else { Tone::Normal }
}

pub fn open(shown: &Shown) -> Node {
    let title = Node::text("System").size(TextSize::Title).heading().into();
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
    let mut usage = vec![
        resource(glyph::PROCESSOR, "CPU", shown.cpu, None),
        resource(glyph::MEMORY, "Memory", shown.memory, Some(memory)),
    ];
    if let Some((first, others)) = shown.cards.split_first() {
        usage.push(graphics(first, others));
    }
    let usage = Node::card(Node::Column { children: usage, gap: Some(14.0), align: Align::Start });
    let network = Node::Wrap {
        children: vec![
            transfer(glyph::DOWNLOAD, "Download", &shown.down),
            transfer(glyph::UPLOAD, "Upload", &shown.up),
        ],
        gap: Some(GAP),
    };
    let mut children = vec![header, usage, network];
    if !shown.drives.is_empty() {
        children.push(drives(shown));
    }
    Node::Column { children, gap: Some(GAP), align: Align::Start }
}

/// The main graphics card with its meter, and a line for each other one.
fn graphics(first: &Card, others: &[Card]) -> Node {
    let caption = |text: String| Node::text(text).size(TextSize::Caption).tone(Tone::Muted).max_width(INNER).into();
    let about = [first.memory.clone(), first.temperature.map(|t| format!("{t}°C")).unwrap_or_default()];
    let about = about.into_iter().filter(|text| !text.is_empty()).collect::<Vec<_>>().join(" · ");
    let mut children = vec![
        resource(glyph::GRAPHICS, "GPU", first.percent, Some(about).filter(|text| !text.is_empty())),
        caption(first.name.clone()),
    ];
    children.extend(others.iter().map(|card| {
        let heat = card.temperature.map(|t| format!(" · {t}°C")).unwrap_or_default();
        caption(format!("{} · {}%{heat}", card.name, card.percent))
    }));
    Node::Column { children, gap: Some(4.0), align: Align::Start }
}

/// What the drives are doing, and how full each is, two to a row.
fn drives(shown: &Shown) -> Node {
    let half = (INNER - 16.0) / 2.0;
    let title = Node::row([
        Node::icon_sized(glyph::DRIVE, TextSize::Body, Tone::Muted),
        Node::text("Drives").bold().tone(Tone::Muted).into(),
    ]);
    let doing = format!("Read {} · Write {}", shown.read, shown.written);
    let doing = Node::text(doing).size(TextSize::Caption).tone(Tone::Muted).max_width(INNER - 90.0).into();
    let mut children = vec![Node::Row {
        children: vec![lane(90.0, title, Align::Start), lane(INNER - 90.0, doing, Align::End)],
        gap: Some(0.0),
    }];
    let drive = |drive: &Drive| {
        let free = Node::text(&drive.free).size(TextSize::Caption).tone(Tone::Muted).max_width(half - 30.0).into();
        let names = Node::Row {
            children: vec![
                lane(30.0, Node::text(&drive.name).bold().into(), Align::Start),
                lane(half - 30.0, free, Align::End),
            ],
            gap: Some(0.0),
        };
        Node::Column { children: vec![names, meter(drive.percent, half)], gap: Some(4.0), align: Align::Start }
    };
    let shown = &shown.drives[..shown.drives.len().min(DRIVES)];
    children
        .extend(shown.chunks(2).map(|pair| Node::Row { children: pair.iter().map(drive).collect(), gap: Some(16.0) }));
    Node::card(Node::Column { children, gap: Some(9.0), align: Align::Start })
}

fn resource(icon: char, label: &str, percent: u8, detail: Option<String>) -> Node {
    let tone = usage_tone(percent);
    let tile =
        Node::Group { style: GroupStyle::Tile(tone), content: Box::new(Node::icon_sized(icon, TextSize::Body, tone)) };
    let mut title = vec![tile, Node::text(label).size(TextSize::Subtitle).heading().into()];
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
        Node::icon_sized(icon, TextSize::Body, Tone::Muted),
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
