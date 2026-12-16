//! The system Bit's looks: chosen readings on the Bar, CPU, memory and network details when open.

use mochi_core::command::Action;
use mochi_ui::{Node, Tone, glyph};

use super::config::Item;
use super::logic::Shown;

pub fn closed(shown: Option<&Shown>, items: &[Item]) -> Node {
    let Some(shown) = shown else { return Node::text("…").tone(Tone::Muted).into() };
    Node::row(items.iter().flat_map(|item| {
        let (g, text) = match item {
            Item::Cpu => (glyph::PROCESSOR, format!("{}%", shown.cpu)),
            Item::Memory => (glyph::MEMORY, format!("{}%", shown.memory)),
            Item::Network => (glyph::NETWORK, format!("↓{}", shown.down)),
        };
        [Node::icon(g), Node::text(text).into()]
    }))
}

pub fn open(shown: &Shown) -> Node {
    let line = |g: char, label: &str, value: String| {
        Node::row([Node::icon(g), Node::text(label).into(), Node::text(value).tone(Tone::Muted).into()])
    };
    Node::column([
        line(glyph::PROCESSOR, "CPU", format!("{}%", shown.cpu)),
        Node::Progress { value: f32::from(shown.cpu) / 100.0, width: 220.0 },
        line(glyph::MEMORY, "Memory", format!("{} / {} GB", shown.memory_used, shown.memory_total)),
        Node::Progress { value: f32::from(shown.memory) / 100.0, width: 220.0 },
        line(glyph::DOWNLOAD, "Down", shown.down.clone()),
        line(glyph::UPLOAD, "Up", shown.up.clone()),
        Node::button(Node::text("Task Manager").into(), "Task Manager", Action::Open("taskmgr.exe".into())),
    ])
}
