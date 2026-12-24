//! The Box service: the Win key, Start's apps, what is pinned (kept in `box.txt`), recent files, the user's name and
//! icons.
//!
//! One worker answers at once: a tap of Win, which the shared keyboard hook reports, becomes the command `box.open`.
//! Whatever reads the disk or runs shell extensions (recent files, icons, the name) goes to a second worker, so a
//! tap never waits for it. While a game runs in Direct3D's exclusive fullscreen, and when Box cannot show, the tap
//! goes on to Windows' Start.

use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;

use mochi_core::command::Invocation;
use mochi_core::events::{BoxApp, BoxNews, BoxSettings, Event, IconRef, ServiceCommand};
use mochi_core::keys::{KeyPolicy, Shortcut};
use mochi_core::pins::{PinEdit, Pins};
use mochi_windows::keyboard::{self, HookEvent, KeyboardHook};
use mochi_windows::{icons, notifications, recent, tasks};

use crate::apps::{AppList, Apps};
use crate::worker::{Inbox, Wake, Worker};
use crate::{Service, Sink, store};

/// Recent files sent at most; Box shows as many as fit.
const RECENT: usize = 12;
/// Icons are drawn at 32 DIPs, so this stays sharp up to 150%.
const ICON_PX: i32 = 48;
/// Icons sent at once, so the first show before the last are read.
const BATCH: usize = 8;

pub(crate) struct BoxService {
    worker: Worker<Message>,
}

impl Service for BoxService {
    fn command(&self, command: ServiceCommand) {
        self.worker.post(Message::Command(command));
    }
}

enum Message {
    /// Win was pressed alone.
    Tap,
    Apps(AppList),
    Command(ServiceCommand),
}

/// Work that may wait for a disk or a shell extension.
enum Job {
    Account,
    Recent,
    Icons(Vec<String>),
}

pub(crate) fn start(settings: BoxSettings, sink: Sink) -> BoxService {
    let file = store::state_dir().ok().map(|dir| dir.join("box.txt"));
    start_with(settings, file, sink)
}

fn start_with(settings: BoxSettings, file: Option<PathBuf>, sink: Sink) -> BoxService {
    BoxService { worker: Worker::spawn("mochi-box", move |inbox| run(settings, file, &sink, &inbox)) }
}

fn run(settings: BoxSettings, mut file: Option<PathBuf>, sink: &Sink, inbox: &Inbox<Message>) {
    let taps = inbox.poster();
    let hook = settings.win_key.then(|| {
        KeyboardHook::start(KeyPolicy { catch_win: true, ..KeyPolicy::default() }, move |event| {
            if event == HookEvent::Shortcut(Shortcut::WinTap) {
                taps.post(Message::Tap);
            }
        })
    });
    let _hook = hook.and_then(|hook| hook.map_err(|error| eprintln!("mochi: cannot take Win for Box: {error}")).ok());
    let mut pins = store::load(&mut file, |path| Ok(Pins::parse(&std::fs::read_to_string(path)?))).unwrap_or_default();
    sink.send(Event::Box(BoxNews::Pins(pins.clone())));
    let listener = inbox.poster();
    let _apps = Apps::follow(move |apps| listener.post(Message::Apps(apps)));
    let back = sink.clone();
    let reader = Worker::spawn("mochi-box-reader", move |jobs| read(&back, &jobs));
    reader.post(Job::Account);
    if settings.recent {
        reader.post(Job::Recent);
    }
    loop {
        let message = match inbox.wait(None) {
            Wake::Stop => return,
            Wake::Timeout => continue,
            Wake::Message(message) => message,
        };
        match message {
            Message::Tap if notifications::exclusive_fullscreen() => keyboard::open_start(),
            Message::Tap => {
                sink.send(Event::Command(Invocation::new("box.open")));
            }
            Message::Command(ServiceCommand::BoxHandOver) => keyboard::open_start(),
            Message::Apps(apps) => {
                let apps = apps.iter().map(|app| BoxApp {
                    id: app.id.clone(),
                    name: app.name.clone(),
                    path: app.path.clone(),
                    admin: app.admin,
                });
                sink.send(Event::Box(BoxNews::Apps(apps.collect())));
            }
            Message::Command(ServiceCommand::BoxOpened) if settings.recent => reader.post(Job::Recent),
            Message::Command(ServiceCommand::BoxIcons(targets)) => reader.post(Job::Icons(targets)),
            Message::Command(ServiceCommand::BoxEdit(edit)) => {
                if change(&mut pins, &edit, file.as_ref()) {
                    sink.send(Event::Box(BoxNews::Pins(pins.clone())));
                }
            }
            Message::Command(_) => {}
        }
    }
}

