//! The Notes service: the notes in a folder, each a Markdown or text file of the user's.
//!
//! The folder is read at start, before every command that shows it and on `Refresh`; the thread sleeps in between.
//! Nothing is ever overwritten: a new note gets a free name, a line is added at the end of its file, and a note
//! removed goes to the Recycle Bin.

mod book;

use std::path::PathBuf;
use std::process::Command;

use mochi_core::events::{Event, ServiceCommand};
use mochi_windows::{recycle, shell};

use crate::store;
use crate::worker::{Inbox, Wake, Worker};
use crate::{Service, Sink};
use book::Book;

enum Letter {
    Command(ServiceCommand),
    /// Moving a note to the Recycle Bin has ended, with what went wrong.
    Removed(Option<String>),
}

pub(crate) struct Notes(Worker<Letter>);

impl Service for Notes {
    fn command(&self, command: ServiceCommand) {
        self.0.post(Letter::Command(command));
    }
}

/// `folder` is where the notes are; "" for Mochi's own in the state folder.
pub(crate) fn start(folder: String, sink: Sink) -> Notes {
    Notes(Worker::spawn("mochi-notes", move |inbox| run(folder, &inbox, &sink)))
}

fn run(folder: String, inbox: &Inbox<Letter>, sink: &Sink) {
    let mut book = if folder.is_empty() {
        match store::state_dir() {
            Ok(dir) => Book::new(dir.join("notes"), true),
            Err(error) => {
                eprintln!("mochi: no state folder for notes: {error}");
                return;
            }
        }
    } else {
        Book::new(PathBuf::from(folder), false)
    };
    book.read();
    loop {
        if !sink.send(Event::Notes(book.state())) {
            return;
        }
        let command = match inbox.wait(None) {
            Wake::Stop => return,
            Wake::Timeout => continue,
            Wake::Message(Letter::Removed(problem)) => {
                book.read();
                book.failed(problem);
                continue;
            }
            Wake::Message(Letter::Command(command)) => command,
        };
        match command {
            ServiceCommand::NoteNew(text) => book.add(&text),
            ServiceCommand::NoteAppend(line) => book.append(&line),
            ServiceCommand::NoteShow(id) => book.show(id),
            ServiceCommand::NoteEdit(id) => {
                if let Some(path) = book.path(id) {
                    edit(&path);
                }
            }
            ServiceCommand::NoteRemove(id) => {
                if let Some(path) = book.path(id) {
                    // Windows may ask first, where there is no Recycle Bin; this thread must stay free to stop.
                    let done = inbox.poster();
                    std::thread::spawn(move || {
                        let result = recycle::recycle(&path.to_string_lossy());
                        done.post(Letter::Removed(
                            result.err().map(|error| format!("Could not remove the note: {}", error.message())),
                        ));
                    });
                }
            }
            ServiceCommand::Refresh => book.read(),
            // Other services' commands never come here.
            _ => {}
        }
    }
}

/// Opens the note in the program for its kind of file; Notepad when there is none.
fn edit(path: &std::path::Path) {
    if shell::open(&path.to_string_lossy()).is_err()
        && let Err(error) = Command::new("notepad.exe").arg(path).spawn()
    {
        eprintln!("mochi: cannot open {}: {error}", path.display());
    }
}
