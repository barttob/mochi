//! The Workspaces Bit's looks: the names in a row, screen by screen, and what is on one beside it.

use mochi_core::tiles::{Tiles, Workspace};
use mochi_glaze::TextSize;
use mochi_ui::{Align, ItemState, Node, Tone, glyph};

use super::logic;

const LONGEST: f32 = 120.0;
const PEEK: f32 = 260.0;

pub fn closed(state: Option<&Tiles>) -> Node {
    let Some(state) = state else {
        return Node::icon_sized(glyph::ZONES, TextSize::Body, Tone::Muted);
    };
    let mut children = Vec::new();
    if state.paused {
        children.push(Node::icon_sized(glyph::PAUSE, TextSize::Caption, Tone::Muted));
    }
    let mut screens: Vec<u32> = state.workspaces.iter().map(|workspace| workspace.screen).collect();
    screens.sort_unstable();
    screens.dedup();
    for (at, screen) in screens.into_iter().enumerate() {
        if at > 0 {
            children.push(Node::text("·").tone(Tone::Muted).into());
        }
        children.extend(state.workspaces.iter().filter(|workspace| workspace.screen == screen).map(name));
    }
    Node::Row { children, gap: Some(2.0) }
}

fn name(workspace: &Workspace) -> Node {
    let text = Node::text(&workspace.name).max_width(LONGEST);
    let text = match workspace {
        Workspace { shown: true, .. } => text.bold(),
        Workspace { urgent: true, .. } => text,
        _ => text.tone(Tone::Muted),
    };
    let state = match workspace {
        Workspace { in_use: true, .. } => ItemState::Active,
        Workspace { urgent: true, .. } => ItemState::Attention,
        _ => ItemState::Plain,
    };
    let mut label = format!("Workspace {}", workspace.name);
    for (is, words) in [
        (workspace.in_use, ", in use"),
        (workspace.shown && !workspace.in_use, ", shown"),
        (workspace.urgent, ", asks for attention"),
    ] {
        label.push_str(if is { words } else { "" });
    }
    Node::item(text.into(), &workspace.name, label, state)
}

/// What is on a workspace.
pub fn peek(state: &Tiles, name: &str) -> Option<Node> {
    let workspace = state.workspaces.iter().find(|workspace| workspace.name == name)?;
    let programs = logic::programs(workspace);
    let programs = if programs.is_empty() { "No windows".into() } else { programs };
    let caption = |text: &str| Node::text(text).size(TextSize::Caption).tone(Tone::Muted).max_width(PEEK).into();
    let mut children = vec![Node::text(programs).max_width(PEEK).into(), caption(&workspace.layout)];
    if state.paused {
        children.push(caption("Mochi Tiles is paused"));
    }
    Some(Node::Column { children, gap: Some(2.0), align: Align::Start })
}
