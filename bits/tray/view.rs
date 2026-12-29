//! The tray Bit's looks: icons and a chevron on the Bar, tips beside them, and Crumbs with every icon, its rule
//! and its place.

use mochi_core::command::Action;
use mochi_core::events::{TrayIcon, TrayRule, TrayState};
use mochi_glaze::TextSize;
use mochi_ui::node::GroupStyle;
use mochi_ui::{Align, ItemState, ListItem, Node, Tone, glyph};

use super::logic;

const WIDTH: f32 = 376.0;
const NAME_WIDTH: f32 = 134.0;

fn tile(content: Node) -> Node {
    Node::Group { style: GroupStyle::Tile(Tone::Muted), content: Box::new(content) }
}

fn caption(text: impl Into<String>) -> Node {
    Node::text(text).size(TextSize::Caption).tone(Tone::Muted).into()
}

fn face(icon: &TrayIcon, size: f32) -> Node {
    match icon.icon {
        Some(handle) => Node::AppIcon { icon: handle, size },
        None => Node::Badged {
            base: Box::new(Node::Spacer(size)),
            badge: Box::new(Node::icon_sized(glyph::APP, TextSize::Caption, Tone::Muted)),
        },
    }
}

fn summary(state: &TrayState) -> String {
    let visible = state.icons.iter().filter(|icon| logic::on_bar(icon)).count();
    format!("{visible} on Bar · {} total", state.icons.len())
}

pub fn crumbs_peek(state: &TrayState) -> Node {
    Node::row([
        tile(Node::icon_sized(glyph::TRAY, TextSize::Body, Tone::Normal)),
        Node::column([Node::text("Crumbs").bold().into(), caption(summary(state))]),
    ])
}

pub fn closed(state: &TrayState) -> Node {
    if state.windows_tray {
        let content = Node::row([Node::icon(glyph::TRAY), Node::text("Windows tray").tone(Tone::Muted).into()]);
        return Node::item(content, logic::WINDOWS_TRAY, "Windows tray", ItemState::Plain);
    }
    let mut items: Vec<_> = logic::bar_icons(state)
        .into_iter()
        .map(|icon| Node::item(face(icon, 16.0), &icon.key, logic::name(icon), ItemState::Plain))
        .collect();
    let chevron = Node::icon_sized(glyph::CHEVRON_DOWN, TextSize::Caption, Tone::Normal);
    items.push(Node::item(Node::segments(chevron), logic::CRUMBS, "Crumbs: every tray icon", ItemState::Plain));
    Node::Row { children: items, gap: Some(2.0) }
}

/// The tip, one text per line, or the app's name.
pub fn peek(icon: &TrayIcon) -> Node {
    let mut lines: Vec<Node> = icon
        .tip
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .enumerate()
        .map(|(index, line)| {
            let text = Node::text(line).max_width(360.0);
            if index == 0 { text.bold().into() } else { text.tone(Tone::Muted).into() }
        })
        .collect();
    if lines.is_empty() {
        lines.push(Node::text(&icon.app).bold().max_width(360.0).into());
    }
    Node::Row {
        children: vec![tile(face(icon, 20.0)), Node::Column { children: lines, gap: Some(2.0), align: Align::Start }],
        gap: Some(10.0),
    }
}

pub fn windows_tray_peek() -> Node {
    Node::row([
        tile(Node::icon_sized(glyph::TRAY, TextSize::Body, Tone::Normal)),
        Node::column([
            Node::text("Windows has the tray now").bold().into(),
            caption("Click to bring the icons back to Mochi"),
        ]),
    ])
}

