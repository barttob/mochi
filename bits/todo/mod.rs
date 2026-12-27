//! The todo Bit: a list of things to do, kept by the Todos service.

mod view;

use mochi_core::command::{Action, Invocation};
use mochi_core::events::{Event, Need, Todo};
use mochi_ui::{Node, glyph};

use crate::bit::{Bit, BitContext, Glance, Kind, Tile};
use crate::options::{self, OptionError, Options};
use crate::pages::Page;

pub const KIND: Kind = Kind {
    name: "todo",
    summary: "A list of things to do: type one, tick it off",
    create,
    sample: || {
        let todo = |id, text: &str, done| Todo { id, text: text.into(), done };
        vec![Event::Todos(vec![
            todo(1, "Book the train to Gdansk", false),
            todo(2, "Water the plants", true),
            todo(3, "Send Ana the photos", false),
            todo(4, "Buy wrapping paper", false),
        ])]
    },
};

fn create(options: &Options, ctx: &BitContext) -> Result<Box<dyn Bit>, OptionError> {
    options::only(options, &[])?;
    Ok(Box::new(List { id: ctx.id.to_string(), todos: Vec::new(), draft: String::new(), page: Page::default() }))
}

struct List {
    id: String,
    /// What is left to do in the order added, then what is done.
    todos: Vec<Todo>,
    draft: String,
    page: Page,
}

impl List {
    fn left(&self) -> usize {
        self.todos.partition_point(|todo| !todo.done)
    }
}

impl Bit for List {
    fn title(&self) -> String {
        "To-do".into()
    }

    fn needs(&self) -> Vec<Need> {
        vec![Need::Todos]
    }

    fn update(&mut self, event: &Event) -> bool {
        match event {
            Event::Todos(todos) => {
                let mut todos = todos.clone();
                todos.sort_by_key(|todo| todo.done);
                std::mem::replace(&mut self.todos, todos) != self.todos
            }
            Event::Command(invocation) if invocation.name == format!("bit.{}.open", self.id) => self.page.set(0),
            _ => false,
        }
    }

    fn command(&mut self, name: &str, arg: Option<&str>) -> bool {
        match name {
            "draft" => {
                let text = arg.unwrap_or_default();
                std::mem::replace(&mut self.draft, text.to_string()) != text
            }
            "page" => self.page.select(arg),
            _ => false,
        }
    }

    fn closed(&self) -> Node {
        view::closed(self.left())
    }

    fn open(&self) -> Option<Node> {
        Some(view::open(&self.id, &self.draft, &self.todos, &self.page))
    }

    fn tooltip(&self) -> Option<String> {
        Some(match self.left() {
            0 => "Nothing to do".into(),
            left => format!("{left} to do"),
        })
    }

    fn glance(&self) -> Vec<Glance> {
        let tile = Tile::new(glyph::CHECKLIST, "To-do");
        let tile = match self.todos.first().filter(|todo| !todo.done) {
            Some(next) => Tile { note: self.left().to_string(), line: next.text.clone(), ..tile },
            None => Tile { line: "Nothing to do".into(), idle: true, ..tile },
        };
        vec![Glance::Tall(view::glance(&self.id, &self.todos, self.left()), tile)]
    }
}

/// `name` for the to-do with this id.
fn command(name: &str, todo: &Todo) -> Action {
    Action::Command(Invocation::with_arg(name, todo.id.to_string()))
}

#[cfg(test)]
mod tests {
    use mochi_core::time::LocaleNames;

    use super::*;

    fn bit() -> Box<dyn Bit> {
        create(&Options::new(), &BitContext { id: "todo", locale: &LocaleNames::english() }).unwrap()
    }

    #[test]
    fn lists_what_is_left_before_what_is_done() {
        let mut bit = bit();
        assert!(bit.closed().texts().is_empty());
        assert!(bit.open().unwrap().texts().contains(&"Nothing to do"));
        for event in (KIND.sample)() {
            assert!(bit.update(&event));
            assert!(!bit.update(&event));
        }
        assert_eq!(bit.closed().texts(), ["3"]);
        let open = bit.open().unwrap();
        let texts = open.texts();
        let at = |text: &str| texts.iter().position(|t| *t == text).unwrap();
        assert!(at("Book the train to Gdansk") < at("Buy wrapping paper"));
        assert!(at("Buy wrapping paper") < at("Water the plants"));
        let actions = open.actions();
        for expected in ["todo.add", "todo.clear"] {
            assert!(actions.contains(&Action::command(expected)), "{expected}");
        }
        for (name, id) in [("todo.done", "1"), ("todo.undo", "2"), ("todo.remove", "3")] {
            assert!(actions.contains(&Action::Command(Invocation::with_arg(name, id))), "{name}");
        }
        let card = |bit: &dyn Bit| match bit.glance().remove(0) {
            Glance::Tall(node, tile) => (node, tile),
            other => panic!("{other:?}"),
        };
        let (home, tile) = card(bit.as_ref());
        assert_eq!((tile.note.as_str(), tile.line.as_str()), ("3", "Book the train to Gdansk"));
        assert_eq!(
            home.texts(),
            ["To-do", "3", "Book the train to Gdansk", "Send Ana the photos", "Buy wrapping paper"]
        );
        let tick = |id: &str| Action::Command(Invocation::with_arg("todo.done", id));
        let open = Action::Command(Invocation::with_arg("blob.tab", "todo"));
        assert_eq!(
            home.actions(),
            [open.clone(), tick("1"), tick("3"), tick("4")],
            "ticked off without opening the tab"
        );

        // What was just ticked off stays in sight, to put back.
        bit.update(&Event::Todos(vec![Todo { id: 1, text: "Sweep".into(), done: true }]));
        assert!(bit.closed().texts().is_empty());
        let (home, tile) = card(bit.as_ref());
        assert!(tile.idle);
        assert_eq!(home.texts(), ["To-do", "Sweep"]);
        assert_eq!(home.actions()[1], Action::Command(Invocation::with_arg("todo.undo", "1")));
        bit.update(&Event::Todos(Vec::new()));
        assert_eq!(card(bit.as_ref()).0.texts(), ["To-do", "Nothing to do"]);
    }

    #[test]
    fn long_lists_have_pages() {
        let mut bit = bit();
        let todos = (1..=25).map(|id| Todo { id, text: format!("Thing {id}"), done: id > 20 }).collect();
        bit.update(&Event::Todos(todos));
        let shows = |bit: &dyn Bit, text: &str| bit.open().unwrap().texts().contains(&text);
        assert!(shows(bit.as_ref(), "Thing 1") && !shows(bit.as_ref(), "Thing 11"));
        assert!(bit.command("page", Some("2")));
        assert!(shows(bit.as_ref(), "Thing 25") && !shows(bit.as_ref(), "Thing 20"));
        assert!(bit.update(&Event::Command(Invocation::new("bit.todo.open"))), "opening starts at the top");
        assert!(shows(bit.as_ref(), "Thing 1"));
    }

    #[test]
    fn keeps_what_is_being_typed() {
        let mut bit = bit();
        assert!(bit.command("draft", Some("buy mi")));
        assert!(!bit.command("draft", Some("buy mi")));
        assert!(bit.command("draft", None));
    }
}
