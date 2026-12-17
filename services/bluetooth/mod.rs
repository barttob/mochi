//! The Bluetooth service: the radio and paired devices, switching the radio, and connecting or disconnecting devices.
//!
//! Windows reports radio and device changes on its own threads; those only post a note to this service's thread,
//! which reads the state once per burst of notes and sends `Event::Bluetooth` when something differs. A switch that
//! does not work (no public way, a refusal) opens Bluetooth settings instead, and the true state is sent again.

use mochi_core::events::{BluetoothState, Event, ServiceCommand};
use mochi_windows::bluetooth::BluetoothWatcher;
use mochi_windows::shell;

use crate::worker::{Inbox, Wake, Worker};
use crate::{Service, Sink};

/// Where a switch Mochi cannot flip is flipped by hand.
const SETTINGS: &str = "ms-settings:bluetooth";

pub(crate) enum Note {
    Command(ServiceCommand),
    Changed,
}

pub(crate) struct Bluetooth(Worker<Note>);

impl Service for Bluetooth {
    fn command(&self, command: ServiceCommand) {
        self.0.post(Note::Command(command));
    }
}

pub(crate) fn start(sink: Sink) -> Bluetooth {
    Bluetooth(Worker::spawn("mochi-bluetooth", move |inbox| run(&inbox, &sink)))
}

fn run(inbox: &Inbox<Note>, sink: &Sink) {
    let poster = inbox.poster();
    let Ok(mut watcher) = BluetoothWatcher::start(move || poster.post(Note::Changed)) else {
        // Windows' device enumeration is unavailable: report no Bluetooth once, then wait to be stopped.
        sink.send(Event::Bluetooth(BluetoothState::default()));
        while !matches!(inbox.wait(None), Wake::Stop) {}
        return;
    };
    let mut last: Option<BluetoothState> = None;
    loop {
        let current = watcher.state();
        if last.as_ref() != Some(&current) {
            if !sink.send(Event::Bluetooth(current.clone())) {
                return;
            }
            last = Some(current);
        }
        // Wait for the next note, then take every note already queued so a burst costs one read.
        let mut wake = inbox.wait(None);
        loop {
            match wake {
                Wake::Stop => return,
                Wake::Message(Note::Command(command)) => {
                    let worked = match command {
                        ServiceCommand::Refresh => Ok(()),
                        ServiceCommand::BluetoothPower(on) => watcher.set_radio(on),
                        ServiceCommand::BluetoothConnect(id) => watcher.connect(&id, true),
                        ServiceCommand::BluetoothDisconnect(id) => watcher.connect(&id, false),
                        // Other services' commands never come here.
                        _ => Ok(()),
                    };
                    if worked.is_err() {
                        // Nothing more to do when even Settings cannot open.
                        let _ = shell::open(SETTINGS);
                    }
                    // Sends the true state even if it looks unchanged, so a switch the Bit flipped ahead springs back.
                    last = None;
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
