//! The Foreground service: the app window in front, for the Window Bit.
//!
//! WinEvent hooks on this service's thread report a new front window, and the front window's title, maximised
//! state, closing or minimising; idle, the thread sleeps in its message loop. `ServiceCommand::Refresh` reads the
//! window again, e.g. after `window.pin` changed whether it stays on top.

use std::cell::RefCell;
use std::rc::Rc;

use mochi_core::events::{Event, ServiceCommand, WindowSummary};
use mochi_core::geometry::Rect;
use mochi_windows::toplevel::{self, ForegroundTracker, WindowId};
use mochi_windows::window::{Window, WindowEvent, WindowKind, WindowSpec};

use crate::worker::Looper;
use crate::{Service, Sink};

pub(crate) struct Foreground(Looper);

impl Service for Foreground {
    fn command(&self, command: ServiceCommand) {
        self.0.command(command);
    }
}

/// The window being shown and what was last sent about it.
struct Shown {
    sink: Sink,
    window: Option<WindowId>,
    sent: Option<Option<WindowSummary>>,
}

impl Shown {
    fn update(&mut self, window: Option<WindowId>, always: bool) {
        self.window = window;
        let summary = window.map(toplevel::summary);
        if always || self.sent.as_ref() != Some(&summary) {
            self.sink.send(Event::Foreground(summary.clone()));
            self.sent = Some(summary);
        }
    }
}

pub(crate) fn start(sink: Sink) -> Foreground {
    Foreground(Looper::spawn("mochi-foreground", move |commands| {
        let shown = Rc::new(RefCell::new(Shown { sink, window: None, sent: None }));
        let on_wake = shown.clone();
        let spec = WindowSpec { title: "Mochi foreground", kind: WindowKind::Hidden, rect: Rect::default() };
        let window = Window::create(&spec, move |_, event| {
            if event != WindowEvent::Wake {
                return;
            }
            let refresh = commands.try_iter().fold(false, |refresh, c| refresh | (c == ServiceCommand::Refresh));
            // Reading a summary waits on other apps, so a busy `shown` means a report is already under way.
            if refresh && let Ok(mut shown) = on_wake.try_borrow_mut() {
                let window = shown.window;
                shown.update(window, true);
            }
        })
        .ok()?;
        let tracker = ForegroundTracker::start(move |window| {
            if let Ok(mut shown) = shown.try_borrow_mut() {
                shown.update(window, false);
            }
        });
        Some((window, tracker))
    }))
}
