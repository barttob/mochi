//! The Workspaces Bit's looks: a place for each workspace, a dot or an icon, and what is on one beside it.

use mochi_core::tiles::{Tiles, Workspace};
use mochi_glaze::TextSize;
use mochi_ui::node::GroupStyle;
use mochi_ui::{Align, ItemState, Node, Tone, glyph};

use super::logic::{self, Slot};

/// The circle of the one in use. With an item's padding it leaves a little room in a 36-DIP Bar's pill.
const SLOT: f32 = 18.0;
const ICON: f32 = 14.0;
const DOT: f32 = 5.0;
const BADGE: f32 = 6.0;
/// Between the rows of two screens.
const APART: f32 = 12.0;
const PEEK: f32 = 260.0;

pub fn closed(state: Option<&Tiles>, slots: u32) -> Node {
    let Some(state) = state else {
        return Node::icon_sized(glyph::ZONES, TextSize::Body, Tone::Muted);
    };
    let mut children = Vec::new();
    if state.paused {
        children.push(Node::icon_sized(glyph::PAUSE, TextSize::Caption, Tone::Muted));
    }
    children.extend(logic::rows(state, slots).iter().map(|slots| row(slots)));
    Node::Row { children, gap: Some(APART) }
}

/// The places of a row, with those that have windows and are beside each other in one pill.
fn row(slots: &[Slot]) -> Node {
    let runs = slots.chunk_by(|a, b| a.has_windows() == b.has_windows());
    let run = |slots: &[Slot]| {
        let items = Node::Row { children: slots.iter().map(item).collect(), gap: Some(0.0) };
        if slots[0].has_windows() { group(GroupStyle::Pill, items) } else { items }
    };
    Node::Row { children: runs.map(run).collect(), gap: Some(0.0) }
}

fn item(slot: &Slot) -> Node {
    let face = match slot.workspace.filter(|_| slot.has_windows()) {
        Some(Workspace { icon: Some(icon), .. }) => within(Node::AppIcon { icon: *icon, size: ICON }, ICON),
        Some(_) => {
            let plain = Node::icon_sized(glyph::APP, TextSize::Caption, Tone::Normal);
            within(Node::Badged { base: Box::new(Node::Spacer(ICON)), badge: Box::new(plain) }, ICON)
        }
        None => {
            let is_in_use = slot.workspace.is_some_and(|workspace| workspace.in_use);
            let tone = if is_in_use { Tone::Normal } else { Tone::Muted };
            within(group(GroupStyle::Disc(tone), Node::Spacer(DOT)), DOT)
        }
    };
    let face = match slot.workspace {
        Some(Workspace { in_use: true, .. }) => group(GroupStyle::Disc(Tone::Accent), face),
        Some(Workspace { shown: true, .. }) => group(GroupStyle::Pill, face),
        _ => face,
    };
    let face = match slot.workspace {
        Some(Workspace { urgent: true, .. }) => {
            let mark = group(GroupStyle::Disc(Tone::Warning), Node::Spacer(BADGE));
            Node::Badged { base: Box::new(face), badge: Box::new(mark) }
        }
        _ => face,
    };
    Node::item(face, &slot.name, label(slot), ItemState::Plain)
}

fn group(style: GroupStyle, content: Node) -> Node {
    Node::Group { content: Box::new(content), style }
}

/// Something `size` DIPs wide and high in the middle of a place.
fn within(content: Node, size: f32) -> Node {
    let above = (SLOT - size) / 2.0;
    // Room above is as wide as it is high, and can be wider than the content.
    let beside = (SLOT - size.max(above)) / 2.0;
    let column = Node::Column {
        children: vec![Node::Spacer(above), content, Node::Spacer(above)],
        gap: Some(0.0),
        align: Align::Centre,
    };
    Node::Row { children: vec![Node::Spacer(beside), column, Node::Spacer(beside)], gap: Some(0.0) }
}

/// `Workspace 3`, or `Workspace 3 of screen 2` with separate numbers.
fn title(name: &str) -> String {
    match name.split_once(':') {
        Some((screen, number)) if logic::short(name) == number => format!("Workspace {number} of screen {screen}"),
        _ => format!("Workspace {name}"),
    }
}

fn label(slot: &Slot) -> String {
    let mut label = title(&slot.name);
    let is = |has: fn(&Workspace) -> bool| slot.workspace.is_some_and(has);
    for (is, words) in [
        (is(|workspace| workspace.in_use), ", in use"),
        (is(|workspace| workspace.shown && !workspace.in_use), ", shown"),
        (is(|workspace| workspace.urgent), ", asks for attention"),
        (!slot.has_windows(), ", empty"),
    ] {
        label.push_str(if is { words } else { "" });
    }
    let programs = slot.workspace.map(logic::programs).filter(|programs| !programs.is_empty());
    label + &programs.map(|programs| format!(": {programs}")).unwrap_or_default()
}

/// Which workspace it is, and what is on it.
pub fn peek(state: &Tiles, name: &str) -> Option<Node> {
    let workspace = state.workspaces.iter().find(|workspace| workspace.name == name);
    let programs = workspace.map(logic::programs).unwrap_or_default();
    let programs = if programs.is_empty() { "No windows".into() } else { programs };
    let caption = |text: &str| Node::text(text).size(TextSize::Caption).tone(Tone::Muted).max_width(PEEK).into();
    let mut children = vec![Node::text(title(name)).bold().into(), Node::text(programs).max_width(PEEK).into()];
    children.extend(workspace.map(|workspace| caption(&workspace.layout)));
    if state.paused {
        children.push(caption("Mochi Tiles is paused"));
    }
    Some(Node::Column { children, gap: Some(2.0), align: Align::Start })
}
