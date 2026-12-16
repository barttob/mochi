//! The Media service: what the current media session plays, and its play, pause, next, previous and seek.
//!
//! Windows reports changes on thread-pool threads; those only post a note to this service's thread, which reads
//! the session once per burst of notes and sends `Event::Media` when something differs. Commands run on this
//! thread too. Idle, the thread sleeps until a note or command arrives.

use mochi_core::events::{Event, MediaState, ServiceCommand};
use mochi_windows::media::MediaWatcher;

use crate::worker::{Inbox, Wake, Worker};
use crate::{Service, Sink};

pub(crate) enum Note {
    Command(ServiceCommand),
    Changed,
}

pub(crate) struct Media(Worker<Note>);

impl Service for Media {
    fn command(&self, command: ServiceCommand) {
        self.0.post(Note::Command(command));
    }
}

pub(crate) fn start(sink: Sink) -> Media {
    Media(Worker::spawn("mochi-media", move |inbox| run(&inbox, &sink)))
}

fn run(inbox: &Inbox<Note>, sink: &Sink) {
    let poster = inbox.poster();
    let watcher = MediaWatcher::start(move || poster.post(Note::Changed));
    let Ok(mut watcher) = watcher else {
        // No media sessions on this system: say so once, then wait to be stopped.
        sink.send(Event::Media(None));
        while !matches!(inbox.wait(None), Wake::Stop) {}
        return;
    };
    let mut last: Option<Option<MediaState>> = None;
    loop {
        let current = watcher.current();
        if last.as_ref() != Some(&current) {
            if !sink.send(Event::Media(current.clone())) {
                return;
            }
            last = Some(current);
        }
        // Wait for the next note, then take every note already queued so a burst costs one read.
        let mut wake = inbox.wait(None);
        loop {
            match wake {
                Wake::Stop => return,
                Wake::Message(Note::Command(ServiceCommand::Refresh)) => last = None,
                Wake::Message(Note::Command(command)) => obey(&mut watcher, command),
                Wake::Message(Note::Changed) | Wake::Timeout => {}
            }
            match inbox.try_next() {
                Some(next) => wake = next,
                None => break,
            }
        }
    }
}

fn obey(watcher: &mut MediaWatcher, command: ServiceCommand) {
    // A refused request changes nothing, and the Bit keeps showing what is true.
    let _ = match command {
        ServiceCommand::MediaPlayPause => watcher.play_pause(),
        ServiceCommand::MediaNext => watcher.skip_next(),
        ServiceCommand::MediaPrevious => watcher.skip_previous(),
        ServiceCommand::MediaSeek(fraction) => watcher.seek(fraction),
        // Refresh is handled by the caller; other services' commands never come here.
        _ => Ok(()),
    };
}
