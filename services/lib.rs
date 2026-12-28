//! Mochi services: each runs on a thread of its own, reports through `Event`s, and runs only while a Bit needs it.
//!
//! The interface thread owns `Services` and calls `reconcile` with every `Need` of the Bits on screen; services
//! that are no longer needed stop, new ones start and immediately send their current state.
//!
//! Two helpers run for the shell as a whole rather than for Bits: `watch_config` (mochi.toml) and `serve_commands`
//! (Poke's pipe, with `ask` as its client).

mod ai;
mod apps;
mod audio;
mod bluetooth;
mod r#box;
mod captures;
mod clipboard;
mod clock;
mod commands;
mod config;
pub mod copies;
mod desktops;
mod display;
mod flip;
mod foreground;
mod layouts;
mod media;
mod mirror;
pub mod mods;
mod network;
mod notes;
mod output;
mod pings;
mod pocket;
mod pop;
mod power;
mod puff;
mod reminders;
mod snap;
mod spread;
pub mod store;
mod system;
mod tasks;
mod thumbs;
mod tiles;
mod todos;
mod tray;
mod wallpapers;
mod windows;
mod worker;
mod zones;

use std::collections::{HashMap, HashSet};
use std::sync::mpsc::Sender;

use mochi_core::events::{Event, Need, ServiceCommand, SystemDetail};
use mochi_core::mods::Input;
use mochi_windows::window::Waker;

pub use ai::{claude_status, remove_claude_status_line};
pub use commands::{CommandServer, ask, serve_commands};
pub use config::{ConfigWatch, watch_config};

/// Hands events to the interface thread and wakes it. Cheap to clone; one per service thread.
#[derive(Clone)]
pub struct Sink {
    tx: Sender<Event>,
    /// None only in tests, where the receiving thread waits on the channel itself.
    waker: Option<Waker>,
}

impl Sink {
    pub fn new(tx: Sender<Event>, waker: Waker) -> Self {
        Self { tx, waker: Some(waker) }
    }

    /// A sink without a window to wake, for tests that read the channel directly.
    #[cfg(test)]
    pub(crate) fn detached(tx: Sender<Event>) -> Self {
        Self { tx, waker: None }
    }

    /// Returns false once the interface thread has gone, which is a service's cue to stop.
    pub fn send(&self, event: Event) -> bool {
        let sent = self.tx.send(event).is_ok();
        if sent && let Some(waker) = &self.waker {
            waker.wake();
        }
        sent
    }
}

/// A running service. Dropping it stops the service and joins its thread.
pub trait Service {
    /// Handles a request; services that take none ignore it.
    fn command(&self, command: ServiceCommand);
}

/// The services running for the Bits on screen.
pub struct Services {
    sink: Sink,
    running: HashMap<Need, Box<dyn Service>>,
    /// Bits with a Mod whose open look shows.
    open: HashSet<String>,
    /// The costly system readings that show.
    detail: SystemDetail,
}

impl Services {
    pub fn new(sink: Sink) -> Self {
        Self { sink, running: HashMap::new(), open: HashSet::new(), detail: SystemDetail::default() }
    }

    /// Starts every needed service that is not running and stops every running one that is not needed.
    pub fn reconcile(&mut self, needs: impl IntoIterator<Item = Need>) {
        let mut wanted: HashSet<Need> = needs.into_iter().collect();
        let mut open = HashSet::new();
        let mut detail = SystemDetail::default();
        wanted.retain(|need| match need {
            Need::ModOpen { bit } => {
                open.insert(bit.clone());
                false
            }
            Need::SystemDetail(shown) => {
                detail = detail.or(*shown);
                false
            }
            _ => true,
        });
        self.running.retain(|need, _| wanted.contains(need));
        for need in wanted {
            if !self.running.contains_key(&need) {
                let service = start(&need, self.sink.clone());
                if matches!(need, Need::System { .. }) {
                    service.command(ServiceCommand::SystemDetail(detail));
                }
                self.running.insert(need, service);
            }
        }
        if detail != self.detail {
            self.detail = detail;
            for (_, service) in self.running.iter().filter(|(need, _)| matches!(need, Need::System { .. })) {
                service.command(ServiceCommand::SystemDetail(detail));
            }
        }
        for (need, service) in &self.running {
            if let Need::Mod { bit, .. } = need
                && open.contains(bit) != self.open.contains(bit)
            {
                service.command(ServiceCommand::Mod(Input::Opened(open.contains(bit))));
            }
        }
        self.open = open;
    }

    /// Sends a request to the service for `need`; false when it is not running.
    pub fn command(&self, need: &Need, command: ServiceCommand) -> bool {
        self.running.get(need).map(|s| s.command(command)).is_some()
    }

    pub fn running(&self) -> impl Iterator<Item = &Need> {
        self.running.keys()
    }
}

/// Stands in for a need without a service of its own.
struct Nothing;

impl Service for Nothing {
    fn command(&self, _: ServiceCommand) {}
}

