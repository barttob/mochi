//! The Puff service: news for Puff's pop-ups when the volume, microphone, brightness, Caps Lock, battery or devices change.
//!
//! One thread with a hidden window starts watchers only for the kinds shown, reads each one's state at start
//! (never news), and sends `Event::Puff` for later changes. Watcher and keyboard-hook callbacks run on other
//! threads; they only leave a note and wake the window, and this thread does every read and volume step. With
//! `volume_keys` the hook keeps the volume keys from Windows, so its own pop-up stays hidden, and the volume
//! changes here instead. With device news, a Bluetooth service of its own reports the batteries of headphones.

mod news;

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::Instant;

use mochi_core::events::{Event, PuffKind, PuffNews, ServiceCommand};
use mochi_core::geometry::Rect;
use mochi_core::keys::{KeyPolicy, Shortcut};
use mochi_windows::audio::AudioWatcher;
use mochi_windows::keyboard::{HookEvent, KeyboardHook};
use mochi_windows::volume::{Flow, VolumeWatcher};
use mochi_windows::window::{BrightnessWatch, Waker, Window, WindowEvent, WindowKind, WindowSpec};
use mochi_windows::{power, system};

use self::news::{BatteryNews, BrightnessNews, CapsNews, DriveNews, HeadphoneBattery, MicNews, OutputNews, VolumeNews};
use crate::bluetooth::{self, Bluetooth};
use crate::worker::Looper;
use crate::{Service, Sink};

/// The one-shot timer that reads Caps Lock after a press has reached Windows.
const CAPS_TIMER: usize = 1;
const CAPS_DELAY_MS: u32 = 50;

pub(crate) struct Puff(Looper);

impl Service for Puff {
    fn command(&self, command: ServiceCommand) {
        self.0.command(command);
    }
}

/// What another thread left for this one.
enum Note {
    Speakers,
    Microphone,
    Outputs,
    Key(Shortcut),
}

/// Posts notes from callbacks on other threads and wakes the window.
#[derive(Clone)]
struct Notes(Sender<Note>, Waker);

impl Notes {
    fn post(&self, note: Note) {
        if self.0.send(note).is_ok() {
            self.1.wake();
        }
    }
}

/// Everything the thread watches, each part only when its kind is shown.
struct Watch {
    sink: Sink,
    window: Window,
    notes: Receiver<Note>,
    /// First, so no key arrives while the rest is dropped.
    _hook: Option<KeyboardHook>,
    /// Kept for the volume keys even when volume news is not shown.
    speakers: Option<VolumeWatcher>,
    volume: Option<VolumeNews>,
    microphone: Option<(VolumeWatcher, MicNews)>,
    outputs: Option<(AudioWatcher, OutputNews)>,
    /// The headphones' batteries, and the service that reads them, which reports here instead of to the Bits.
    headphones: Option<(Bluetooth, Receiver<Event>, HeadphoneBattery)>,
    drives: Option<DriveNews>,
    brightness: Option<(BrightnessWatch, BrightnessNews)>,
    caps: Option<CapsNews>,
    battery: Option<BatteryNews>,
}

impl Watch {
    fn start(kinds: &[PuffKind], volume_keys: bool, sink: Sink, window: Window) -> Self {
        let shown = |kind| kinds.contains(&kind);
        let (tx, notes) = mpsc::channel();
        let poster = Notes(tx, window.waker());
        let on = |note: fn() -> Note| {
            let poster = poster.clone();
            move || poster.post(note())
        };

        let mut speakers = None;
        let mut volume = None;
        if shown(PuffKind::Volume) || volume_keys {
            // Without volume news the watcher only steps the volume, so its notices are not needed.
            let notices = shown(PuffKind::Volume);
            let notify = on(|| Note::Speakers);
            if let Ok(mut watcher) = VolumeWatcher::start(Flow::Output, move || {
                if notices {
                    notify();
                }
            }) {
                if notices {
                    volume = Some(VolumeNews::new(watcher.volume().ok().as_ref()));
                }
                speakers = Some(watcher);
            }
        }
        let microphone = shown(PuffKind::Microphone)
            .then(|| VolumeWatcher::start(Flow::Input, on(|| Note::Microphone)).ok())
            .flatten()
            .map(|mut watcher| {
                let start = watcher.volume().ok();
                (watcher, MicNews::new(start.as_ref()))
            });
        let devices = shown(PuffKind::Devices);
        let outputs = devices.then(|| AudioWatcher::start(on(|| Note::Outputs)).ok()).flatten().map(|watcher| {
            let start = watcher.state().ok();
            (watcher, OutputNews::new(start))
        });
        let headphones = outputs.is_some().then(|| {
            let (tx, states) = mpsc::channel();
            (bluetooth::start(Sink::new(tx, window.waker())), states, HeadphoneBattery::default())
        });
        let drives = devices.then(DriveNews::default);
        let brightness = shown(PuffKind::Brightness)
            .then(|| window.watch_brightness().ok())
            .flatten()
            .map(|watch| (watch, BrightnessNews::default()));
        let caps = shown(PuffKind::CapsLock).then(|| CapsNews::new(system::caps_lock_on()));
        // Machines without a battery have no battery news to give.
        let battery = shown(PuffKind::Battery)
            .then(power::status)
            .filter(|state| state.battery_percent.is_some())
            .map(BatteryNews::new);

        // Taking the volume keys without a way to change the volume would leave them dead.
        let take_volume = volume_keys && speakers.is_some();
        let hook = (take_volume || caps.is_some())
            .then(|| {
                let policy = KeyPolicy { take_volume, watch_caps_lock: caps.is_some(), ..Default::default() };
                let poster = poster.clone();
                KeyboardHook::start(policy, move |event| {
                    if let HookEvent::Shortcut(
                        key @ (Shortcut::VolumeUp | Shortcut::VolumeDown | Shortcut::VolumeMute | Shortcut::CapsLock),
                    ) = event
                    {
                        poster.post(Note::Key(key));
                    }
                })
                .ok()
            })
            .flatten();

        Self {
            sink,
            window,
            notes,
            _hook: hook,
            speakers,
            volume,
            microphone,
            outputs,
            headphones,
            drives,
            brightness,
            caps,
            battery,
        }
    }

