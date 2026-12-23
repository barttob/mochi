//! The Todos service: the to-do list, kept in `todo.txt` in the state folder.
//!
//! The file holds one `[ ] text` or `[x] text` line per to-do, in the order they were added. Ids are given out on load
//! and add, so they are stable only for a run. The thread sleeps until a command arrives; every change is written at
//! once and reported with `Event::Todos`.

use std::io;
use std::path::Path;

use mochi_core::events::{Event, ServiceCommand, Todo};

use crate::store;
use crate::worker::{Inbox, Wake, Worker};
use crate::{Service, Sink};

pub(crate) struct Todos(Worker<ServiceCommand>);

impl Service for Todos {
    fn command(&self, command: ServiceCommand) {
        self.0.post(command);
    }
}

pub(crate) fn start(sink: Sink) -> Todos {
    Todos(Worker::spawn("mochi-todos", move |inbox| run(&inbox, &sink)))
}

fn run(inbox: &Inbox<ServiceCommand>, sink: &Sink) {
    let mut path = match store::state_dir() {
        Ok(dir) => Some(dir.join("todo.txt")),
        Err(error) => {
            eprintln!("mochi: no state folder for to-dos: {error}");
            None
        }
    };
    let mut list =
        store::load(&mut path, |path| std::fs::read_to_string(path).map(|text| List::parse(&text))).unwrap_or_default();
    if !sink.send(Event::Todos(list.todos.clone())) {
        return;
    }
    loop {
        let changed = match inbox.wait(None) {
            Wake::Stop => return,
            Wake::Timeout => false,
            Wake::Message(command) => list.apply(command),
        };
        if !changed {
            continue;
        }
        if let Some(path) = &path
            && let Err(error) = save(path, &list)
        {
            eprintln!("mochi: cannot save to-dos: {error}");
        }
        if !sink.send(Event::Todos(list.todos.clone())) {
            return;
        }
    }
}

/// Every to-do in the order added, and the last id given out.
#[derive(Debug, Default, PartialEq)]
struct List {
    todos: Vec<Todo>,
    last_id: u64,
}

impl List {
    /// Reads the file's text. A line without a box, such as one added by hand, is still to do.
    fn parse(text: &str) -> Self {
        let mut list = Self::default();
        for line in text.trim_start_matches('\u{feff}').lines() {
            let line = line.trim();
            let (done, text) = match (line.strip_prefix("[ ]"), line.strip_prefix("[x]")) {
                (Some(text), _) => (false, text),
                (_, Some(text)) => (true, text),
                _ => (false, line),
            };
            list.add(text, done);
        }
        list
    }

    fn to_text(&self) -> String {
        self.todos.iter().map(|todo| format!("[{}] {}\n", if todo.done { 'x' } else { ' ' }, todo.text)).collect()
    }

    /// Adds a to-do on one line; false when there is no text.
    fn add(&mut self, text: &str, done: bool) -> bool {
        let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        if text.is_empty() {
            return false;
        }
        self.last_id += 1;
        self.todos.push(Todo { id: self.last_id, text, done });
        true
    }

    /// True when the list changed.
    fn apply(&mut self, command: ServiceCommand) -> bool {
        let before = self.todos.len();
        match command {
            ServiceCommand::TodoAdd(text) => return self.add(&text, false),
            ServiceCommand::TodoDone(id, done) => {
                let todo = self.todos.iter_mut().find(|todo| todo.id == id && todo.done != done);
                return todo.map(|todo| todo.done = done).is_some();
            }
            ServiceCommand::TodoRemove(id) => self.todos.retain(|todo| todo.id != id),
            ServiceCommand::TodoClear => self.todos.retain(|todo| !todo.done),
            // Other services' commands never come here.
            _ => {}
        }
        self.todos.len() != before
    }
}

fn save(path: &Path, list: &List) -> io::Result<()> {
    store::write_atomically(path, list.to_text().as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changes_the_list_and_says_whether_it_did() {
        let mut list = List::default();
        assert!(list.apply(ServiceCommand::TodoAdd(" buy\nmilk ".into())));
        assert!(!list.apply(ServiceCommand::TodoAdd(" \t".into())));
        assert!(list.apply(ServiceCommand::TodoAdd("call Ana".into())));
        assert!(list.apply(ServiceCommand::TodoDone(1, true)));
        assert!(!list.apply(ServiceCommand::TodoDone(1, true)), "already done");
        assert!(!list.apply(ServiceCommand::TodoDone(9, true)));
        assert_eq!(list.to_text(), "[x] buy milk\n[ ] call Ana\n");
        assert!(list.apply(ServiceCommand::TodoClear));
        assert!(!list.apply(ServiceCommand::TodoClear));
        assert_eq!(list.to_text(), "[ ] call Ana\n");
        assert!(list.apply(ServiceCommand::TodoAdd("again".into())));
        assert_eq!(list.todos[1].id, 3, "ids are never reused");
        assert!(list.apply(ServiceCommand::TodoRemove(2)));
        assert!(!list.apply(ServiceCommand::TodoRemove(2)));
    }

    #[test]
    fn reads_what_it_writes_and_lines_added_by_hand() {
        let list = List::parse("\u{feff}[x] done\r\n\r\n[ ] open\r\nby hand\n[ ]\n");
        assert_eq!(list.to_text(), "[x] done\n[ ] open\n[ ] by hand\n");
        assert_eq!(List::parse(&list.to_text()), list);

        let path = std::env::temp_dir().join(format!("mochi-todo-{}.txt", std::process::id()));
        save(&path, &list).unwrap();
        assert_eq!(List::parse(&std::fs::read_to_string(&path).unwrap()), list);
        std::fs::remove_file(&path).unwrap();
    }
}
