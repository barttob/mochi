//! The Tray service: notification area icons received by posing as the taskbar, their rules and order.
//!
//! The thread holds the taskband (`mochi_windows::taskband`), whose thread only forwards icon messages here. Icons
//! are kept by key (`icons.rs`); their order and rules, including icons not there now, and the choice to hand the
//! tray back to Windows live in `tray.txt` in the state folder (`saved.rs`). Bursts of changes become one
//! `Event::Tray` 50 ms later; the thread otherwise sleeps until a command, an icon message, the end of an icon's
//! recent minute or the time to destroy a replaced icon copy.

mod icons;
mod saved;

use std::path::PathBuf;
use std::time::{Duration, Instant};

use mochi_core::events::{Event, ServiceCommand};
use mochi_windows::taskband::{self, Taskband, TaskbandNews};
use mochi_windows::tray::{self, IconMessage};

use self::icons::Icons;
use self::saved::Saved;
use crate::worker::{Inbox, Wake, Worker};
use crate::{Service, Sink, store};

/// Changes arriving within this time of the first are sent together.
const COALESCE: Duration = Duration::from_millis(50);

pub(crate) struct Tray(Worker<Note>);

impl Service for Tray {
    fn command(&self, command: ServiceCommand) {
        self.0.post(Note::Command(command));
    }
}

enum Note {
    Command(ServiceCommand),
    Icon(IconMessage),
    ExplorerRestarted,
}

pub(crate) fn start(sink: Sink) -> Tray {
    Tray(Worker::spawn("mochi-tray", move |inbox| run(&inbox, &sink)))
}

/// Everything the thread keeps.
struct Keep {
    icons: Icons,
    saved: Saved,
    path: Option<PathBuf>,
}

fn run(inbox: &Inbox<Note>, sink: &Sink) {
    let path = match store::state_dir() {
        Ok(dir) => Some(dir.join("tray.txt")),
        Err(error) => {
            eprintln!("mochi: no state folder for the tray: {error}");
            None
        }
    };
    let saved = path.as_ref().and_then(|path| std::fs::read_to_string(path).ok()).map(|text| Saved::parse(&text));
    let mut tray = Keep { icons: Icons::default(), saved: saved.unwrap_or_default(), path };

    taskband::set_enabled(!tray.saved.windows_tray);
    let poster = inbox.poster();
    // Dropped before `tray`, so no icon arrives once its copies are destroyed.
    let _band = Taskband::acquire(move |news| match news {
        TaskbandNews::Icon(message) => poster.post(Note::Icon(message)),
        TaskbandNews::ExplorerRestarted => poster.post(Note::ExplorerRestarted),
        // Taskbar buttons are the Tasks service's; this copy is the Tray's to destroy.
        TaskbandNews::Overlay { icon: Some(icon), .. } => mochi_windows::icons::destroy(icon),
        _ => {}
    })
    .inspect_err(|error| eprintln!("mochi: cannot pose as the taskbar: {error}"))
    .ok();

    let resolve = tray::owner_app;
    let (state, mut recent_until) = tray.icons.state(&tray.saved, Instant::now());
    if !sink.send(Event::Tray(state)) {
        return;
    }
    let mut send_at: Option<Instant> = None;
    let mut bury_at: Option<Instant> = None;
    loop {
        let deadline = [send_at, recent_until, bury_at].into_iter().flatten().min();
        let wake = match deadline {
            Some(deadline) => inbox.wait_until(deadline),
            None => inbox.wait(None),
        };
        let now = Instant::now();
        let changed = match wake {
            Wake::Stop => return,
            Wake::Timeout => false,
            // Icons already on their way when the tray went back to Windows are Explorer's.
            Wake::Message(Note::Icon(_)) if tray.saved.windows_tray => false,
            Wake::Message(Note::Icon(message)) => {
                let (changed, learned) = tray.icons.receive(message, &mut tray.saved, now, &resolve);
                if learned {
                    tray.save();
                }
                changed
            }
            Wake::Message(Note::ExplorerRestarted) => tray.icons.prune(now),
            Wake::Message(Note::Command(command)) => tray.command(command, now),
        };
        if changed && send_at.is_none() {
            send_at = Some(now + COALESCE);
        }
        if recent_until.is_some_and(|until| until <= now) {
            // An icon's recent minute ended: send now.
            send_at = Some(now);
            recent_until = None;
        }
        if send_at.is_some_and(|at| at <= now) {
            send_at = None;
            let (state, until) = tray.icons.state(&tray.saved, now);
            recent_until = until;
            if !sink.send(Event::Tray(state)) {
                return;
            }
        }
        bury_at = tray.icons.bury(now);
    }
}

impl Keep {
    /// Handles a command; true when what the Bar shows changed.
    fn command(&mut self, command: ServiceCommand, now: Instant) -> bool {
        match command {
            ServiceCommand::TrayClick(key, click) => {
                let Some((target, _)) = self.icons.target(&key) else { return false };
                !tray::click(&target, click) && self.icons.remove(&key, now)
            }
            ServiceCommand::TrayHover(key, on) => {
                let Some((target, own_popup)) = self.icons.target(&key) else { return false };
                !tray::hover(&target, own_popup, on) && self.icons.remove(&key, now)
            }
            ServiceCommand::TrayRule(key, rule) => self.saved.set_rule(&key, rule) && self.save(),
            ServiceCommand::TrayMove(key, to) => {
                let icons = &self.icons;
                self.saved.move_to(&key, to, |key| icons.shown(key)) && self.save()
            }
            ServiceCommand::TrayMochi(on) => {
                if self.saved.windows_tray != on {
                    return false;
                }
                self.saved.windows_tray = !on;
                self.save();
                // Off: apps give their icons to Explorer again. On: they give them here again.
                taskband::set_enabled(on);
                if !on {
                    self.icons.clear(now);
                }
                true
            }
            ServiceCommand::Refresh => self.icons.prune(now),
            _ => false,
        }
    }

    /// Writes `tray.txt`; true, so callers can chain it after a change.
    fn save(&self) -> bool {
        if let Some(path) = &self.path
            && let Err(error) = store::write_atomically(path, self.saved.text().as_bytes())
        {
            eprintln!("mochi: cannot save the tray: {error}");
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mochi_core::events::TrayRule;

    #[test]
    fn rules_and_moves_are_saved() {
        let dir = std::env::temp_dir().join(format!("mochi-tray-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("tray.txt");
        let mut keep =
            Keep { icons: Icons::default(), saved: Saved::parse("never a|1\nnever b|1\n"), path: Some(path.clone()) };
        let now = Instant::now();
        assert!(keep.command(ServiceCommand::TrayRule("b|1".into(), TrayRule::Always), now));
        assert!(!keep.command(ServiceCommand::TrayRule("b|1".into(), TrayRule::Always), now), "no change");
        // Neither has an icon now, so the move has nothing to move among.
        assert!(!keep.command(ServiceCommand::TrayMove("b|1".into(), 0), now));
        let read = Saved::parse(&std::fs::read_to_string(&path).unwrap());
        assert_eq!(read, keep.saved);
        assert_eq!(read.rule("b|1"), TrayRule::Always);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
