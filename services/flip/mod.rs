//! The Flip service: Alt+Tab from the keyboard hook, the windows in order of last use, and the hand-over to Windows.
//!
//! One thread with a hidden window and a message loop owns the keyboard hook, which takes Alt+Tab from Windows, and
//! a foreground watch, which keeps the order of last use. Both callbacks only leave a note and wake the window. On
//! the first Tab the thread lists the windows (each window's app name and icon are looked up once and kept) and
//! sends `FlipNews::Open`; later keys become `Step`, `Commit` and `Cancel`. The Alt+Tab goes to Windows' own
//! switcher instead when a game runs in Direct3D's exclusive fullscreen, when Flip says it cannot show
//! (`FlipHandOver`), and when Flip has not answered within `ACK_MS` because the interface thread is stuck.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::Instant;

use mochi_core::events::{Event, FlipNews, FlipSettings, FlipWindow, IconRef, ServiceCommand};
use mochi_core::flip::{self, Recent};
use mochi_core::geometry::Rect;
use mochi_core::keys::{KeyPolicy, Shortcut};
use mochi_windows::keyboard::{HookEvent, KeyboardHook};
use mochi_windows::tasks::{self, VirtualDesktops};
use mochi_windows::toplevel::{self, ForegroundWatch, WindowId};
use mochi_windows::window::{Waker, Window, WindowEvent, WindowKind, WindowSpec};
use mochi_windows::{icons, monitors, notifications};

use crate::worker::Looper;
use crate::{Service, Sink};

/// Fires when Flip has not answered an Alt+Tab in time.
const ACK_TIMER: usize = 1;
const ACK_MS: u32 = 250;
/// Fires to handle what came in while the thread was busy further up its stack.
const RETRY_TIMER: usize = 2;
const RETRY_MS: u32 = 10;

pub(crate) struct Flip(Looper);

impl Service for Flip {
    fn command(&self, command: ServiceCommand) {
        self.0.command(command);
    }
}

/// What the hook and the foreground watch leave for this thread.
enum Note {
    Key(Shortcut, Instant),
    /// This window came to the front.
    Front(WindowId),
}

/// Posts notes from callbacks and wakes the window.
#[derive(Clone)]
struct Notes(Sender<Note>, Waker);

impl Notes {
    fn post(&self, note: Note) {
        if self.0.send(note).is_ok() {
            self.1.wake();
        }
    }
}

pub(crate) fn start(settings: FlipSettings, sink: Sink) -> Flip {
    Flip(Looper::spawn("mochi-flip", move |commands| {
        let (tx, notes) = mpsc::channel();
        let late = Rc::new(Cell::new(false));
        let run: Rc<RefCell<Option<Run>>> = Rc::default();
        let (on_event, on_late) = (run.clone(), late.clone());
        let spec = WindowSpec { title: "Mochi flip", kind: WindowKind::Hidden, rect: Rect::default() };
        let window = Window::create(&spec, move |window, event| {
            match event {
                WindowEvent::Wake | WindowEvent::Timer(RETRY_TIMER) => window.kill_timer(RETRY_TIMER),
                WindowEvent::Timer(ACK_TIMER) => {
                    window.kill_timer(ACK_TIMER);
                    on_late.set(true);
                }
                _ => return,
            }
            // Busy means a lookup further up let messages in (COM may); come back for this.
            let Ok(mut run) = on_event.try_borrow_mut() else {
                window.set_timer(RETRY_TIMER, RETRY_MS);
                return;
            };
            if let Some(run) = run.as_mut() {
                run.woke(window, &commands, on_late.take());
            }
        })
        .ok()?;
        let poster = Notes(tx, window.waker());
        let front = poster.clone();
        let watch = ForegroundWatch::start(move |id| front.post(Note::Front(id)));
        let policy = KeyPolicy { catch_alt_tab: true, ..KeyPolicy::default() };
        let hook = KeyboardHook::start(policy, move |event| {
            if let HookEvent::Shortcut(
                key @ (Shortcut::AltTab { .. } | Shortcut::AltTabCommit | Shortcut::AltTabCancel),
            ) = event
            {
                poster.post(Note::Key(key, Instant::now()));
            }
        });
        let hook = match hook {
            Ok(hook) => hook,
            Err(error) => {
                eprintln!("mochi: cannot take Alt+Tab for Flip: {error}");
                window.destroy();
                return None;
            }
        };
        *run.borrow_mut() = Some(Run::new(settings, sink, hook, notes));
        // The hook goes first, so no key arrives while the rest is dropped.
        Some((window, (run, watch)))
    }))
}

/// A window's app, looked up once.
struct Dressed {
    app: String,
    icon: Option<IconRef>,
    /// False for a Store app's frame that does not hold its app yet: looked up again next time.
    settled: bool,
}

/// An app's name, and the icon Mochi made for it once one of its windows had none (None until then).
struct App {
    name: String,
    icon: Option<Option<IconRef>>,
}

/// The service's state on its thread.
struct Run {
    /// First, so no key arrives while the rest is dropped.
    hook: KeyboardHook,
    settings: FlipSettings,
    sink: Sink,
    notes: Receiver<Note>,
    desktops: Option<VirtualDesktops>,
    recent: Recent,
    /// By window handle; None for the shell's own windows (Start, Search), which Flip never shows.
    dressed: HashMap<isize, Option<Dressed>>,
    /// By app key. The icons are destroyed with the service.
    apps: HashMap<String, App>,
    /// An Alt+Tab is under way: Flip has had `Open`.
    session: bool,
    /// Flip has not yet said it received the windows.
    waiting: bool,
}

