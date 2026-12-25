//! The Layouts service: the keyboard layouts and the one in use, for the Keyboard Bit.
//!
//! Windows tells only the window being typed in that its layout changed, so this looks every `EVERY`; a look asks two
//! questions and draws nothing (decision 0039).

use std::time::Duration;

use mochi_core::events::{Event, ServiceCommand};
use mochi_core::layouts::Layouts as State;
use mochi_windows::layouts;

use crate::worker::{Inbox, Wake, Worker};
use crate::{Service, Sink};

const EVERY: Duration = Duration::from_millis(300);
/// The window in front switches in its own time after being asked.
const SWITCHING: Duration = Duration::from_millis(40);

pub(crate) struct Layouts(Worker<()>);

impl Service for Layouts {
    fn command(&self, command: ServiceCommand) {
        if command == ServiceCommand::Refresh {
            self.0.post(());
        }
    }
}

pub(crate) fn start(sink: Sink) -> Layouts {
    Layouts(Worker::spawn("mochi-layouts", move |inbox| run(&sink, &inbox)))
}

fn run(sink: &Sink, inbox: &Inbox<()>) {
    let mut state = State::default();
    let mut ids = Vec::new();
    let mut sent = None;
    loop {
        let now = layouts::list();
        if now != ids {
            state.list = layouts::describe(&now);
            ids = now;
        }
        // Between two windows nobody is typed in: the last one's still stands.
        state.current = layouts::current().unwrap_or(state.current);
        if sent.as_ref() != Some(&state) {
            if !sink.send(Event::Layouts(state.clone())) {
                return;
            }
            sent = Some(state.clone());
        }
        match inbox.wait(Some(EVERY)) {
            Wake::Stop => return,
            Wake::Timeout => {}
            Wake::Message(()) => {
                if let Wake::Stop = inbox.wait(Some(SWITCHING)) {
                    return;
                }
            }
        }
    }
}
