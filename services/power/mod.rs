//! The Power service: power source, battery, battery saver and power mode, at start and whenever Windows reports
//! a change; it also switches the power mode and keeps the PC awake on request.
//!
//! A hidden window on this service's thread receives the power broadcasts (and the wake-up notice, after which
//! the state is read again) and wakes when the effective power mode changes; idle, the thread sleeps in its
//! message loop. Keep awake is an execution state of this thread, so it ends when the service stops.

use mochi_core::events::{Event, PowerState, ServiceCommand};
use mochi_core::geometry::Rect;
use mochi_windows::window::{Window, WindowEvent, WindowKind, WindowSpec};
use mochi_windows::{power, shell};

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
        let mut sent = read(false);
        sink.send(Event::Power(sent));
        let mut awake: Option<power::KeepAwake> = None;
        let spec = WindowSpec { title: "Mochi power", kind: WindowKind::Hidden, rect: Rect::default() };
        let window = Window::create(&spec, move |_, event| {
            let mut always = false;
            match event {
                WindowEvent::PowerStatusChanged | WindowEvent::TimeChanged => {}
                // Commands, or a power mode change from the watch.
                WindowEvent::Wake => {
                    for command in commands.try_iter() {
                        match command {
                            ServiceCommand::Refresh => always = true,
                            ServiceCommand::SetPowerMode(mode) => {
                                if power::set_mode(mode).is_err() {
                                    let _ = shell::open("ms-settings:powersleep");
                                }
                            }
                            ServiceCommand::KeepAwake(true) if awake.is_none() => awake = power::KeepAwake::new().ok(),
                            ServiceCommand::KeepAwake(false) => awake = None,
                            _ => {}
                        }
                    }
                }
                _ => return,
            }
            let now = read(awake.is_some());
            if always || now != sent {
                sink.send(Event::Power(now));
                sent = now;
            }
        })
        .ok()?;
        // Without the watch, a power mode changed elsewhere shows at the next broadcast or refresh.
        let watch = power::ModeWatch::new(window.waker()).ok();
        Some((window, watch))
    }))
}

fn read(keep_awake: bool) -> PowerState {
    PowerState { mode: power::mode(), keep_awake, ..power::status() }
}
