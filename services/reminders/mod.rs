//! The Reminders service: reminders typed in plain words, kept in `reminders.txt` in the state folder.
//!
//! The file holds one `2026-12-17T17:05<tab>text` line per reminder. Ids are given out on load and add, so they are
//! stable only for a run. The thread sleeps until a command arrives; every change is written at once and reported
//! with `Event::Reminders`, soonest first.

use std::io;
use std::path::Path;

use mochi_core::events::{Event, Reminder, ServiceCommand};
use mochi_core::time::LocalTime;
use mochi_core::when;

use crate::store;
use crate::worker::{Inbox, Wake, Worker};
use crate::{Service, Sink};

pub(crate) struct Reminders(Worker<ServiceCommand>);

impl Service for Reminders {
    fn command(&self, command: ServiceCommand) {
        self.0.post(command);
    }
}

pub(crate) fn start(sink: Sink) -> Reminders {
    Reminders(Worker::spawn("mochi-reminders", move |inbox| run(&inbox, &sink)))
}

fn run(inbox: &Inbox<ServiceCommand>, sink: &Sink) {
    let path = match store::state_dir() {
        Ok(dir) => Some(dir.join("reminders.txt")),
        Err(error) => {
            eprintln!("mochi: no state folder for reminders: {error}");
            None
        }
    };
    let mut book = match path.as_deref().map(load).transpose() {
        Ok(book) => book.unwrap_or_default(),
        Err(error) => {
            eprintln!("mochi: cannot read reminders: {error}");
            Book::default()
        }
    };
    if !sink.send(Event::Reminders(book.list.clone())) {
        return;
    }
    loop {
        let changed = match inbox.wait(None) {
            Wake::Stop => return,
            Wake::Timeout | Wake::Message(ServiceCommand::Refresh) => false,
            Wake::Message(ServiceCommand::ReminderAdd(text)) => {
                match when::parse(&text, mochi_windows::locale::now()) {
                    Some((at, text)) => {
                        book.add(at, &text);
                        true
                    }
                    None => {
                        eprintln!("mochi: no time found in reminder \"{text}\"");
                        continue;
                    }
                }
            }
            Wake::Message(ServiceCommand::ReminderRemove(id)) => {
                if !book.remove(id) {
                    continue;
                }
                true
            }
            // Other services' commands never come here.
            Wake::Message(_) => continue,
        };
        if changed
            && let Some(path) = &path
            && let Err(error) = save(path, &book)
        {
            eprintln!("mochi: cannot save reminders: {error}");
        }
        if !sink.send(Event::Reminders(book.list.clone())) {
            return;
        }
    }
}

/// Every reminder, soonest first, and the id the next one gets.
#[derive(Debug, Default, PartialEq)]
struct Book {
    list: Vec<Reminder>,
    next_id: u64,
}

impl Book {
    /// Reads the file's text; lines that are not `time<tab>text` are skipped.
    fn parse(text: &str) -> Self {
        let mut book = Self::default();
        for line in text.lines() {
            if let Some((at, text)) = line.split_once('\t')
                && let Some(at) = LocalTime::from_iso(at)
                && !text.trim().is_empty()
            {
                book.add(at, text);
            }
        }
        book
    }

    /// The file's text: one line per reminder; tabs and line breaks in the text become spaces.
    fn to_text(&self) -> String {
        self.list
            .iter()
            .map(|r| format!("{}\t{}\n", r.at.to_iso(), r.text.replace(['\t', '\r', '\n'], " ").trim()))
            .collect()
    }

    fn add(&mut self, at: LocalTime, text: &str) -> u64 {
        self.next_id += 1;
        let reminder = Reminder { id: self.next_id, at, text: text.trim().to_string() };
        let index = self.list.partition_point(|r| r.at.epoch_seconds() <= at.epoch_seconds());
        self.list.insert(index, reminder);
        self.next_id
    }

    /// False when there is no reminder with that id.
    fn remove(&mut self, id: u64) -> bool {
        let before = self.list.len();
        self.list.retain(|r| r.id != id);
        self.list.len() != before
    }
}

/// The reminders in `path`; none when the file does not exist yet.
fn load(path: &Path) -> io::Result<Book> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(Book::parse(&text)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Book::default()),
        Err(error) => Err(error),
    }
}

fn save(path: &Path, book: &Book) -> io::Result<()> {
    store::write_atomically(path, book.to_text().as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(iso: &str) -> LocalTime {
        LocalTime::from_iso(iso).unwrap()
    }

    #[test]
    fn keeps_reminders_soonest_first() {
        let mut book = Book::default();
        let later = book.add(at("2026-12-17T17:00"), "call Ana");
        let sooner = book.add(at("2026-12-16T09:00"), " buy bread ");
        let same = book.add(at("2026-12-17T17:00"), "second at five");
        let order: Vec<_> = book.list.iter().map(|r| (r.id, r.text.as_str())).collect();
        assert_eq!(order, [(sooner, "buy bread"), (later, "call Ana"), (same, "second at five")]);
        assert!(book.remove(later));
        assert!(!book.remove(later));
        assert_eq!(book.list.len(), 2);
        assert!(book.add(at("2026-12-18T08:00"), "x") > same, "ids are never reused");
    }

    #[test]
    fn reads_what_it_writes() {
        let dir = std::env::temp_dir().join(format!("mochi-reminders-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("reminders.txt");
        assert_eq!(load(&path).unwrap(), Book::default(), "no file yet means no reminders");

        let mut book = Book::default();
        book.add(at("2026-12-17T17:05"), "call\tAna\nback");
        book.add(at("2026-12-16T09:00"), "buy bread");
        save(&path, &book).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(text, "2026-12-16T09:00\tbuy bread\n2026-12-17T17:05\tcall Ana back\n");

        let loaded = load(&path).unwrap();
        let read: Vec<_> = loaded.list.iter().map(|r| (r.id, r.at.to_iso(), r.text.as_str())).collect();
        assert_eq!(
            read,
            [(1, "2026-12-16T09:00".into(), "buy bread"), (2, "2026-12-17T17:05".into(), "call Ana back")]
        );
        assert_eq!(loaded.next_id, 2);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn skips_broken_lines() {
        let book = Book::parse("garbage\n2026-13-01T00:00\tbad month\n2026-12-16T09:00\t \n2026-12-16T09:00\tok\r\n");
        assert_eq!(book.list.iter().map(|r| r.text.as_str()).collect::<Vec<_>>(), ["ok"]);
    }
}