impl Run {
    fn new(settings: FlipSettings, sink: Sink, hook: KeyboardHook, notes: Receiver<Note>) -> Self {
        let desktops = settings.all_desktops.then(VirtualDesktops::new);
        let listed = tasks::switch_windows(desktops.as_ref());
        let mut run = Self {
            hook,
            settings,
            sink,
            notes,
            recent: Recent::seeded(listed.iter().map(|candidate| candidate.id.raw())),
            desktops,
            dressed: HashMap::new(),
            apps: HashMap::new(),
            session: false,
            waiting: false,
        };
        // Look every window up now, so the first Alt+Tab is quick.
        for candidate in listed {
            run.dress(candidate.id);
        }
        run
    }

    fn woke(&mut self, window: Window, commands: &Receiver<ServiceCommand>, late: bool) {
        while let Ok(note) = self.notes.try_recv() {
            match note {
                Note::Key(key, at) => self.key(window, key, at),
                // Flip's own window comes to the front when it shows; it is no use to remember.
                Note::Front(id) if !tasks::is_mochi(id) => {
                    let id = toplevel::root_owner(id);
                    self.recent.touch(id.raw());
                    self.dress(id);
                }
                Note::Front(_) => {}
            }
        }
        while let Ok(command) = commands.try_recv() {
            match command {
                ServiceCommand::FlipList if !self.session => {
                    let windows = self.list();
                    self.sink.send(Event::Flip(FlipNews::Open {
                        windows,
                        reverse: false,
                        sticky: true,
                        at: Instant::now(),
                    }));
                }
                ServiceCommand::FlipAck if self.waiting => {
                    self.waiting = false;
                    window.kill_timer(ACK_TIMER);
                }
                ServiceCommand::FlipHandOver => self.hand_over(window),
                _ => {}
            }
        }
        if late && self.waiting {
            eprintln!("mochi: Flip did not answer Alt+Tab in {ACK_MS} ms; Windows' switcher took it");
            self.hand_over(window);
        }
    }

    fn key(&mut self, window: Window, key: Shortcut, at: Instant) {
        match key {
            Shortcut::AltTab { reverse, sticky } if !self.session => {
                self.session = true;
                if notifications::exclusive_fullscreen() {
                    self.hand_over(window);
                    return;
                }
                let windows = self.list();
                self.waiting = true;
                window.set_timer(ACK_TIMER, ACK_MS);
                self.sink.send(Event::Flip(FlipNews::Open { windows, reverse, sticky, at }));
            }
            Shortcut::AltTab { reverse, .. } => {
                self.sink.send(Event::Flip(FlipNews::Step { reverse }));
            }
            Shortcut::AltTabCommit | Shortcut::AltTabCancel if self.session => {
                self.end(window);
                let news = if key == Shortcut::AltTabCommit { FlipNews::Commit } else { FlipNews::Cancel };
                self.sink.send(Event::Flip(news));
            }
            _ => {}
        }
    }

    fn end(&mut self, window: Window) {
        self.session = false;
        self.waiting = false;
        window.kill_timer(ACK_TIMER);
    }

    /// Gives the Alt+Tab under way to Windows' own switcher, and tells Flip to let it go.
    fn hand_over(&mut self, window: Window) {
        if !self.session {
            return;
        }
        self.end(window);
        self.hook.hand_over();
        self.sink.send(Event::Flip(FlipNews::Cancel));
    }

    /// The windows to show, the most recently used first.
    fn list(&mut self) -> Vec<FlipWindow> {
        let candidates = tasks::switch_windows(self.desktops.as_ref());
        self.dressed.retain(|id, _| candidates.iter().any(|candidate| candidate.id.raw() == *id));
        let screen = if self.settings.this_screen {
            toplevel::foreground().and_then(monitors::of_window).map(|monitor| monitor.name)
        } else {
            None
        };
        let mut windows = Vec::with_capacity(candidates.len());
        for candidate in candidates {
            if let Some(screen) = &screen
                && monitors::of_window(candidate.id).is_none_or(|monitor| monitor.name != *screen)
            {
                continue;
            }
            let Some(dressed) = self.dress(candidate.id) else { continue };
            windows.push(FlipWindow {
                id: candidate.id.raw(),
                title: candidate.title,
                app: dressed.app.clone(),
                icon: dressed.icon,
                minimised: candidate.minimised,
                topmost: candidate.topmost,
                elsewhere: candidate.elsewhere,
            });
        }
        flip::order(windows, |window| window.id, &self.recent)
    }

    /// The window's app name and icon, looked up the first time; None for the shell's own windows.
    fn dress(&mut self, id: WindowId) -> Option<&Dressed> {
        let raw = id.raw();
        let look = match self.dressed.get(&raw) {
            Some(Some(known)) => !known.settled,
            Some(None) => false,
            None => true,
        };
        if look {
            let dressed = tasks::identity(id).map(|identity| {
                let app = self
                    .apps
                    .entry(identity.key.clone())
                    .or_insert_with(|| App { name: tasks::app_name(&identity), icon: None });
                let icon = match tasks::window_icon(id) {
                    Some(icon) => Some(icon),
                    None if identity.settled => {
                        *app.icon.get_or_insert_with(|| tasks::app_icon(&tasks::launch_target(&identity)))
                    }
                    None => None,
                };
                Dressed { app: app.name.clone(), icon, settled: identity.settled }
            });
            self.dressed.insert(raw, dressed);
        }
        self.dressed.get(&raw).and_then(Option::as_ref)
    }
}

impl Drop for Run {
    fn drop(&mut self) {
        for icon in self.apps.values().filter_map(|app| app.icon.flatten()) {
            icons::destroy(icon);
        }
    }
}
