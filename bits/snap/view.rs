//! The Snap Bit's looks: an icon on the Bar; open, a field to save the open windows and a row per saved set.

use mochi_core::command::{Action, Invocation};
use mochi_core::events::WorkspaceSummary;
use mochi_glaze::TextSize;
use mochi_ui::{Align, Node, Tone, glyph};

use super::logic;
use crate::lane;

const WIDTH: f32 = 320.0;
/// What a row's two buttons take.
const BUTTONS: f32 = 96.0;

pub fn closed() -> Node {
    Node::icon(glyph::ZONES)
}

pub fn open(id: &str, name: &str, sets: &[WorkspaceSummary]) -> Node {
    let caption = |text: String| Node::text(text).size(TextSize::Caption).tone(Tone::Muted).max_width(WIDTH).into();
    let mut children = vec![
        Node::text("Window sets").size(TextSize::Title).heading().into(),
        Node::input(name, "Save the open windows as …", format!("bit.{id}.name"), WIDTH).on_submit("snap.save"),
    ];
    if sets.is_empty() {
        children.push(caption("Nothing saved yet. Type a name and press Enter.".into()));
    } else {
        let rows = sets.iter().map(row).collect();
        children.push(Node::card(Node::Column { children: rows, gap: Some(8.0), align: Align::Start }));
    }
    children.push(caption("Hold Shift while dragging a window to see the zones.".into()));
    Node::Column { children, gap: Some(10.0), align: Align::Start }
}

fn row(set: &WorkspaceSummary) -> Node {
    let run = |command: &str| Action::Command(Invocation::with_arg(command, &set.name));
    let inner = WIDTH - 20.0;
    let words = Node::Column {
        children: vec![
            Node::text(&set.name).bold().max_width(inner - BUTTONS - 4.0).into(),
            Node::text(logic::windows(set.windows)).size(TextSize::Caption).tone(Tone::Muted).into(),
        ],
        gap: Some(0.0),
        align: Align::Start,
    };
    let open = Node::button(Node::text("Open").into(), format!("Open {}", set.name), run("snap.open"));
    let forget = Node::icon_button(glyph::CLOSE, format!("Forget {}", set.name), run("snap.forget"));
    // An icon button with a body-sized glyph is 35 DIPs wide.
    let end = BUTTONS - 35.0;
    let named = Node::quiet(lane(inner - BUTTONS - 4.0, words, Align::Start), forget, 4.0).across(inner - end);
    Node::Row { children: vec![named, lane(end, open, Align::End)], gap: Some(0.0) }
}
