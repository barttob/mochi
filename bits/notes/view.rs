//! The notes Bit's looks: an icon on the Bar; open, the list with a field for a new note, or one note to edit. One too
//! long for that shows in pages, with a field to add to it.

use mochi_core::command::{Action, Invocation};
use mochi_core::events::Note;
use mochi_core::notes::LONGEST;
use mochi_glaze::TextSize;
use mochi_ui::{Align, Node, Tone, glyph};

use super::logic;
use crate::pages::Page;
use crate::{adding, lane};

const WIDTH: f32 = 340.0;
const INNER: f32 = WIDTH - 20.0;
/// Notes on a page, and lines of one note.
const ROWS: usize = 7;
const LINES: usize = 15;
/// How high the editor is, DIPs.
const EDITOR: f32 = 340.0;
/// Characters that fit a line, about.
const ROOM: usize = 46;
pub const MORE: &str = "There is more in the file";

pub fn closed() -> Node {
    Node::icon_sized(glyph::NOTE, TextSize::Body, Tone::Accent)
}

fn with_id(name: &str, note: &Note) -> Action {
    Action::Command(Invocation::with_arg(name, note.id.to_string()))
}

fn small(text: &str) -> mochi_ui::node::Text {
    Node::text(text).size(TextSize::Caption).tone(Tone::Muted)
}

fn problem_line(problem: Option<&str>) -> Option<Node> {
    problem.map(|problem| Node::text(problem).size(TextSize::Caption).tone(Tone::Warning).max_width(WIDTH).into())
}

fn field(id: &str, draft: &str, hint: &str, command: &str) -> Node {
    adding(Node::input(draft, hint, format!("bit.{id}.draft"), WIDTH - 40.0).on_submit(command), hint)
}

pub fn list(id: &str, notes: &[Note], draft: &str, problem: Option<&str>, page: &Page) -> Node {
    let mut children = vec![field(id, draft, "Write a note", "notes.new")];
    children.extend(problem_line(problem));
    let (shown, navigation) = page.rows(id, notes, ROWS);
    let rows = if shown.is_empty() {
        vec![lane(INNER, Node::text("Nothing written down yet").tone(Tone::Muted).into(), Align::Centre)]
    } else {
        shown.iter().map(row).collect()
    };
    children.push(Node::card(Node::Column { children: rows, gap: Some(2.0), align: Align::Start }));
    children.extend(navigation.map(|navigation| lane(WIDTH, navigation, Align::Centre)));
    Node::Column { children, gap: Some(8.0), align: Align::Start }
}

fn row(note: &Note) -> Node {
    let room = INNER - 16.0;
    let face = Node::Column {
        children: vec![
            Node::text(&note.title).bold().max_width(room).into(),
            small(logic::preview(note).unwrap_or("—")).max_width(room).into(),
        ],
        gap: Some(1.0),
        align: Align::Start,
    };
    Node::button(lane(room, face, Align::Start), format!("Open {}", note.title), with_id("notes.show", note))
}

/// A note's name between the way back and what can be done with it, which with `edit` is to open it elsewhere.
fn header(note: &Note, edit: bool) -> Node {
    let room = WIDTH - if edit { 116.0 } else { 80.0 };
    let title = Node::text(&note.title).size(TextSize::Subtitle).heading().max_width(room);
    let mut children = vec![
        Node::icon_button(glyph::CHEVRON_LEFT, "All notes", Action::command("notes.show")),
        lane(room, title.into(), Align::Start),
    ];
    if edit {
        children.push(Node::icon_button(glyph::EDIT, "Open in another program", with_id("notes.edit", note)));
    }
    children.push(Node::icon_button(glyph::DELETE, "Move to the Recycle Bin", with_id("notes.remove", note)));
    Node::Row { children, gap: Some(4.0) }
}

/// `text` is the note's, as it has been typed so far.
pub fn editor(note: &Note, text: &str, problem: Option<&str>) -> Node {
    let area = Node::Area {
        value: text.into(),
        placeholder: "Write something".into(),
        on_change: format!("notes.write {}", note.id),
        label: format!("Text of {}", note.title),
        width: WIDTH,
        height: EDITOR,
        max: LONGEST,
    };
    let mut children = vec![header(note, false), area];
    children.push(problem_line(problem).unwrap_or_else(|| small("Saved as you type").into()));
    Node::Column { children, gap: Some(8.0), align: Align::Start }
}

pub fn note(id: &str, note: &Note, draft: &str, problem: Option<&str>, page: &Page) -> Node {
    let lines = logic::wrap(&note.text, ROOM);
    let (shown, navigation) = page.rows(id, &lines, LINES);
    let last = shown.last().map(|line| line as *const String) == lines.last().map(|line| line as *const String);
    let mut rows: Vec<Node> = shown.iter().map(|line| Node::text(line).max_width(INNER).into()).collect();
    if rows.is_empty() {
        rows.push(Node::text("Empty").tone(Tone::Muted).into());
    }
    if note.cut && last {
        rows.push(small(MORE).into());
    }
    let text = Node::Column { children: rows, gap: Some(2.0), align: Align::Start };
    let mut children = vec![header(note, true), Node::card(lane(INNER, text, Align::Start))];
    children.extend(navigation.map(|navigation| lane(WIDTH, navigation, Align::Centre)));
    children.extend(problem_line(problem));
    children.push(field(id, draft, "Add a line", "notes.append"));
    Node::Column { children, gap: Some(8.0), align: Align::Start }
}
