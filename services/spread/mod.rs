//! The Spread service: Win+Tab, the open windows with their desktops, and moving windows between desktops.
//!
//! One worker answers `SpreadList` with every window and desktop; names and icons are looked up once per window, as
//! for Flip. Win+Tab, from the shared keyboard hook, becomes the command `spread.open`, or goes to Windows' Task View
//! while a game runs in Direct3D's exclusive fullscreen. Moving a window uses an interface Windows does not document,
//! so it runs as `mochi move-window` in a process of its own: a crash there costs nothing.

use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use mochi_core::command::Invocation;
use mochi_core::events::{Event, ServiceCommand, SpreadNews, SpreadSettings, SpreadWindow};
use mochi_core::keys::{KeyPolicy, Shortcut};
use mochi_windows::desktops;
use mochi_windows::keyboard::{self, HookEvent, KeyboardHook};
use mochi_windows::notifications;
use mochi_windows::tasks::{self, VirtualDesktops};

use crate::windows::Wardrobe;
use crate::worker::{Inbox, Wake, Worker};
use crate::{Service, Sink};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
/// How long the helper may take to move a window.
const MOVE: Duration = Duration::from_secs(3);

pub(crate) struct Spread(Worker<Message>);

impl Service for Spread {
    fn command(&self, command: ServiceCommand) {
        self.0.post(Message::Command(command));
    }
}

enum Message {
    WinTab,
    Command(ServiceCommand),
}

pub(crate) fn start(settings: SpreadSettings, sink: Sink) -> Spread {
    Spread(Worker::spawn("mochi-spread", move |inbox| run(settings, &sink, &inbox)))
}

fn run(settings: SpreadSettings, sink: &Sink, inbox: &Inbox<Message>) {
    let pressed = inbox.poster();
    let hook = settings.win_tab.then(|| {
        KeyboardHook::start(KeyPolicy { win_tab: true, ..KeyPolicy::default() }, move |event| {
            if event == HookEvent::Shortcut(Shortcut::WinTab) {
                pressed.post(Message::WinTab);
            }
        })
    });
    let _hook = hook.and_then(|hook| hook.map_err(|error| eprintln!("mochi: cannot take Win+Tab: {error}")).ok());
    let places = VirtualDesktops::new();
    let mut wardrobe = Wardrobe::default();
    // Look every window up now, so the first Win+Tab is quick.
    for candidate in tasks::switch_windows(settings.all_desktops.then_some(&places)) {
        wardrobe.prepare(candidate.id);
    }
    loop {
        match inbox.wait(None) {
            Wake::Stop => return,
            Wake::Message(Message::WinTab) if notifications::exclusive_fullscreen() => keyboard::open_task_view(),
            Wake::Message(Message::WinTab) => {
                sink.send(Event::Command(Invocation::new("spread.open")));
            }
            Wake::Message(Message::Command(ServiceCommand::SpreadList)) => {
                sink.send(Event::Spread(list(settings, &places, &mut wardrobe)));
            }
            Wake::Message(Message::Command(ServiceCommand::SpreadMove { window, desktop })) => {
                if let Err(problem) = move_window(window, &desktop) {
                    eprintln!("mochi: cannot move the window to another desktop: {problem}");
                }
                sink.send(Event::Spread(list(settings, &places, &mut wardrobe)));
            }
            Wake::Timeout | Wake::Message(Message::Command(_)) => {}
        }
    }
}

fn list(settings: SpreadSettings, places: &VirtualDesktops, wardrobe: &mut Wardrobe) -> SpreadNews {
    let desktops = desktops::read();
    let candidates = tasks::switch_windows(settings.all_desktops.then_some(places));
    wardrobe.keep(&candidates);
    let mut windows: Vec<SpreadWindow> = candidates
        .into_iter()
        .filter_map(|candidate| {
            let id = candidate.id;
            let window = wardrobe.describe(candidate)?;
            let desktop = if window.elsewhere {
                places.desktop_of(id).and_then(|desktop| desktops.index_of(&desktop))
            } else {
                None
            };
            Some(SpreadWindow { window, desktop: desktop.unwrap_or(desktops.current) })
        })
        .collect();
    // Stable: each desktop's windows stay front to back.
    windows.sort_by_key(|window| (window.desktop != desktops.current, window.desktop));
    SpreadNews { windows, desktops }
}

/// Runs the helper and waits for it.
fn move_window(window: isize, desktop: &str) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|error| error.to_string())?;
    let mut helper = Command::new(exe)
        .args(["move-window", &window.to_string(), desktop])
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|error| error.to_string())?;
    let started = Instant::now();
    loop {
        match helper.try_wait().map_err(|error| error.to_string())? {
            Some(status) if status.success() => return Ok(()),
            Some(status) => return Err(format!("this Windows does not allow it ({status})")),
            None if started.elapsed() > MOVE => {
                let _ = helper.kill();
                let _ = helper.wait();
                return Err("no answer".into());
            }
            None => std::thread::sleep(Duration::from_millis(10)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    #[test]
    fn lists_windows_with_a_desktop_that_exists() {
        let (tx, rx) = mpsc::channel();
        // Without Win+Tab: a test must not take it from the person at the PC.
        let spread = start(SpreadSettings { win_tab: false, all_desktops: true }, Sink::detached(tx));
        spread.command(ServiceCommand::SpreadList);
        let Ok(Event::Spread(news)) = rx.recv_timeout(Duration::from_secs(20)) else { panic!("no list") };
        let count = news.desktops.list.len();
        assert!(news.windows.iter().all(|window| window.desktop < count && !window.window.title.is_empty()));
        let first_away = news.windows.iter().position(|window| window.desktop != news.desktops.current);
        let last_here = news.windows.iter().rposition(|window| window.desktop == news.desktops.current);
        assert!(first_away.is_none_or(|away| last_here.is_none_or(|here| here < away)));
    }
}
