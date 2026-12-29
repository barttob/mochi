//! The pocket Bit's looks: an icon and a count on the Bar, and the pockets with what the shown one holds when open.

use mochi_core::command::{Action, Invocation};
use mochi_core::drag::Drag;
use mochi_core::events::{PocketItem, PocketKind, PocketState};
use mochi_glaze::TextSize;
use mochi_ui::node::GroupStyle;
use mochi_ui::{Align, Node, Tone, glyph};

use super::logic;

use crate::lane;

const WIDTH: f32 = 380.0;
const INNER: f32 = WIDTH - 20.0;
/// An item's name, and what kind of thing or in which folder it is.
const NAME: f32 = INNER - 150.0;
const DETAIL: f32 = 88.0;
pub const EMPTY: &str = "Drop files, text or links here";

pub fn closed(state: &PocketState) -> Node {
    match state.items.len() {
        0 => Node::icon(glyph::POCKET),
        count => Node::row([Node::icon(glyph::POCKET), Node::text(count.to_string()).bold().into()]),
    }
}

/// The pockets and the new-pocket field, the mode and actions, then the items or a line saying how to add some.
pub fn open(id: &str, name: &str, state: &PocketState, page: &crate::pages::Page) -> Node {
    let pockets: Vec<Node> = state
        .pockets
        .iter()
        .enumerate()
        .map(|(index, (pocket, count))| {
            let selected = index == state.current;
            let name = Node::text(pocket).max_width(90.0);
            let name = if selected { name.bold() } else { name };
            let content = Node::row([
                name.into(),
                Node::text(count.to_string()).size(TextSize::Caption).tone(Tone::Muted).into(),
            ]);
            Node::Button {
                content: Box::new(content),
                label: format!("Show pocket {pocket}"),
                action: Action::Command(Invocation::with_arg("pocket.switch", pocket)),
                filled: selected,
                on: Some(selected),
            }
        })
        .collect();
    let mut header = Vec::with_capacity(2);
    if !pockets.is_empty() {
        let tabs = Node::segments(Node::Wrap { children: pockets, gap: Some(2.0) });
        header.push(lane(218.0, tabs, Align::Start));
    }
    header.push(Node::input(name, "New pocket", format!("bit.{id}.name"), 154.0).on_submit("pocket.new"));

    let mode = |moves: bool, text: &str| {
        let arg = if moves { "move" } else { "copy" };
        let action = Action::Command(Invocation::with_arg("pocket.mode", arg));
        let chosen = state.moves == moves;
        let text = Node::text(text).bold().tone(if chosen { Tone::Normal } else { Tone::Muted });
        let button = Node::Button {
            content: Box::new(lane(56.0, text.into(), Align::Centre)),
            label: format!("Drag files out to {arg}"),
            action,
            filled: false,
            on: Some(chosen),
        };
        // Raised and not blue: the pocket shown is what is chosen here.
        if chosen { Node::raised(button) } else { button }
    };
    let switch = Node::segments(Node::Row { children: vec![mode(false, "Copy"), mode(true, "Move")], gap: Some(4.0) });
    let mode_label = Node::row([
        Node::icon_sized(glyph::UPLOAD, TextSize::Body, if state.moves { Tone::Warning } else { Tone::Muted }),
        Node::text("Drag files out").bold().into(),
    ]);
    let drag_mode = Node::Wrap { children: vec![lane(218.0, mode_label, Align::Start), switch], gap: Some(8.0) };
    // The main action only while there is nothing else to do.
    let empty = state.items.is_empty();
    let mut actions =
        vec![labelled(glyph::PASTE, "Paste", "Paste into the pocket", Action::command("pocket.paste"), empty)];
    let files = logic::present_files(&state.items);
    // Also with one file: it is the keyboard's way to put files on the clipboard.
    if !files.is_empty() {
        let ids: Vec<String> = files.iter().map(|f| f.id.to_string()).collect();
        let drag = Drag {
            items: files.iter().map(|f| logic::carried(f)).collect(),
            moves: state.moves,
            after: Some(Invocation::with_arg("pocket.dragged", ids.join(","))),
        };
        let all = labelled(glyph::COPY, "All files", "Drag or copy all files", Action::command("pocket.copy"), false);
        actions.push(all.draggable(drag));
    }
    if !empty {
        actions.push(Node::button(
            Node::text("Clear").tone(Tone::Muted).into(),
            "Take everything out",
            Action::command("pocket.clear"),
        ));
    }
    if state.pockets.len() > 1 {
        actions.push(Node::button(
            Node::text("Forget").tone(Tone::Muted).into(),
            "Forget this pocket; its files stay",
            Action::command("pocket.delete"),
        ));
    }

    let (shown, navigation) = page.rows(id, &state.items, logic::MAX_ROWS);
    let toolbar = Node::Wrap { children: actions, gap: Some(6.0) };
    let body = if shown.is_empty() {
        let icon = Node::icon_sized(glyph::POCKET, TextSize::Title, Tone::Muted);
        let empty = Node::Column {
            children: vec![
                Node::Spacer(8.0),
                Node::Group { style: GroupStyle::Tile(Tone::Muted), content: Box::new(icon) },
                Node::text(EMPTY).size(TextSize::Subtitle).heading().into(),
                Node::text("Or paste from the clipboard").tone(Tone::Muted).into(),
                toolbar,
                Node::Spacer(8.0),
            ],
            gap: Some(8.0),
            align: Align::Centre,
        };
        lane(INNER, empty, Align::Centre)
    } else {
        let compact = shown.len() > 7;
        let mut rows = Vec::with_capacity(shown.len() + 1);
        rows.push(lane(INNER, toolbar, Align::Start));
        rows.extend(shown.iter().map(|item| row(id, item, state.moves)));
        Node::Column { children: rows, gap: Some(if compact { 1.0 } else { 6.0 }), align: Align::Start }
    };
    let mut children = vec![Node::Wrap { children: header, gap: Some(8.0) }, drag_mode, Node::card(body)];
    children.extend(navigation.map(|nav| lane(WIDTH, nav, Align::Centre)));
    Node::Column { children, gap: Some(8.0), align: Align::Start }
}

