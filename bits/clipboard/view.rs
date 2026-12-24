//! The clipboard Bit's looks: an icon on the Bar, and a searchable history with pins when open.

use mochi_core::command::{Action, Invocation};
use mochi_core::events::ClipEntry;
use mochi_core::time::LocaleNames;
use mochi_glaze::TextSize;
use mochi_ui::node::GroupStyle;
use mochi_ui::{Align, Node, Tone, glyph};

use super::logic;
use crate::clock::logic::short_time;
use crate::lane;

const WIDTH: f32 = 380.0;
const INNER: f32 = WIDTH - 20.0;
/// Leave room for the type icon, timestamp and both trailing buttons in a Bar popover.
const PREVIEW: f32 = INNER - 180.0;

/// What a secret shows instead of its text.
pub const HIDDEN: &str = "••••••••";

pub fn closed() -> Node {
    Node::icon(glyph::CLIPBOARD)
}

fn emblem(icon: char) -> Node {
    let content = Box::new(Node::icon_sized(icon, TextSize::Body, Tone::Accent));
    Node::Group { style: GroupStyle::Tile(Tone::Accent), content }
}

pub fn open(id: &str, search: &str, entries: &[ClipEntry], page: &crate::pages::Page, locale: &LocaleNames) -> Node {
    let matches = logic::shown(entries, search);
    let searching = !search.trim().is_empty();
    let can_clear = !searching && matches.last().is_some_and(|entry| !entry.pinned);
    let width = if can_clear { WIDTH - 166.0 } else { WIDTH - 40.0 };
    let mut top =
        vec![emblem(glyph::SEARCH), Node::input(search, "Search clipboard", format!("bit.{id}.search"), width)];
    if can_clear {
        top.push(Node::button(
            Node::text("Clear unpinned").tone(Tone::Muted).into(),
            "Clear unpinned entries",
            Action::command("clipboard.clear"),
        ));
    }
    let mut children = vec![Node::Wrap { children: top, gap: Some(8.0) }];
    let (shown, navigation) = page.rows(id, &matches, logic::MAX_ROWS);
    if shown.is_empty() {
        let (icon, title, hint) = if entries.is_empty() {
            (glyph::CLIPBOARD, "Nothing copied yet", "Copy text to see it here.")
        } else {
            (glyph::SEARCH, "Nothing matches", "Try a different search or clear the field.")
        };
        let empty = Node::Column {
            children: vec![
                Node::Spacer(6.0),
                emblem(icon),
                Node::text(title).size(TextSize::Subtitle).heading().into(),
                Node::text(hint).tone(Tone::Muted).into(),
                Node::Spacer(6.0),
            ],
            gap: Some(6.0),
            align: Align::Centre,
        };
        children.push(Node::card(lane(INNER, empty, Align::Centre)));
    } else {
        let split = shown.partition_point(|entry| entry.pinned);
        let compact = shown.len() >= 11 || navigation.is_some();
        let mut sections = Vec::with_capacity(2);
        if split > 0 {
            sections.push(section("Pinned", &shown[..split], Tone::Accent, compact, locale));
        }
        if split < shown.len() {
            sections.push(section(
                if searching { "Matches" } else { "Recent" },
                &shown[split..],
                Tone::Muted,
                compact,
                locale,
            ));
        }
        children.push(Node::card(Node::Column { children: sections, gap: Some(8.0), align: Align::Start }));
        children.extend(navigation.map(|nav| lane(WIDTH, nav, Align::Centre)));
    }
    Node::Column { children, gap: Some(8.0), align: Align::Start }
}

fn section(title: &str, entries: &[&ClipEntry], tone: Tone, compact: bool, locale: &LocaleNames) -> Node {
    let mut rows = Vec::with_capacity(entries.len() + 1);
    let heading = Node::text(title).size(TextSize::Caption).tone(tone).bold().into();
    rows.push(lane(INNER, heading, Align::Start));
    rows.extend(entries.iter().copied().map(|entry| row(entry, locale)));
    Node::Column { children: rows, gap: Some(if compact { 0.0 } else { 4.0 }), align: Align::Start }
}

fn row(entry: &ClipEntry, locale: &LocaleNames) -> Node {
    let command = |name: &str| Action::Command(Invocation::with_arg(name, entry.id.to_string()));
    let (pin, pin_label, pin_command) =
        if entry.pinned { (glyph::UNPIN, "Unpin", "clipboard.unpin") } else { (glyph::PIN, "Pin", "clipboard.pin") };
    let time = Node::text(short_time(&entry.copied, locale)).size(TextSize::Caption).tone(Tone::Muted).into();
    let (icon, line, label) = if entry.secret {
        (glyph::LOCK, HIDDEN, "Copy hidden entry".to_string())
    } else {
        let line = logic::first_line(&entry.text);
        let icon = if line.starts_with("https://") || line.starts_with("http://") {
            glyph::LINK
        } else if entry.text.contains('\n') {
            glyph::FILE
        } else {
            glyph::TEXT
        };
        (icon, line, format!("Copy {line}"))
    };
    let text = Node::text(line).max_width(PREVIEW);
    let text = if entry.pinned { text.bold() } else { text };
    let tone = if entry.pinned || icon == glyph::LINK { Tone::Accent } else { Tone::Muted };
    let content = Node::Row {
        children: vec![
            Node::icon_sized(icon, TextSize::Caption, tone),
            lane(PREVIEW, text.into(), Align::Start),
            lane(40.0, time, Align::End),
        ],
        gap: Some(8.0),
    };
    // Keep the actions together if a narrow popover has to wrap the row.
    let actions = Node::Row {
        children: vec![
            Node::button(
                Node::icon_sized(pin, TextSize::Caption, if entry.pinned { Tone::Accent } else { Tone::Muted }),
                pin_label,
                command(pin_command),
            ),
            Node::button(
                Node::icon_sized(glyph::CLOSE, TextSize::Caption, Tone::Muted),
                "Remove",
                command("clipboard.remove"),
            ),
        ],
        gap: Some(2.0),
    };
    Node::Wrap { children: vec![Node::button(content, label, command("clipboard.copy")), actions], gap: Some(4.0) }
}
