//! The Notes service: the notes in a folder, each a Markdown or text file of the user's.
//!
//! The folder is read at start, before every command that shows it and on `Refresh`; the thread sleeps in between.
//! A new note gets a free name, and a note removed goes to the Recycle Bin. What is typed in the Notes Bit is saved
//! once the typing pauses, before any other command and when the service stops; a file that has changed elsewhere
//! since is never written over.

mod book;

use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;

use mochi_core::events::{Event, ServiceCommand};
use mochi_windows::{recycle, shell};

use crate::store;
use crate::worker::{Inbox, Wake, Worker};
use crate::{Service, Sink};
use book::Book;

/// How long after the last key a note is saved.
const PAUSE: Duration = Duration::from_millis(500);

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
        // Typing changes nothing the Bit does not know, so it hears about it when it is saved.
        let command = loop {
            match inbox.wait(book.has_unsaved().then_some(PAUSE)) {
                Wake::Stop => {
                    book.save();
                    return;
                }
                Wake::Timeout => {
                    book.save();
                    break None;
                }
                Wake::Message(Letter::Removed(problem)) => {
                    book.save();
                    book.read();
                    book.failed(problem);
                    break None;
                }
                Wake::Message(Letter::Command(ServiceCommand::NoteWrite { id, text })) => book.write(id, text),
                Wake::Message(Letter::Command(command)) => {
                    book.save();
                    break Some(command);
                }
            }
        };
        let Some(command) = command else { continue };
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

#[cfg(test)]
mod tests {
    use std::sync::mpsc;

    use super::*;

    #[test]
    fn typing_is_saved_after_a_pause_and_when_the_service_stops() {
        let dir = std::env::temp_dir().join(format!("mochi-notes-typing-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("plan.md");
        std::fs::write(&file, "plan\n").unwrap();
        let (tx, rx) = mpsc::channel();
        let notes = start(dir.to_string_lossy().into_owned(), Sink::detached(tx));
        let heard = || match rx.recv_timeout(Duration::from_secs(5)) {
            Ok(Event::Notes(state)) => state,
            other => panic!("unexpected {other:?}"),
        };
        let id = heard().notes[0].id;
        notes.command(ServiceCommand::NoteShow(Some(id)));
        heard();
        let write = |text: &str| notes.command(ServiceCommand::NoteWrite { id, text: text.into() });
        write("pla");
        write("plan b");
        assert_eq!(heard().notes[0].text, "plan b", "one save for both");
        write("plan c");
        drop(notes);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "plan c\n");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
