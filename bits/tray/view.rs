//! The tray Bit's looks: icons and a chevron on the Bar, tips beside them, and Crumbs with every icon, its rule
//! and its place.

use mochi_core::command::Action;
use mochi_core::events::{TrayIcon, TrayRule, TrayState};
use mochi_glaze::TextSize;
use mochi_ui::ItemState;
use mochi_ui::{Align, Node, Tone, glyph};

use super::logic;

const ICON: f32 = 16.0;
const SEARCH_WIDTH: f32 = 240.0;

pub fn closed(state: &TrayState) -> Node {
    if state.windows_tray {
        let content = Node::row([Node::icon(glyph::TRAY), Node::text("Windows tray").tone(Tone::Muted).into()]);
        return Node::item(content, logic::WINDOWS_TRAY, "Windows tray", ItemState::Plain);
    }
    let mut items: Vec<Node> = logic::bar_icons(state).into_iter().map(|i| item(i, &i.key)).collect();
    items.push(Node::item(Node::icon(glyph::CHEVRON_DOWN), logic::CRUMBS, "Crumbs: every tray icon", ItemState::Plain));
    Node::Row { children: items, gap: Some(2.0) }
}

/// The icon (or the app glyph) as an item keyed `key`.
fn item(icon: &TrayIcon, key: &str) -> Node {
    let content = match icon.icon {
        Some(handle) => Node::AppIcon { icon: handle, size: ICON },
        None => Node::icon_sized(glyph::APP, TextSize::Caption, Tone::Normal),
    };
    Node::item(content, key, logic::name(icon), ItemState::Plain)
}

/// The tip, one text per line, or the app's name.
pub fn peek(icon: &TrayIcon) -> Node {
    let lines: Vec<Node> = icon
        .tip
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(|l| Node::text(l).max_width(360.0).into())
        .collect();
    if lines.is_empty() {
        return Node::text(&icon.app).into();
    }
    Node::Column { children: lines, gap: Some(2.0), align: Align::Start }
}

pub fn windows_tray_peek() -> Node {
    Node::column([
        Node::text("Windows has the tray now").bold().into(),
        Node::text("Click to bring the icons back to Mochi").tone(Tone::Muted).into(),
    ])
}

/// The search field, a row per icon found, and the way to Windows' tray (or back).
pub fn open(id: &str, search: &str, state: &TrayState) -> Node {
    if state.windows_tray {
        return Node::column([
            Node::text("Windows' own tray has the icons now").tone(Tone::Muted).into(),
            Node::button(Node::text("Use Mochi's tray").into(), "Use Mochi's tray", Action::command("tray.mochi")),
        ]);
    }
    let mut rows = vec![Node::input(search, "Search icons", format!("bit.{id}.search"), SEARCH_WIDTH)];
    let found = logic::found(state, search);
    if found.is_empty() {
        let empty = if state.icons.is_empty() { "No tray icons yet" } else { "No icon matches" };
        rows.push(Node::text(empty).tone(Tone::Muted).into());
    }
    rows.extend(found.iter().map(|icon| row(state, icon)));
    rows.push(Node::button(
        Node::text("Use Windows' tray").into(),
        "Hand the tray back to Windows",
        Action::command("tray.windows"),
    ));
    Node::Column { children: rows, gap: Some(4.0), align: Align::Start }
}

/// The icon (clicked as on the Bar), its rule, up and down, then its name: buttons first so they line up.
fn row(state: &TrayState, icon: &TrayIcon) -> Node {
    let key = &icon.key;
    let rule = |rule: TrayRule, glyph: char, label: &str| Node::Button {
        content: Box::new(Node::icon(glyph)),
        action: logic::rule(key, rule),
        label: label.to_string(),
        filled: icon.rule == rule,
    };
    let index = state.icons.iter().position(|i| i.key == *key).unwrap_or_default();
    let last = state.icons.len().saturating_sub(1);
    let rules = Node::Row {
        children: vec![
            rule(TrayRule::Always, glyph::PIN, "On Bar"),
            rule(TrayRule::Active, glyph::STOPWATCH, "On Bar when active"),
            rule(TrayRule::Never, glyph::HIDE, "In Crumbs"),
        ],
        gap: Some(2.0),
    };
    let moves = Node::Row {
        children: vec![
            Node::icon_button(glyph::ARROW_UP, "Move up", logic::move_to(key, index.saturating_sub(1))),
            Node::icon_button(glyph::ARROW_DOWN, "Move down", logic::move_to(key, (index + 1).min(last))),
        ],
        gap: Some(2.0),
    };
    Node::row([
        item(icon, &format!("{}{key}", logic::IN_CRUMBS)),
        rules,
        moves,
        Node::text(logic::name(icon)).max_width(150.0).into(),
    ])
}