/// The search field, a row per icon found, and the way to Windows' tray (or back).
pub fn open(id: &str, search: &str, state: &TrayState) -> Node {
    if state.windows_tray {
        return Node::column([
            Node::text("Crumbs").size(TextSize::Title).heading().into(),
            Node::card(Node::row([
                tile(Node::icon_sized(glyph::TRAY, TextSize::Body, Tone::Normal)),
                Node::text("Windows' own tray has the icons now").into(),
            ])),
            Node::Button {
                content: Box::new(Node::text("Use Mochi's tray").bold().into()),
                label: "Use Mochi's tray".into(),
                action: Action::command("tray.mochi"),
                filled: true,
                on: None,
            },
        ]);
    }
    let mut rows = vec![
        Node::Wrap {
            children: vec![Node::text("Crumbs").size(TextSize::Title).heading().into(), tile(caption(summary(state)))],
            gap: Some(10.0),
        },
        Node::input(search, "Search tray icons", format!("bit.{id}.search"), WIDTH),
    ];
    let mut found = logic::found(state, search).peekable();
    if found.peek().is_none() {
        let empty = if state.icons.is_empty() { "No tray icons yet" } else { "No icon matches" };
        let glyph = if state.icons.is_empty() { glyph::TRAY } else { glyph::SEARCH };
        rows.push(Node::card(Node::row([
            tile(Node::icon_sized(glyph, TextSize::Body, Tone::Muted)),
            Node::text(empty).tone(Tone::Muted).into(),
        ])));
    } else {
        rows.push(Node::card(Node::Column {
            children: found.map(|(index, icon)| row(icon, index, state.icons.len())).collect(),
            gap: Some(10.0),
            align: Align::Start,
        }));
    }
    rows.push(Node::button(
        Node::row([Node::icon_sized(glyph::TRAY, TextSize::Body, Tone::Muted), Node::text("Use Windows' tray").into()]),
        "Hand the tray back to Windows",
        Action::command("tray.windows"),
    ));
    Node::Column { children: rows, gap: Some(10.0), align: Align::Start }
}

/// The app and its rule share the tray item's clicks, hover and drag. Keep rule and move controls separate.
fn row(icon: &TrayIcon, index: usize, count: usize) -> Node {
    let key = &icon.key;
    let name = logic::name(icon);
    let status = match icon.rule {
        TrayRule::Always => "On Bar",
        TrayRule::Active if icon.recent => "When active · on Bar",
        TrayRule::Active => "When active",
        TrayRule::Never => "Crumbs only",
    };
    let labels = Node::Column {
        children: vec![
            Node::Row { children: vec![Node::Spacer(0.0), Node::Spacer(0.0)], gap: Some(NAME_WIDTH) },
            Node::text(name).bold().max_width(NAME_WIDTH).into(),
            Node::text(status).size(TextSize::Caption).tone(Tone::Muted).max_width(NAME_WIDTH).into(),
        ],
        gap: Some(0.0),
        align: Align::Start,
    };
    let app = Node::Row { children: vec![face(icon, 20.0), labels], gap: Some(8.0) };
    let app = Node::item(app, format!("{}{key}", logic::IN_CRUMBS), name, ItemState::Plain);
    let rule = |rule: TrayRule, glyph: char, label: &str| Node::Button {
        content: Box::new(Node::icon_sized(glyph, TextSize::Caption, Tone::Muted)),
        action: logic::rule(key, rule),
        label: format!("{name}: {label}"),
        filled: icon.rule == rule,
        on: Some(icon.rule == rule),
    };
    let mut rules = [
        (TrayRule::Always, glyph::PIN, "On Bar"),
        (TrayRule::Active, glyph::STOPWATCH, "On Bar when active"),
        (TrayRule::Never, glyph::HIDE, "In Crumbs"),
    ];
    // The one that applies comes last: it always shows, so those of all rows line up at the edge, and a click on it as
    // the others appear hits nothing else.
    rules.sort_by_key(|(which, ..)| *which == icon.rule);
    let rules = rules.map(|(which, glyph, label)| rule(which, glyph, label)).into();
    let rules = Node::Row { children: rules, gap: Some(2.0) };
    let arrow = |glyph, direction: &str, target| {
        if let Some(position) = target {
            Node::button(
                Node::icon_sized(glyph, TextSize::Caption, Tone::Normal),
                format!("Move {name} {direction}"),
                logic::move_to(key, position),
            )
        } else {
            // Keep the column aligned without putting a no-op button in the keyboard order.
            Node::List(vec![ListItem {
                content: Node::icon_sized(glyph, TextSize::Caption, Tone::Muted),
                action: None,
                label: String::new(),
                selected: false,
            }])
        }
    };
    let moves = Node::Row {
        children: vec![
            arrow(glyph::ARROW_UP, "up", index.checked_sub(1)),
            arrow(glyph::ARROW_DOWN, "down", (index + 1 < count).then_some(index + 1)),
        ],
        gap: Some(2.0),
    };
    let buttons = Node::Wrap { children: vec![moves, Node::segments(rules)], gap: Some(6.0) };
    Node::quiet(app, buttons, 6.0).across(WIDTH - 20.0)
}
