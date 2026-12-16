//! The pocket Bit's looks: an icon and a count on the Bar, and the pockets with what the shown one holds when open.

use mochi_core::command::{Action, Invocation};
use mochi_core::drag::Drag;
use mochi_core::events::{PocketItem, PocketKind, PocketState};
use mochi_glaze::TextSize;
use mochi_ui::{Node, Tone, glyph};

use super::logic;

pub const EMPTY: &str = "Drop files, text or links here, or paste";

pub fn closed(state: &PocketState) -> Node {
    let icon = Node::icon(glyph::POCKET);
    match state.items.len() {
        0 => icon,
        count => Node::row([icon, Node::text(count.to_string()).into()]),
    }
}

/// The pockets and the new-pocket field, the mode and actions, then the items or a line saying how to add some.
pub fn open(id: &str, name: &str, state: &PocketState) -> Node {
    let mut pockets: Vec<Node> = state
        .pockets
        .iter()
        .enumerate()
        .map(|(index, (pocket, count))| {
            let content = Node::row([
                Node::text(pocket).max_width(90.0).into(),
                Node::text(count.to_string()).tone(Tone::Muted).into(),
            ]);
            let action = Action::Command(Invocation::with_arg("pocket.switch", pocket));
            filled(Node::button(content, format!("Show pocket {pocket}"), action), index == state.current)
        })
        .collect();
    pockets.push(Node::input(name, "New pocket", format!("bit.{id}.name"), 110.0).on_submit("pocket.new"));

    let mode = |moves: bool, text: &str| {
        let arg = if moves { "move" } else { "copy" };
        let action = Action::Command(Invocation::with_arg("pocket.mode", arg));
        filled(Node::button(Node::text(text).into(), format!("Drag files out to {arg}"), action), state.moves == moves)
    };
    let mut actions = vec![
        mode(false, "Copy"),
        mode(true, "Move"),
        labelled(glyph::PASTE, "Paste", "Paste into the pocket", Action::command("pocket.paste")),
    ];
    let files = logic::present_files(&state.items);
    // Also with one file: it is the keyboard's way to put files on the clipboard.
    if !files.is_empty() {
        let ids: Vec<String> = files.iter().map(|f| f.id.to_string()).collect();
        let drag = Drag {
            items: files.iter().map(|f| logic::carried(f)).collect(),
            moves: state.moves,
            after: Some(Invocation::with_arg("pocket.dragged", ids.join(","))),
        };
        let all = labelled(glyph::COPY, "All files", "Drag or copy all files", Action::command("pocket.copy"));
        actions.push(all.draggable(drag));
    }
    if !state.items.is_empty() {
        actions.push(Node::button(Node::text("Clear").into(), "Take everything out", Action::command("pocket.clear")));
    }
    if state.pockets.len() > 1 {
        actions.push(Node::button(
            Node::text("Forget").into(),
            "Forget this pocket; its files stay",
            Action::command("pocket.delete"),
        ));
    }

    let (shown, more) = logic::shown(&state.items);
    let body = if shown.is_empty() {
        Node::text(EMPTY).tone(Tone::Muted).into()
    } else {
        let mut rows: Vec<Node> = shown.iter().map(|item| row(id, item, state.moves)).collect();
        if more > 0 {
            rows.push(Node::text(format!("{more} more")).tone(Tone::Muted).into());
        }
        Node::Column { children: rows, gap: Some(2.0), align: Default::default() }
    };
    Node::column([Node::row(pockets), Node::row(actions), body])
}

/// Remove first, so a narrow look cuts the name rather than the button; the rest opens, copies or drags the item.
fn row(id: &str, item: &PocketItem, moves: bool) -> Node {
    let remove = Action::Command(Invocation::with_arg("pocket.remove", item.id.to_string()));
    let name = logic::name(item);
    let mut content = vec![
        Node::icon_sized(logic::glyph(item), TextSize::Body, if item.missing { Tone::Muted } else { Tone::Normal }),
        Node::text(name).max_width(210.0).into(),
    ];
    if let Some(detail) = logic::detail(item) {
        let tone = if item.missing { Tone::Warning } else { Tone::Muted };
        content.push(Node::text(detail).tone(tone).max_width(90.0).into());
    }
    let (action, label) = match item.kind {
        _ if item.missing => (Action::command(format!("bit.{id}.refresh")), format!("Look for {name} again")),
        PocketKind::File | PocketKind::Folder | PocketKind::Link => {
            (Action::Open(item.value.clone()), format!("Open {name}"))
        }
        PocketKind::Text => {
            (Action::Command(Invocation::with_arg("pocket.copy", item.id.to_string())), format!("Copy {name}"))
        }
    };
    let mut button = Node::button(Node::row(content), label, action);
    if !item.missing {
        button = button.draggable(Drag {
            items: vec![logic::carried(item)],
            moves,
            after: Some(Invocation::with_arg("pocket.dragged", item.id.to_string())),
        });
    }
    Node::row([Node::icon_button(glyph::CLOSE, "Remove", remove), button])
}

fn labelled(icon: char, text: &str, label: &str, action: Action) -> Node {
    Node::button(Node::row([Node::icon(icon), Node::text(text).into()]), label, action)
}

fn filled(button: Node, on: bool) -> Node {
    match button {
        Node::Button { content, action, label, .. } => Node::Button { content, action, label, filled: on },
        other => other,
    }
}
