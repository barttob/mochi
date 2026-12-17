//! The Audio service: the output and input devices and their defaults, their volumes, the apps playing sound, and
//! changing any of them.
//!
//! Windows reports changes on its own audio threads; those only post a note to this service's thread, which reads
//! everything once per burst of notes and sends `Event::Audio` when something differs. Changes run on this thread
//! too. Idle, the thread sleeps until a note or command arrives.

use mochi_core::events::{AudioState, Event, ServiceCommand};
use mochi_windows::audio::AudioWatcher;
use mochi_windows::mixer::Mixer;
use mochi_windows::shell;
use mochi_windows::volume::{Flow, VolumeWatcher};

use crate::worker::{Inbox, Wake, Worker};
use crate::{Service, Sink};

/// The settings page for a device volume that cannot be changed here.
const SOUND_PAGE: &str = "ms-settings:sound";
/// The settings page for an app volume that cannot be changed here.
const APPS_PAGE: &str = "ms-settings:apps-volume";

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

/// Everything the service follows; the volume and app parts are missing on systems that lack them.
struct Watchers {
    devices: AudioWatcher,
    output: Option<VolumeWatcher>,
    input: Option<VolumeWatcher>,
    mixer: Option<Mixer>,
}

impl Watchers {
    fn start(inbox: &Inbox<Note>) -> Option<Self> {
        let on_change = || {
            let poster = inbox.poster();
            move || poster.post(Note::Changed)
        };
        let devices = AudioWatcher::start(on_change()).ok()?;
        Some(Self {
            devices,
            output: VolumeWatcher::start(Flow::Output, on_change()).ok(),
            input: VolumeWatcher::start(Flow::Input, on_change()).ok(),
            mixer: Mixer::start(on_change()).ok(),
        })
    }

    /// A failed read (the audio service restarting) reports nothing for that part; its return brings a fresh read.
    fn state(&mut self) -> AudioState {
        let mut state = self.devices.state().unwrap_or_default();
        state.output = self.output.as_mut().and_then(|watcher| watcher.level().ok());
        state.input = self.input.as_mut().and_then(|watcher| watcher.level().ok());
        state.apps =
            self.mixer.as_mut().and_then(|mixer| mixer.apps(state.default.as_deref()).ok()).unwrap_or_default();
        state
    }

    /// Runs a command; false when Windows refused it, so the true state must be sent again.
    fn run(&mut self, command: ServiceCommand) -> bool {
        // Unknown ids (a device or app that just went) change nothing and open nothing; the next read shows why.
        let (result, page) = match command {
            ServiceCommand::SetOutput(id) => (self.devices.set_default(&id), SOUND_PAGE),
            ServiceCommand::SetInput(id) => (self.devices.set_default_input(&id), SOUND_PAGE),
            ServiceCommand::SetVolume { input, level } => {
                (self.volume(input).map_or(Ok(false), |watcher| watcher.set_level(level).map(|()| true)), SOUND_PAGE)
            }
            ServiceCommand::SetMute { input, muted } => {
                let set = |watcher: &mut VolumeWatcher| match muted {
                    Some(muted) => watcher.set_mute(muted),
                    None => watcher.toggle_mute(),
                };
                (self.volume(input).map_or(Ok(false), |watcher| set(watcher).map(|()| true)), SOUND_PAGE)
            }
            ServiceCommand::SetAppVolume(id, level) => {
                (self.mixer.as_ref().map_or(Ok(false), |mixer| mixer.set_volume(&id, level)), APPS_PAGE)
            }
            ServiceCommand::SetAppMute(id, muted) => {
                (self.mixer.as_ref().map_or(Ok(false), |mixer| mixer.set_mute(&id, muted)), APPS_PAGE)
            }
            // Refresh is handled by the loop; other services' commands never come here.
            _ => return true,
        };
        if result.is_err() {
            // Windows' own page can do what this could not.
            let _ = shell::open(page);
        }
        result.is_ok()
    }

    fn volume(&mut self, input: bool) -> Option<&mut VolumeWatcher> {
        if input { self.input.as_mut() } else { self.output.as_mut() }
    }
}

fn run(inbox: &Inbox<Note>, sink: &Sink) {
    let Some(mut watchers) = Watchers::start(inbox) else {
        // No audio on this system: say so once, then wait to be stopped.
        sink.send(Event::Audio(AudioState::default()));
        while !matches!(inbox.wait(None), Wake::Stop) {}
        return;
    };
    let mut last: Option<AudioState> = None;
    loop {
        let current = watchers.state();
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
                Wake::Message(Note::Command(command)) => {
                    // A refused change leaves the Bit showing what it asked for; send the true state again.
                    if !watchers.run(command) {
                        last = None;
                    }
                }
                Wake::Message(Note::Changed) | Wake::Timeout => {}
            }
            match inbox.try_next() {
                Some(next) => wake = next,
                None => break,
            }
        }
    }
}
