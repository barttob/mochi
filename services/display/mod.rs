//! The Display service: screen brightness, night light, dark mode and projection, and setting them.
//!
//! A hidden window on this thread hears the built-in screen's brightness, screens coming and going, and a note from
//! the registry watch when night light or the theme changes. External screens report no brightness changes, so they
//! are read at start, when screens change and on `Refresh`. A switch Windows refuses opens its Settings page.

use std::cell::RefCell;
use std::rc::Rc;

use mochi_core::events::{DisplayState, Event, Projection, ScreenBrightness, ServiceCommand};
use mochi_core::geometry::Rect;
use mochi_windows::display::{self, ExternalScreens, SettingsWatch};
use mochi_windows::shell;
use mochi_windows::window::{Window, WindowEvent, WindowKind, WindowSpec};

use crate::worker::Looper;
use crate::{Service, Sink};

/// The timer that checks, a moment after a night light switch, whether Windows took it.
const NIGHT_LIGHT_CHECK: usize = 1;
const NIGHT_LIGHT_CHECK_MS: u32 = 1500;

pub(crate) struct Display(Looper);

impl Service for Display {
    fn command(&self, command: ServiceCommand) {
        self.0.command(command);
    }
}

pub(crate) fn start(sink: Sink) -> Display {
    Display(Looper::spawn("mochi-display", move |commands| {
        let state = Rc::new(RefCell::new(Screens::new(sink)));
        state.borrow_mut().send();
        let spec = WindowSpec { title: "Mochi display", kind: WindowKind::Hidden, rect: Rect::default() };
        let handler = state.clone();
        let window = Window::create(&spec, move |window, event| {
            let mut screens = handler.borrow_mut();
            match event {
                WindowEvent::Wake => {
                    for command in coalesce(commands.try_iter().collect()) {
                        screens.run(window, command);
                    }
                    // Also a note from the registry watch: night light or the theme may have changed.
                    screens.read_settings();
                }
                WindowEvent::Brightness(level) => screens.built_in_level = Some(level),
                WindowEvent::DisplayChanged => screens.read_screens(),
                WindowEvent::Timer(NIGHT_LIGHT_CHECK) => {
                    window.kill_timer(NIGHT_LIGHT_CHECK);
                    screens.check_night_light();
                }
                _ => return,
            }
            screens.send();
        })
        .ok()?;
        // Sent once right away on machines with a built-in screen, then on every change.
        let brightness = window.watch_brightness().ok();
        let waker = window.waker();
        let watch = SettingsWatch::start(move || waker.wake()).ok();
        // A change between the first read and the watch starting would otherwise be missed.
        state.borrow_mut().read_settings();
        state.borrow_mut().send();
        Some((window, (brightness, watch, state)))
    }))
}

/// What the service knows, and the last state it sent.
struct Screens {
    sink: Sink,
    external: ExternalScreens,
    /// The built-in screen's device name and name, while it is on.
    built_in: Option<(String, String)>,
    /// The built-in screen's brightness, once Windows has reported it.
    built_in_level: Option<u8>,
    night_light: Option<bool>,
    dark: bool,
    projection: Option<Projection>,
    /// The night light switch waiting for `NIGHT_LIGHT_CHECK`.
    night_light_wanted: Option<bool>,
    sent: Option<DisplayState>,
}

impl Screens {
    fn new(sink: Sink) -> Self {
        let mut screens = Self {
            sink,
            external: ExternalScreens::open(),
            built_in: display::built_in(),
            built_in_level: None,
            night_light: None,
            dark: false,
            projection: display::projection(),
            night_light_wanted: None,
            sent: None,
        };
        screens.read_settings();
        screens
    }

    fn read_settings(&mut self) {
        self.night_light = display::night_light();
        self.dark = display::dark();
    }

    /// Screens came, went or changed: find them again.
    fn read_screens(&mut self) {
        self.external.reopen();
        self.built_in = display::built_in();
        self.projection = display::projection();
    }

    fn run(&mut self, window: Window, command: ServiceCommand) {
        match command {
            ServiceCommand::Refresh => {
                self.external.read();
                self.built_in = display::built_in();
                self.projection = display::projection();
                self.sent = None;
            }
            ServiceCommand::SetBrightness(id, level) => {
                let done = if self.external.contains(&id) {
                    self.external.set(&id, level).is_ok()
                } else if self.built_in.as_ref().is_some_and(|(built_in, _)| *built_in == id) {
                    display::set_built_in_brightness(level).is_ok()
                } else {
                    // A screen that has just gone: nothing to set.
                    true
                };
                if !done {
                    let _ = shell::open("ms-settings:display");
                    self.external.read();
                }
            }
            ServiceCommand::NightLight(on) => {
                if display::set_night_light(on).is_ok() {
                    self.night_light_wanted = Some(on);
                    window.set_timer(NIGHT_LIGHT_CHECK, NIGHT_LIGHT_CHECK_MS);
                } else {
                    let _ = shell::open("ms-settings:nightlight");
                }
            }
            ServiceCommand::DarkMode(dark) => {
                if display::set_dark(dark).is_err() || display::dark() != dark {
                    let _ = shell::open("ms-settings:colors");
                }
            }
            ServiceCommand::SetProjection(mode) => {
                if display::set_projection(mode).is_err() {
                    let _ = shell::open("ms-settings:display");
                }
                self.projection = display::projection();
            }
            // Other services' commands never come here.
            _ => {}
        }
    }

    /// Night light was switched a moment ago: if Windows undid or ignored it, open its Settings page.
    fn check_night_light(&mut self) {
        self.read_settings();
        if let Some(wanted) = self.night_light_wanted.take()
            && self.night_light != Some(wanted)
        {
            let _ = shell::open("ms-settings:nightlight");
        }
    }

    fn state(&self) -> DisplayState {
        let built_in = self.built_in.as_ref().zip(self.built_in_level).map(|((id, name), level)| ScreenBrightness {
            id: id.clone(),
            name: name.clone(),
            internal: true,
            level,
        });
        DisplayState {
            screens: built_in.into_iter().chain(self.external.screens()).collect(),
            night_light: self.night_light,
            dark: self.dark,
            projection: self.projection,
        }
    }

    fn send(&mut self) {
        let now = self.state();
        if self.sent.as_ref() != Some(&now) {
            self.sink.send(Event::Display(now.clone()));
            self.sent = Some(now);
        }
    }
}

/// Keeps only the last of several brightness commands for the same screen in one batch: a dragged slider sends
/// many, and each DDC/CI write takes tens of milliseconds.
fn coalesce(mut commands: Vec<ServiceCommand>) -> Vec<ServiceCommand> {
    let mut index = 0;
    while index < commands.len() {
        let superseded = match &commands[index] {
            ServiceCommand::SetBrightness(id, _) => commands[index + 1..]
                .iter()
                .any(|later| matches!(later, ServiceCommand::SetBrightness(other, _) if other == id)),
            _ => false,
        };
        if superseded {
            commands.remove(index);
        } else {
            index += 1;
        }
    }
    commands
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_last_brightness_of_each_screen() {
        let set = |id: &str, level| ServiceCommand::SetBrightness(id.into(), level);
        let commands = vec![set("a", 10), set("b", 20), ServiceCommand::DarkMode(true), set("a", 30), set("a", 40)];
        assert_eq!(coalesce(commands), vec![set("b", 20), ServiceCommand::DarkMode(true), set("a", 40)]);
    }
}
