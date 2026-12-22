//! The Desktops service: the virtual desktops, for the Desktops Bit. It sleeps until Explorer changes its values.

use mochi_core::events::{Event, ServiceCommand};
use mochi_windows::desktops;

use crate::worker::{Inbox, Wake, Worker};
use crate::{Service, Sink};

pub(crate) struct Desktops(Worker<()>);

impl Service for Desktops {
    fn command(&self, command: ServiceCommand) {
        if command == ServiceCommand::Refresh {
            self.0.post(());
        }
    }
}

pub(crate) fn start(sink: Sink) -> Desktops {
    Desktops(Worker::spawn("mochi-desktops", move |inbox| run(&sink, &inbox)))
}

fn run(sink: &Sink, inbox: &Inbox<()>) {
    let changed = inbox.poster();
    let _watch = desktops::watch(move || changed.post(()))
        .map_err(|error| eprintln!("mochi: cannot follow virtual desktops: {error}"));
    let mut sent = None;
    loop {
        let now = desktops::read();
        if sent.as_ref() != Some(&now) {
            sink.send(Event::Desktops(now.clone()));
            sent = Some(now);
        }
        match inbox.wait(None) {
            Wake::Stop => return,
            Wake::Timeout | Wake::Message(()) => {}
        }
    }
}
