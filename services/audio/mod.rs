//! The Audio service: the audio output devices and the default one, and choosing another default.
//!
//! Windows reports device changes on its own audio threads; those only post a note to this service's thread, which
//! reads the devices once per burst of notes and sends `Event::Audio` when something differs. Choosing a device runs
//! on this thread too. Idle, the thread sleeps until a note or command arrives.

use mochi_core::events::{AudioState, Event, ServiceCommand};
use mochi_windows::audio::AudioWatcher;

use crate::worker::{Inbox, Wake, Worker};
use crate::{Service, Sink};

pub(crate) enum Note {
    Command(ServiceCommand),
    Changed,
}

pub(crate) struct Audio(Worker<Note>);

impl Service for Audio {
    fn command(&self, command: ServiceCommand) {
        self.0.post(Note::Command(command));
    }
}

pub(crate) fn start(sink: Sink) -> Audio {
    Audio(Worker::spawn("mochi-audio", move |inbox| run(&inbox, &sink)))
}

fn run(inbox: &Inbox<Note>, sink: &Sink) {
    let poster = inbox.poster();
    let Ok(watcher) = AudioWatcher::start(move || poster.post(Note::Changed)) else {
        // No audio on this system: say so once, then wait to be stopped.
        sink.send(Event::Audio(AudioState::default()));
        while !matches!(inbox.wait(None), Wake::Stop) {}
        return;
    };
    let mut last: Option<AudioState> = None;
    loop {
        // A failed read (the audio service restarting) reports no devices; its return brings a fresh read.
        let current = watcher.state().unwrap_or_default();
        if last.as_ref() != Some(&current) {
            if !sink.send(Event::Audio(current.clone())) {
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
                // A refused choice changes nothing, and the Bit keeps showing the true default.
                Wake::Message(Note::Command(ServiceCommand::SetOutput(id))) => {
                    let _ = watcher.set_default(&id);
                }
                // Other services' commands never come here.
                Wake::Message(Note::Command(_) | Note::Changed) | Wake::Timeout => {}
            }
            match inbox.try_next() {
                Some(next) => wake = next,
                None => break,
            }
        }
    }
}
