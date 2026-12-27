//! The tasks Bit's looks: a row of app buttons on the Bar, an app's windows, its jump list menu, and previews.

use mochi_core::events::{IconRef, JumpList, TaskApp, TaskWindow, TasksState};
use mochi_glaze::TextSize;
use mochi_ui::node::GroupStyle;
use mochi_ui::{Align, ListItem, Node, Tone, glyph};

use super::logic::{self, Mark};

/// An app icon on the Bar: with the item's padding and the mark under it, it fills a 36-DIP Bar's pill exactly.
const ICON: f32 = 18.0;
const BADGE: f32 = 10.0;
/// Room for the mark under the icon, kept also when there is none so every icon sits at the same height.
const MARK: f32 = 4.0;
/// Widest a window title beside an icon gets with `labels`.
const LABEL: f32 = 100.0;
/// Most windows a peek previews.
const PEEK_WINDOWS: usize = 4;

pub fn closed(state: &TasksState, labels: bool) -> Node {
    // Put the breathing room inside each hit target. Compact before the Bar's 420-DIP limit.
    let (inset, gap) = match state.apps.len() {
        _ if labels => (0.0, 2.0),
        0..=12 => (4.0, 3.0),
        13..=14 => (2.0, 2.0),
        _ => (0.0, 2.0),
    };
    let items = state.apps.iter().map(|app| {
        let mut content = button(app);
        if labels && let Some(front) = app.windows.first() {
            let text = Node::text(title(app, &front.title)).max_width(LABEL);
            let text = if front.active { text.bold() } else { text };
            content = Node::row([content, text.into()]);
        } else if inset > 0.0 {
            content = Node::Row { children: vec![Node::Spacer(inset), content, Node::Spacer(inset)], gap: Some(0.0) };
        }
        Node::item(content, &app.key, logic::label(app), logic::item_state(app))
    });
    Node::Row { children: items.collect(), gap: Some(gap) }
}

/// The icon, the front window's badge over its corner, and the mark under it.
fn button(app: &TaskApp) -> Node {
    let mut icon = icon(app.icon.or_else(|| app.windows.first()?.icon), ICON);
    if let Some((badge, _)) = app.windows.first().and_then(|w| w.badge.as_ref()) {
        icon = Node::Badged { base: Box::new(icon), badge: Box::new(Node::AppIcon { icon: *badge, size: BADGE }) };
    }
    let mark = match logic::mark(app) {
        Mark::None => Node::Spacer(MARK),
        state @ (Mark::Running | Mark::Active) => {
            let active = state == Mark::Active;
            let tone = if active { Tone::Accent } else { Tone::Muted };
            let mark = Node::Progress { value: 1.0, width: if active { 11.0 } else { MARK }, tone };
            if app.windows.len() > 1 {
                Node::Row { children: vec![mark, Node::Progress { value: 1.0, width: MARK, tone }], gap: Some(2.0) }
            } else {
                mark
            }
        }
        Mark::Progress { value, tone } => Node::Progress { value, width: ICON, tone },
    };
    Node::Column { children: vec![icon, mark], gap: Some(0.0), align: Align::Centre }
}

/// An app's own icon, or the app glyph in a box of the same size.
fn icon(icon: Option<IconRef>, size: f32) -> Node {
    match icon {
        Some(icon) => Node::AppIcon { icon, size },
        None => Node::Badged {
            base: Box::new(Node::Spacer(size)),
            badge: Box::new(Node::icon_sized(glyph::APP, TextSize::Caption, Tone::Normal)),
        },
    }
}

fn title<'a>(app: &'a TaskApp, text: &'a str) -> &'a str {
    if text.trim().is_empty() { &app.name } else { text }
}

fn header(app: &TaskApp) -> Node {
    let source = app.icon.or_else(|| app.windows.first()?.icon);
    let mut children =
        vec![icon(source, 20.0), Node::text(&app.name).size(TextSize::Subtitle).bold().max_width(222.0).into()];
    if !app.windows.is_empty() {
        let count = Node::text(app.windows.len().to_string()).size(TextSize::Caption).bold().into();
        children.push(Node::Group { style: GroupStyle::Tile(Tone::Accent), content: Box::new(count) });
    }
    Node::Row { children, gap: Some(8.0) }
}

/// Keep the title and thumbnail in a single target, separate from the close button.
fn preview(app: &TaskApp, window: &TaskWindow, width: f32, height: f32) -> Node {
    let title = title(app, &window.title);
    let tone = if window.flashing {
        Tone::Warning
    } else if window.active {
        Tone::Accent
    } else {
        Tone::Muted
    };
    let marker = Node::Progress { value: 1.0, width: if window.active { 12.0 } else { MARK }, tone };
    let text = Node::text(title).max_width(width - 20.0);
    let text = if window.active { text.bold() } else { text };
    let caption = Node::Row { children: vec![marker, text.into()], gap: Some(8.0) };
    let content = Node::Column {
        children: vec![caption, Node::Thumbnail { window: window.id, width, height }],
        gap: Some(8.0),
        align: Align::Start,
    };
    Node::button(content, format!("Show {title}"), logic::activate(window.id))
}

