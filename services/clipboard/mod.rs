//! The Clipboard service: a history of copied text, with pins, kept encrypted on disk, for the clipboard Bit.
//!
//! A clipboard watcher on this service's thread reports each copy; idle, the thread sleeps in its message loop.
//! Password managers' copies are skipped or kept encrypted for the user (DPAPI) as `Secrets` says. Pins (and with
//! `save` the whole history) live in `clipboard.bin` in the state folder, the whole file encrypted for the user.

mod history;

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use mochi_core::events::{Event, Secrets, ServiceCommand};
use mochi_core::geometry::Rect;
use mochi_windows::clipboard::{self, ClipboardWatcher, Copied};
use mochi_windows::locale;
use mochi_windows::window::{Window, WindowEvent, WindowKind, WindowSpec};

use self::history::{Content, History};
use crate::worker::Looper;
use crate::{Service, Sink, store};

const FILE: &str = "clipboard.bin";

pub(crate) struct Clipboard(Looper);

impl Service for Clipboard {
    fn command(&self, command: ServiceCommand) {
        self.0.command(command);
    }
}

/// The history and where it goes: the interface thread and the file.
struct Keeper {
    history: History,
    sink: Sink,
    secrets: Secrets,
    save: bool,
    file: Option<PathBuf>,
    /// What the file holds now (before encryption), to write only when that changes.
    written: Option<Vec<u8>>,
}

impl Keeper {
    fn load(keep: u16, secrets: Secrets, save: bool, sink: Sink) -> Self {
        let file = store::state_dir().ok().map(|dir| dir.join(FILE));
        // A damaged or foreign file (another user's, another machine's) starts an empty history and is replaced;
        // a missing one counts as empty, so nothing is written until there is something to keep.
        let written = match file.as_ref().map(std::fs::read) {
            Some(Ok(sealed)) => clipboard::unprotect(&sealed).ok(),
            _ => Some(history::encode(std::iter::empty())),
        };
        let saved = written.as_deref().and_then(history::decode).unwrap_or_default();
        let history = History::restore(usize::from(keep), saved, save, secrets == Secrets::Encrypt);
        Self { history, sink, secrets, save, file, written }
    }

    /// Tells the Bits and writes the file if what it should hold changed.
    fn changed(&mut self) {
        self.sink.send(Event::Clipboard(self.history.entries()));
        let bytes = self.history.saved(self.save);
        if self.written.as_ref() == Some(&bytes) {
            return;
        }
        let Some(path) = &self.file else { return };
        // A failed write is tried again with the next change; the history in memory is still right.
        if let Ok(sealed) = clipboard::protect(&bytes)
            && store::write_atomically(path, &sealed).is_ok()
        {
            self.written = Some(bytes);
        }
    }

    fn copied(&mut self, copied: Copied) {
        let Copied { text, secret } = copied;
        let added = match (secret, self.secrets) {
            (false, _) => self.history.add(Content::Plain(text), locale::now(), |_| false),
            (true, Secrets::Skip) => false,
            // A secret that cannot be encrypted is not kept at all.
            (true, Secrets::Encrypt) => match clipboard::protect(text.as_bytes()) {
                Ok(sealed) => {
                    let same = |old: &[u8]| clipboard::unprotect(old).is_ok_and(|old| old == text.as_bytes());
                    self.history.add(Content::Sealed(sealed), locale::now(), same)
                }
                Err(_) => false,
            },
        };
        if added {
            self.changed();
        }
    }

    /// The text of entry `id` and whether it is a secret, decrypted.
    fn text(&self, id: u64) -> Option<(String, bool)> {
        match &self.history.get(id)?.content {
            Content::Plain(text) => Some((text.clone(), false)),
            Content::Sealed(sealed) => {
                let bytes = clipboard::unprotect(sealed).ok()?;
                Some((String::from_utf8(bytes).ok()?, true))
            }
        }
    }
}

pub(crate) fn start(keep: u16, secrets: Secrets, save: bool, sink: Sink) -> Clipboard {
    Clipboard(Looper::spawn("mochi-clipboard", move |commands| {
        let keeper = Rc::new(RefCell::new(Keeper::load(keep, secrets, save, sink)));
        // Sends the history at once, and rewrites the file if the options no longer match it (e.g. `save` is off).
        keeper.borrow_mut().changed();
        let on_copy = keeper.clone();
        let watcher = ClipboardWatcher::start(move |copied| {
            if let Ok(mut keeper) = on_copy.try_borrow_mut() {
                keeper.copied(copied);
            }
        })
        .ok()?;
        let spec = WindowSpec { title: "Mochi clipboard service", kind: WindowKind::Hidden, rect: Rect::default() };
        let window = Window::create(&spec, move |_, event| {
            if event == WindowEvent::Wake {
                for command in commands.try_iter() {
                    obey(&keeper, &watcher, command);
                }
            }
        })
        .ok()?;
        Some((window, ()))
    }))
}

fn obey(keeper: &RefCell<Keeper>, watcher: &ClipboardWatcher, command: ServiceCommand) {
    let mut keeper = keeper.borrow_mut();
    let changed = match command {
        ServiceCommand::ClipCopy(id) => match keeper.text(id) {
            Some((text, secret)) => watcher.set_text(&text, secret).is_ok() && keeper.history.touch(id, locale::now()),
            None => false,
        },
        ServiceCommand::ClipPin(id, pinned) => keeper.history.pin(id, pinned),
        ServiceCommand::ClipRemove(id) => keeper.history.remove(id),
        ServiceCommand::ClipClear => keeper.history.clear(),
        ServiceCommand::Refresh => true,
        // Other services' commands never come here.
        _ => false,
    };
    if changed {
        keeper.changed();
    }
}
