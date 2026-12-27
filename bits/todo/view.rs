//! The todo Bit's looks: how many things are left on the Bar, and the list with a field to add to it when open.

use mochi_core::command::{Action, Invocation};
use mochi_core::events::Todo;
use mochi_glaze::TextSize;
use mochi_ui::node::GroupStyle;
use mochi_ui::{Align, Node, Tone, glyph};

use super::command;
use crate::home::CARD;
use crate::lane;
use crate::pages::Page;

const WIDTH: f32 = 340.0;
const INNER: f32 = WIDTH - 20.0;
/// How many to-dos show at once.
const ROWS: usize = 10;
/// How many the home tab's card shows.
const GLANCE_ROWS: usize = 3;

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

/// The home tab's card: how many are left, and the first few to tick off there.
pub fn glance(id: &str, todos: &[Todo], left: usize) -> Node {
    let small = |text: &str| Node::text(text).size(TextSize::Caption).tone(Tone::Muted);
    let count = 32.0;
    let mut title = vec![
        Node::icon_sized(glyph::CHECKLIST, TextSize::Caption, Tone::Muted),
        lane(CARD - 16.0 - 22.0 - 6.0 - count, small("To-do").bold().into(), Align::Start),
    ];
    if left > 0 {
        title.push(lane(count, small(&left.to_string()).max_width(count).into(), Align::End));
    }
    let title = Node::Row { children: title, gap: Some(6.0) };
    let open = Action::Command(Invocation::with_arg("blob.tab", id));
    let mut children = vec![Node::button(lane(CARD - 16.0, title, Align::Start), "To-do", open)];
    if todos.is_empty() {
        let nothing = Node::text("Nothing to do").tone(Tone::Muted).into();
        children.push(lane(CARD - 16.0, nothing, Align::Start));
    }
    children.extend(todos.iter().take(GLANCE_ROWS).map(|todo| tick(todo, CARD - 46.0)));
    Node::card(Node::Column { children, gap: Some(0.0), align: Align::Centre })
}

/// A to-do that a click ticks off or puts back, its text `room` DIPs wide.
fn tick(todo: &Todo, room: f32) -> Node {
    let (icon, tone, verb, tick) = if todo.done {
        (glyph::CHECKED, Tone::Success, "Not done", "todo.undo")
    } else {
        (glyph::UNCHECKED, Tone::Accent, "Done", "todo.done")
    };
    let text = Node::text(&todo.text).max_width(room);
    let text = if todo.done { text.tone(Tone::Muted) } else { text };
    let face = Node::Row {
        children: vec![Node::icon_sized(icon, TextSize::Body, tone), lane(room, text.into(), Align::Start)],
        gap: Some(8.0),
    };
    Node::button(face, format!("{verb}: {}", todo.text), command(tick, todo))
}

fn row(todo: &Todo) -> Node {
    let remove = Node::icon_sized(glyph::CLOSE, TextSize::Caption, Tone::Muted);
    let remove = Node::button(remove, format!("Remove {}", todo.text), command("todo.remove", todo));
    Node::quiet(tick(todo, INNER - 82.0), remove, 2.0)
}