pub fn windows(app: &TaskApp) -> Node {
    let mut rows = Vec::with_capacity(app.windows.len() + 1);
    rows.push(header(app));
    rows.extend(app.windows.iter().map(|window| {
        let title = title(app, &window.title);
        let close = Node::button(
            Node::icon_sized(glyph::CLOSE, TextSize::Caption, Tone::Muted),
            format!("Close {title}"),
            logic::close_window(window.id),
        );
        Node::card(Node::quiet(preview(app, window, 260.0, 146.0), close, 6.0))
    }));
    Node::Column { children: rows, gap: Some(8.0), align: Align::Start }
}

/// The jump list (or a line saying it is on its way), then start, pin or unpin, and close.
pub fn menu(app: &TaskApp, jump: Option<&JumpList>) -> Node {
    let mut rows = Vec::new();
    match jump.filter(|j| j.app == app.key) {
        None => rows.push(heading("Loading…")),
        Some(list) => {
            for category in list.categories.iter().filter(|c| !c.items.is_empty()) {
                if !category.name.trim().is_empty() {
                    rows.push(heading(&category.name));
                }
                rows.extend(category.items.iter().map(|item| {
                    let content =
                        Node::row([icon_or(item.icon, glyph::FILE), Node::text(&item.title).max_width(300.0).into()]);
                    ListItem { content, action: Some(logic::jump(item.id)), label: item.title.clone(), selected: false }
                }));
            }
        }
    }
    let mut sections = Vec::with_capacity(2);
    if !rows.is_empty() {
        sections.push(menu_section(rows));
    }
    let mut rows = Vec::with_capacity(3);
    let launch = Node::row([icon_or(app.icon, glyph::APP), Node::text(&app.name).bold().max_width(300.0).into()]);
    rows.push(ListItem {
        content: launch,
        label: format!("Start {}", app.name),
        action: Some(logic::launch(&app.key)),
        selected: false,
    });
    let (pin_glyph, pin_text) = if app.pinned { (glyph::UNPIN, "Unpin") } else { (glyph::PIN, "Pin") };
    rows.push(labelled(pin_glyph, pin_text, logic::pin(&app.key, app.pinned)));
    match app.windows.len() {
        0 => {}
        1 => rows.push(labelled(glyph::CLOSE, "Close window", logic::close_all(&app.key))),
        _ => rows.push(labelled(glyph::CLOSE, "Close all windows", logic::close_all(&app.key))),
    }
    sections.push(menu_section(rows));
    Node::Column { children: sections, gap: Some(8.0), align: Align::Start }
}

/// Both lists need the same hit width, even when the only commands are short ones like Pin.
fn menu_section(mut rows: Vec<ListItem>) -> Node {
    let first = &mut rows[0].content;
    let width = Node::Row { children: vec![Node::Spacer(0.0), Node::Spacer(0.0)], gap: Some(330.0) };
    let face = std::mem::replace(first, Node::Spacer(0.0));
    *first = Node::Column { children: vec![width, face], gap: Some(0.0), align: Align::Start };
    Node::card(Node::List(rows))
}

/// Show the total count even when only the first few windows fit in the peek.
pub fn peek(app: &TaskApp) -> Node {
    let heading = header(app);
    if app.windows.is_empty() {
        return heading;
    }
    let cells: Vec<_> =
        app.windows.iter().take(PEEK_WINDOWS).map(|window| Node::card(preview(app, window, 216.0, 122.0))).collect();
    let grid = Node::Grid { columns: cells.len().min(2) as u16, cells };
    Node::Column { children: vec![heading, grid], gap: Some(8.0), align: Align::Start }
}

fn icon_or(icon: Option<IconRef>, fallback: char) -> Node {
    match icon {
        Some(icon) => Node::AppIcon { icon, size: 16.0 },
        None => Node::icon(fallback),
    }
}

fn heading(text: &str) -> ListItem {
    let content = Node::text(text).bold().size(TextSize::Caption).tone(Tone::Muted).max_width(330.0).into();
    ListItem { content, action: None, label: text.into(), selected: false }
}

fn labelled(icon: char, text: &str, action: mochi_core::command::Action) -> ListItem {
    let tone = if icon == glyph::CLOSE { Tone::Muted } else { Tone::Accent };
    let content = Node::row([Node::icon_sized(icon, TextSize::Body, tone), Node::text(text).into()]);
    ListItem { content, action: Some(action), label: text.into(), selected: false }
}
