//! The Power service: power source, battery and battery saver, at start and whenever Windows reports a change.
//!
//! A hidden window on this service's thread receives the power broadcasts (and the wake-up notice, after which
//! the state is read again); idle, the thread sleeps in its message loop.

use mochi_core::events::{Event, ServiceCommand};
use mochi_core::geometry::Rect;
use mochi_windows::power;
use mochi_windows::window::{Window, WindowEvent, WindowKind, WindowSpec};

use crate::worker::Looper;
use crate::{Service, Sink};

pub(crate) struct Power(Looper);

impl Service for Power {
    fn command(&self, command: ServiceCommand) {
        self.0.command(command);
    }
}

pub(crate) fn start(sink: Sink) -> Power {
    Power(Looper::spawn("mochi-power", move |commands| {
        let mut sent = power::status();
        sink.send(Event::Power(sent));
        let spec = WindowSpec { title: "Mochi power", kind: WindowKind::Hidden, rect: Rect::default() };
        let window = Window::create(&spec, move |_, event| {
            let always = match event {
                WindowEvent::PowerStatusChanged | WindowEvent::TimeChanged => false,
                WindowEvent::Wake => {
                    if !commands.try_iter().fold(false, |refresh, c| refresh | (c == ServiceCommand::Refresh)) {
                        return;
                    }
                    true
                }
                _ => return,
            };
            let now = power::status();
            if always || now != sent {
                sink.send(Event::Power(now));
                sent = now;
            }
        })
        .ok()?;
        Some((window, ()))
    }))
}