fn start(need: &Need, sink: Sink) -> Box<dyn Service> {
    match need {
        Need::Clock { seconds } => Box::new(clock::start(*seconds, sink)),
        Need::Foreground => Box::new(foreground::start(sink)),
        Need::Media => Box::new(media::start(sink)),
        Need::Audio => Box::new(audio::start(sink)),
        Need::Clipboard { keep, secrets, save } => Box::new(clipboard::start(*keep, *secrets, *save, sink)),
        Need::System { every_ms } => Box::new(system::start(*every_ms, sink)),
        Need::Ai => Box::new(ai::start(sink)),
        Need::Power => Box::new(power::start(sink)),
        Need::Reminders => Box::new(reminders::start(sink)),
        Need::Todos => Box::new(todos::start(sink)),
        Need::Notes { folder } => Box::new(notes::start(folder.clone(), sink)),
        Need::Captures { folder, copy } => Box::new(captures::start(folder.clone(), *copy, sink)),
        Need::Wallpapers { folder, every_s, shuffle } => {
            Box::new(wallpapers::start(folder.clone(), *every_s, *shuffle, sink))
        }
        Need::Mirror { camera, flip } => Box::new(mirror::start(camera.clone(), *flip, sink)),
        Need::Zones(zones) => Box::new(zones::start(zones.clone(), sink)),
        Need::Pocket => Box::new(pocket::start(sink)),
        Need::Puff { kinds, volume_keys } => Box::new(puff::start(kinds, *volume_keys, sink)),
        Need::Output { key, source, every_ms } => Box::new(output::start(key.clone(), source.clone(), *every_ms, sink)),
        Need::Tasks { numbers, progress } => Box::new(tasks::start(*numbers, *progress, sink)),
        Need::Tray => Box::new(tray::start(sink)),
        Need::Network => Box::new(network::start(sink)),
        Need::Bluetooth => Box::new(bluetooth::start(sink)),
        Need::Display => Box::new(display::start(sink)),
        Need::Pop(settings) => Box::new(pop::start(settings, sink)),
        Need::Flip(settings) => Box::new(flip::start(*settings, sink)),
        Need::Box(settings) => Box::new(r#box::start(*settings, sink)),
        Need::Desktops => Box::new(desktops::start(sink)),
        Need::Tiles => Box::new(tiles::start(sink)),
        Need::Layouts => Box::new(layouts::start(sink)),
        Need::Spread(settings) => Box::new(spread::start(*settings, sink)),
        Need::Snap(settings) => Box::new(snap::start(settings.clone(), sink)),
        Need::Pings { keep, save } => Box::new(pings::start(*keep, *save, sink)),
        Need::Mod { bit, name, options } => Box::new(mods::start(bit.clone(), name.clone(), options.clone(), sink)),
        // `reconcile` tells the services these are about.
        Need::ModOpen { .. } | Need::SystemDetail(_) => Box::new(Nothing),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mochi_core::events::Source;
    use std::sync::mpsc::{self, Receiver};
    use std::time::Duration;

    fn echo(key: &str) -> Need {
        Need::Output { key: key.into(), source: Source::Command(format!("echo {key}")), every_ms: 0 }
    }

    fn keys(rx: &Receiver<Event>, count: usize) -> HashSet<String> {
        (0..count)
            .map(|_| match rx.recv_timeout(Duration::from_secs(20)).expect("an event") {
                Event::Output { key, result } => {
                    assert_eq!(result, Ok(key.clone()));
                    key
                }
                other => panic!("unexpected {other:?}"),
            })
            .collect()
    }

    #[test]
    fn reconcile_starts_and_stops_services() {
        let (tx, rx) = mpsc::channel();
        let mut services = Services::new(Sink::detached(tx));
        services.reconcile([echo("a"), echo("b"), echo("a")]);
        assert_eq!(services.running().count(), 2);
        assert_eq!(keys(&rx, 2), HashSet::from(["a".to_string(), "b".to_string()]));

        // Still-needed services keep running untouched; only new ones report.
        services.reconcile([echo("b"), echo("c")]);
        assert_eq!(services.running().cloned().collect::<HashSet<_>>(), HashSet::from([echo("b"), echo("c")]));
        assert_eq!(keys(&rx, 1), HashSet::from(["c".to_string()]));

        assert!(services.command(&echo("b"), ServiceCommand::Refresh));
        assert_eq!(keys(&rx, 1), HashSet::from(["b".to_string()]));
        assert!(!services.command(&echo("a"), ServiceCommand::Refresh));

        services.reconcile([]);
        assert_eq!(services.running().count(), 0);
        assert!(rx.recv_timeout(Duration::from_millis(100)).is_err());
    }

    #[test]
    fn clock_and_system_report_at_once() {
        let (tx, rx) = mpsc::channel();
        let mut services = Services::new(Sink::detached(tx));
        services.reconcile([Need::Clock { seconds: false }, Need::System { every_ms: 250 }]);
        let (mut time, mut system) = (false, false);
        while !(time && system) {
            match rx.recv_timeout(Duration::from_secs(5)).expect("an event") {
                Event::Time(t) => time |= (1..=12).contains(&t.month),
                Event::System(s) => system |= s.memory_total > 0 && (0.0..=100.0).contains(&s.cpu_percent),
                other => panic!("unexpected {other:?}"),
            }
        }
        services.reconcile([]);
    }
}