/// The name and detail share one drag target. Remove stays separate, even when the row wraps.
fn row(id: &str, item: &PocketItem, moves: bool) -> Node {
    let remove = Action::Command(Invocation::with_arg("pocket.remove", item.id.to_string()));
    let name = logic::name(item);
    let detail = logic::detail(item).unwrap_or(match item.kind {
        PocketKind::Text => "Text",
        PocketKind::Link => "Link",
        PocketKind::Folder => "Folder",
        PocketKind::File => "File",
    });
    let tone = if item.missing { Tone::Warning } else { Tone::Muted };
    let detail = Node::text(detail).size(TextSize::Caption).tone(tone).max_width(DETAIL);
    let content = Node::Row {
        children: vec![
            Node::icon_sized(logic::glyph(item), TextSize::Body, tone),
            lane(NAME, Node::text(name).max_width(NAME).into(), Align::Start),
        ],
        gap: Some(8.0),
    };
    let (action, label) = match item.kind {
        _ if item.missing => (Action::command(format!("bit.{id}.refresh")), format!("Look for {name} again")),
        PocketKind::File | PocketKind::Folder | PocketKind::Link => {
            (Action::Open(item.value.clone()), format!("Open {name}"))
        }
        PocketKind::Text => {
            (Action::Command(Invocation::with_arg("pocket.copy", item.id.to_string())), format!("Copy {name}"))
        }
    };
    let mut button = Node::button(content, label, action);
    if !item.missing {
        button = button.draggable(Drag {
            items: vec![logic::carried(item)],
            moves,
            after: Some(Invocation::with_arg("pocket.dragged", item.id.to_string())),
        });
    }
    let close = Node::icon_sized(glyph::CLOSE, TextSize::Caption, Tone::Muted);
    let close = Node::button(close, format!("Remove {name}"), remove);
    Node::quiet(button, close, 8.0).across(INNER).resting(detail)
}

fn labelled(icon: char, text: &str, label: &str, action: Action, filled: bool) -> Node {
    let icon = Node::icon_sized(icon, TextSize::Caption, Tone::Muted);
    let face = Node::Row { children: vec![icon, Node::text(text).bold().into()], gap: Some(5.0) };
    Node::Button { content: Box::new(face), label: label.into(), action, filled, on: None }
}