    fn send(&self, news: Option<PuffNews>) {
        if let Some(news) = news {
            self.sink.send(Event::Puff(news));
        }
    }

    fn event(&mut self, event: WindowEvent) {
        match event {
            WindowEvent::Wake => self.read_notes(),
            WindowEvent::Timer(CAPS_TIMER) => {
                self.window.kill_timer(CAPS_TIMER);
                let news = self.caps.as_mut().and_then(|caps| caps.update(system::caps_lock_on()));
                self.send(news);
            }
            WindowEvent::PowerStatusChanged => {
                let news = self.battery.as_mut().and_then(|battery| battery.update(power::status()));
                self.send(news);
            }
            WindowEvent::Drives { arrived, letters } => {
                let Some(drives) = &mut self.drives else { return };
                for news in drives.update(arrived, letters, system::drive_name) {
                    self.sink.send(Event::Puff(news));
                }
            }
            WindowEvent::Brightness(percent) => {
                let news = self.brightness.as_mut().and_then(|(_, brightness)| brightness.update(percent));
                self.send(news);
            }
            _ => {}
        }
    }

    /// Handles keys in order, then reads each watcher once however many notices came.
    fn read_notes(&mut self) {
        let (mut speakers, mut microphone, mut outputs) = (false, false, false);
        while let Ok(note) = self.notes.try_recv() {
            match note {
                Note::Speakers => speakers = true,
                Note::Microphone => microphone = true,
                Note::Outputs => outputs = true,
                Note::Key(Shortcut::CapsLock) => self.window.set_timer(CAPS_TIMER, CAPS_DELAY_MS),
                Note::Key(key) => self.volume_key(key),
            }
        }
        if speakers {
            self.read_speakers(false);
        }
        if microphone && let Some((watcher, mic)) = &mut self.microphone {
            let news = watcher.volume().ok().and_then(|now| mic.update(&now));
            self.send(news);
        }
        self.read_batteries();
        if outputs && let Some((watcher, devices)) = &mut self.outputs {
            // A failed read (the audio service restarting) is not every device leaving.
            let Ok(state) = watcher.state() else { return };
            for mut news in devices.update(state) {
                if let Some((_, _, batteries)) = &mut self.headphones {
                    news = batteries.add(news, Instant::now());
                }
                self.sink.send(Event::Puff(news));
            }
        }
    }

    fn read_batteries(&mut self) {
        let Some((_, states, batteries)) = &mut self.headphones else { return };
        while let Ok(event) = states.try_recv() {
            if let Event::Bluetooth(state) = event
                && let Some(news) = batteries.update(state, Instant::now())
            {
                self.sink.send(Event::Puff(news));
            }
        }
    }

    /// Changes the volume as Windows would, then shows it even when it could not move.
    fn volume_key(&mut self, key: Shortcut) {
        let Some(watcher) = &mut self.speakers else { return };
        // A failed change is shown as the volume that stayed.
        let _ = match key {
            Shortcut::VolumeMute => watcher.toggle_mute(),
            _ => watcher.step(key == Shortcut::VolumeUp),
        };
        self.read_speakers(true);
    }

    fn read_speakers(&mut self, key: bool) {
        let (Some(watcher), Some(volume)) = (&mut self.speakers, &mut self.volume) else { return };
        let news = watcher.volume().ok().and_then(|now| volume.update(&now, key));
        self.send(news);
    }
}

pub(crate) fn start(kinds: &[PuffKind], volume_keys: bool, sink: Sink) -> Puff {
    let kinds = kinds.to_vec();
    Puff(Looper::spawn("mochi-puff", move |commands| {
        let watch: Rc<RefCell<Option<Watch>>> = Rc::default();
        let handler = watch.clone();
        let spec = WindowSpec { title: "Mochi puff", kind: WindowKind::Hidden, rect: Rect::default() };
        let window = Window::create(&spec, move |_, event| {
            if event == WindowEvent::Wake {
                // Puff takes no commands, not even `Refresh`: it sends news, not state.
                commands.try_iter().for_each(drop);
            }
            if let Ok(mut watch) = handler.try_borrow_mut()
                && let Some(watch) = watch.as_mut()
            {
                watch.event(event);
            }
        })
        .ok()?;
        let started = Watch::start(&kinds, volume_keys, sink, window);
        *watch.borrow_mut() = Some(started);
        Some((window, Stop(watch)))
    }))
}

/// Ends the watchers and the hook on the service's thread when the loop ends, before the window goes.
struct Stop(Rc<RefCell<Option<Watch>>>);

impl Drop for Stop {
    fn drop(&mut self) {
        let watch = self.0.borrow_mut().take();
        drop(watch);
    }
}