/// Makes `edit` and saves it; false when it changes nothing.
fn change(pins: &mut Pins, edit: &PinEdit, file: Option<&PathBuf>) -> bool {
    if pins.apply(edit).is_none() {
        return false;
    }
    if let Some(path) = file
        && let Err(error) = store::write_atomically(path, pins.to_text().as_bytes())
    {
        eprintln!("mochi: box: cannot save {}: {error}", path.display());
    }
    true
}

/// The reader's thread. It owns every icon it sends, until it ends.
fn read(sink: &Sink, jobs: &Inbox<Job>) {
    let mut kept: HashMap<String, Option<IconRef>> = HashMap::new();
    let mut wanted: VecDeque<String> = VecDeque::new();
    let mut ready = Vec::new();
    loop {
        // Between icons, look for newer work without waiting for it.
        let wake = if wanted.is_empty() { Some(jobs.wait(None)) } else { jobs.try_next() };
        match wake {
            Some(Wake::Stop) => break,
            Some(Wake::Message(Job::Account)) => {
                sink.send(Event::Box(BoxNews::Account(recent::user_name())));
            }
            Some(Wake::Message(Job::Recent)) => {
                sink.send(Event::Box(BoxNews::Recent(recent::files(RECENT))));
            }
            Some(Wake::Message(Job::Icons(targets))) => wanted.extend(targets),
            Some(Wake::Timeout) | None => {}
        }
        if let Some(target) = wanted.pop_front() {
            let icon = *kept.entry(target.clone()).or_insert_with(|| tasks::app_icon_sized(&target, ICON_PX));
            ready.push((target, icon));
        }
        if ready.len() >= BATCH || (wanted.is_empty() && !ready.is_empty()) {
            sink.send(Event::Box(BoxNews::Icons(std::mem::take(&mut ready))));
        }
    }
    for icon in kept.into_values().flatten() {
        icons::destroy(icon);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::{self, Receiver};
    use std::time::Duration;

    /// The first news `pick` takes.
    fn news<T>(rx: &Receiver<Event>, pick: impl Fn(BoxNews) -> Option<T>) -> T {
        loop {
            match rx.recv_timeout(Duration::from_secs(20)).expect("news") {
                Event::Box(news) => {
                    if let Some(found) = pick(news) {
                        return found;
                    }
                }
                other => panic!("unexpected {other:?}"),
            }
        }
    }

    fn pins(news: BoxNews) -> Option<Pins> {
        if let BoxNews::Pins(pins) = news { Some(pins) } else { None }
    }

    #[test]
    fn sends_apps_and_icons_and_keeps_pins_between_runs() {
        let dir = std::env::temp_dir().join(format!("mochi-box-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("box.txt");
        let (tx, rx) = mpsc::channel();
        // Without the Win key: a test must not take it from the person at the PC.
        let settings = BoxSettings { win_key: false, recent: false };
        let service = start_with(settings, Some(file.clone()), Sink::detached(tx));
        assert!(news(&rx, pins).is_empty());
        let apps = news(&rx, |news| if let BoxNews::Apps(apps) = news { Some(apps) } else { None });
        assert!(!apps.is_empty());

        let exe = std::env::var("WINDIR").unwrap() + r"\explorer.exe";
        service.command(ServiceCommand::BoxIcons(vec![exe.clone(), r"C:\no\such\file".into()]));
        let icons = news(&rx, |news| if let BoxNews::Icons(icons) = news { Some(icons) } else { None });
        assert_eq!(icons.len(), 2);
        assert!(icons[0].0 == exe && icons[0].1.is_some() && icons[1].1.is_none(), "{icons:?}");

        service.command(ServiceCommand::BoxEdit(PinEdit::Unpin("nothing".into())));
        service.command(ServiceCommand::BoxEdit(PinEdit::Pin(apps[0].id.clone())));
        let pinned = news(&rx, pins);
        assert!(pinned.contains(&apps[0].id), "only the change that changed something is told");
        drop(service);

        let (tx, rx) = mpsc::channel();
        let service = start_with(settings, Some(file), Sink::detached(tx));
        assert_eq!(news(&rx, pins), pinned);
        drop(service);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
