//! The clipboard Bit's looks: an icon on the Bar, and a searchable history with pins when open.

use mochi_core::command::{Action, Invocation};
use mochi_core::events::ClipEntry;
use mochi_glaze::TextSize;
use mochi_ui::{Node, Tone, glyph};

use super::logic;

/// What a secret shows instead of its text.
pub const HIDDEN: &str = "••••••••";

pub fn closed() -> Node {
    Node::icon(glyph::CLIPBOARD)
}

/// The search field and Clear on top (so they stay in view), then the entries or a line saying there are none.
pub fn open(id: &str, search: &str, entries: &[ClipEntry]) -> Node {
    let mut top = vec![Node::input(search, "Search clipboard", format!("bit.{id}.search"), 260.0)];
    if entries.iter().any(|e| !e.pinned) {
        top.push(Node::button(
            Node::text("Clear").into(),
            "Clear unpinned entries",
            Action::command("clipboard.clear"),
        ));
    }
    let (shown, more) = logic::shown(entries, search);
    let body = if shown.is_empty() {
        let empty = if entries.is_empty() { "Nothing copied yet" } else { "Nothing matches" };
        Node::text(empty).tone(Tone::Muted).into()
    } else {
        let mut rows: Vec<Node> = shown.into_iter().map(row).collect();
        if more > 0 {
            rows.push(Node::text(format!("{more} more · search to find them")).tone(Tone::Muted).into());
        }
        Node::Column { children: rows, gap: Some(2.0), align: Default::default() }
    };
    Node::column([Node::row(top), body])
}

/// Pin and remove first, so a narrow popover cuts the text rather than the buttons; the rest copies the entry.
fn row(entry: &ClipEntry) -> Node {
    let command = |name: &str| Action::Command(Invocation::with_arg(name, entry.id.to_string()));
    let (pin, pin_label, pin_command) =
        if entry.pinned { (glyph::UNPIN, "Unpin", "clipboard.unpin") } else { (glyph::PIN, "Pin", "clipboard.pin") };
    let time = Node::text(logic::time(&entry.copied)).tone(Tone::Muted).into();
    let (content, label) = if entry.secret {
        let lock = Node::icon_sized(glyph::LOCK, TextSize::Body, Tone::Muted);
        (Node::row([time, lock, Node::text(HIDDEN).into()]), "Copy hidden entry".to_string())
    } else {
        let line = logic::first_line(&entry.text);
        (Node::row([time, Node::text(line).max_width(360.0).into()]), format!("Copy {line}"))
    };
    Node::row([
        Node::icon_button(pin, pin_label, command(pin_command)),
        Node::icon_button(glyph::CLOSE, "Remove", command("clipboard.remove")),
        Node::button(content, label, command("clipboard.copy")),
    ])
}
