//! The tasks Bit's looks: a row of app buttons on the Bar, an app's windows, its jump list menu, and previews.

use mochi_core::events::{IconRef, JumpList, TaskApp, TasksState};
use mochi_glaze::TextSize;
use mochi_ui::{Align, Node, Tone, glyph};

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
    let items = state.apps.iter().map(|app| {
        let mut content = button(app);
        if labels && let Some(front) = app.windows.first() {
            content = Node::row([content, Node::text(&front.title).max_width(LABEL).into()]);
        }
        Node::item(content, &app.key, logic::label(app), logic::item_state(app))
    });
    Node::Row { children: items.collect(), gap: Some(2.0) }
}

/// The icon, the front window's badge over its corner, and the mark under it.
fn button(app: &TaskApp) -> Node {
    let mut icon = icon(app.icon, ICON);
    if let Some((badge, _)) = app.windows.first().and_then(|w| w.badge.as_ref()) {
        icon = Node::Badged { base: Box::new(icon), badge: Box::new(Node::AppIcon { icon: *badge, size: BADGE }) };
    }
    let mark = match logic::mark(app) {
        Mark::None => Node::Spacer(MARK),
        Mark::Running => Node::Progress { value: 1.0, width: 6.0, tone: Tone::Muted },
        Mark::Active => Node::Progress { value: 1.0, width: 12.0, tone: Tone::Accent },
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

/// Each window as a preview with its title, a click bringing it up, and a small close button beside it.
pub fn windows(app: &TaskApp) -> Node {
    let rows = app.windows.iter().map(|window| {
        let content = Node::column([
            Node::text(&window.title).max_width(200.0).into(),
            Node::Thumbnail { window: window.id, width: 200.0, height: 120.0 },
        ]);
        Node::row([
            Node::button(content, format!("Show {}", window.title), logic::activate(window.id)),
            Node::icon_button(glyph::CLOSE, format!("Close {}", window.title), logic::close_window(window.id)),
        ])
    });
    Node::Column { children: rows.collect(), gap: Some(2.0), align: Align::Start }
}

/// The jump list (or a line saying it is on its way), then start, pin or unpin, and close.
pub fn menu(app: &TaskApp, jump: Option<&JumpList>) -> Node {
    let mut rows = Vec::new();
    match jump.filter(|j| j.app == app.key) {
        None => rows.push(Node::text("Loading…").tone(Tone::Muted).into()),
        Some(list) => {
            for category in list.categories.iter().filter(|c| !c.items.is_empty()) {
                rows.push(Node::text(&category.name).size(TextSize::Caption).tone(Tone::Muted).into());
                rows.extend(category.items.iter().map(|item| {
                    let content =
                        Node::row([icon_or(item.icon, glyph::FILE), Node::text(&item.title).max_width(300.0).into()]);
                    Node::button(content, &item.title, logic::jump(item.id))
                }));
            }
        }
    }
    let launch = Node::row([icon_or(app.icon, glyph::APP), Node::text(&app.name).max_width(300.0).into()]);
    rows.push(Node::button(launch, format!("Start {}", app.name), logic::launch(&app.key)));
    let (pin_glyph, pin_text) = if app.pinned { (glyph::UNPIN, "Unpin") } else { (glyph::PIN, "Pin") };
    rows.push(labelled(pin_glyph, pin_text, logic::pin(&app.key, app.pinned)));
    match app.windows.len() {
        0 => {}
        1 => rows.push(labelled(glyph::CLOSE, "Close window", logic::close_all(&app.key))),
        _ => rows.push(labelled(glyph::CLOSE, "Close all windows", logic::close_all(&app.key))),
    }
    Node::Column { children: rows, gap: Some(2.0), align: Align::Start }
}

/// Previews of the first few windows, two to a row; the name alone when nothing runs.
pub fn peek(app: &TaskApp) -> Node {
    if app.windows.is_empty() {
        return Node::text(&app.name).into();
    }
    let cells: Vec<Node> = app
        .windows
        .iter()
        .take(PEEK_WINDOWS)
        .map(|window| {
            let content = Node::column([
                Node::text(&window.title).max_width(160.0).into(),
                Node::Thumbnail { window: window.id, width: 160.0, height: 100.0 },
            ]);
            Node::button(content, format!("Show {}", window.title), logic::activate(window.id))
        })
        .collect();
    Node::Grid { columns: cells.len().min(2) as u16, cells }
}

fn icon_or(icon: Option<IconRef>, fallback: char) -> Node {
    match icon {
        Some(icon) => Node::AppIcon { icon, size: 16.0 },
        None => Node::icon(fallback),
    }
}

fn labelled(icon: char, text: &str, action: mochi_core::command::Action) -> Node {
    Node::button(Node::row([Node::icon(icon), Node::text(text).into()]), text, action)
}
