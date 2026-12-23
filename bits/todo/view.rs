//! The todo Bit's looks: how many things are left on the Bar, and the list with a field to add to it when open.

use mochi_core::command::Action;
use mochi_core::events::Todo;
use mochi_glaze::TextSize;
use mochi_ui::node::GroupStyle;
use mochi_ui::{Align, Node, Tone, glyph};

use super::command;
use crate::lane;
use crate::pages::Page;

const WIDTH: f32 = 340.0;
const INNER: f32 = WIDTH - 20.0;
/// How many to-dos show at once.
const ROWS: usize = 10;

pub fn closed(left: usize) -> Node {
    if left == 0 {
        return Node::icon_sized(glyph::CHECKLIST, TextSize::Body, Tone::Muted);
    }
    Node::row([
        Node::icon_sized(glyph::CHECKLIST, TextSize::Body, Tone::Accent),
        Node::text(left.to_string()).bold().into(),
    ])
}

/// `todos` has what is done last.
pub fn open(id: &str, draft: &str, todos: &[Todo], page: &Page) -> Node {
    let add = Node::icon_sized(glyph::ADD, TextSize::Body, Tone::Accent);
    let field = Node::input(draft, "Add something to do", format!("bit.{id}.draft"), WIDTH - 40.0);
    let mut children = vec![Node::Row {
        children: vec![
            Node::Group { style: GroupStyle::Tile(Tone::Accent), content: Box::new(add) },
            field.on_submit("todo.add"),
        ],
        gap: Some(8.0),
    }];
    let (shown, navigation) = page.rows(id, todos, ROWS);
    let (left, done) = shown.split_at(shown.partition_point(|todo| !todo.done));
    let mut rows: Vec<Node> = Vec::with_capacity(shown.len() + 2);
    if todos.first().is_none_or(|todo| todo.done) {
        let nothing = Node::text("Nothing to do").tone(Tone::Muted).into();
        rows.push(lane(INNER, nothing, Align::Centre));
    }
    rows.extend(left.iter().map(row));
    if !done.is_empty() {
        let heading = Node::text("Done").size(TextSize::Caption).tone(Tone::Muted).bold().into();
        let clear = Node::text("Clear").size(TextSize::Caption).tone(Tone::Muted).into();
        rows.push(Node::Row {
            children: vec![
                lane(INNER - 70.0, heading, Align::Start),
                lane(70.0, Node::button(clear, "Clear what is done", Action::command("todo.clear")), Align::End),
            ],
            gap: Some(0.0),
        });
        rows.extend(done.iter().map(row));
    }
    children.push(Node::card(Node::Column { children: rows, gap: Some(2.0), align: Align::Start }));
    children.extend(navigation.map(|navigation| lane(WIDTH, navigation, Align::Centre)));
    Node::Column { children, gap: Some(8.0), align: Align::Start }
}

fn row(todo: &Todo) -> Node {
    let room = INNER - 82.0;
    let (icon, tone, verb, tick) = if todo.done {
        (glyph::CHECKED, Tone::Muted, "Not done", "todo.undo")
    } else {
        (glyph::UNCHECKED, Tone::Accent, "Done", "todo.done")
    };
    let text = Node::text(&todo.text).max_width(room);
    let text = if todo.done { text.tone(Tone::Muted) } else { text };
    let face = Node::Row {
        children: vec![Node::icon_sized(icon, TextSize::Body, tone), lane(room, text.into(), Align::Start)],
        gap: Some(8.0),
    };
    let remove = Node::icon_sized(glyph::CLOSE, TextSize::Caption, Tone::Muted);
    Node::Row {
        children: vec![
            Node::button(face, format!("{verb}: {}", todo.text), command(tick, todo)),
            Node::button(remove, format!("Remove {}", todo.text), command("todo.remove", todo)),
        ],
        gap: Some(2.0),
    }
}
