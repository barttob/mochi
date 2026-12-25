//! The Tasks service: the taskbar's apps and windows, pins, jump lists and Win+number.
//!
//! One thread with a message loop owns a `TaskWatcher` (shell hook and WinEvent hooks). Its news only notes what
//! happened and arms a short timer, so a burst (a terminal's title churn) becomes one look at the windows and at
//! most one `Event::Tasks` every 50 ms, and only when the state changed. Pins live in `tasks.txt` in the state
//! folder (`pins.rs`); grouping, order and Win+number are pure (`board.rs`). With `progress` the service holds the
//! taskband to hear the progress and badges apps set (`ITaskbarList3`); with `numbers` the keyboard hook takes
//! Win+1 to Win+0. Jump lists are read on a short-lived thread, since reading one may block.

mod board;
mod pins;

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use mochi_core::events::{Event, IconRef, JumpCategory, JumpItem, JumpList, ServiceCommand, TasksState};
use mochi_core::geometry::Rect;
use mochi_core::keys::{KeyPolicy, Shortcut};
use mochi_windows::icons;
use mochi_windows::jumplist::{self, JumpGroup};
use mochi_windows::keyboard::{HookEvent, KeyboardHook};
use mochi_windows::taskband::{Taskband, TaskbandNews};
use mochi_windows::tasks::{self, AppIdentity, TaskWatcher, WatchNews};
use mochi_windows::tiles;
use mochi_windows::toplevel::{self, WindowId};
use mochi_windows::window::{Waker, Window, WindowEvent, WindowKind, WindowSpec};

use self::board::{Board, Look, NumberAction, Pin};
use crate::store;
use crate::worker::Looper;
use crate::{Service, Sink};

/// The one-shot timer that gathers the watcher's news into one look at the windows.
const LOOK_TIMER: usize = 1;
const LOOK_DELAY_MS: u32 = 50;
/// The timer that destroys icons the state no longer names; runs only while some wait.
const SWEEP_TIMER: usize = 2;
const SWEEP_EVERY_MS: u32 = 1_000;
/// How long a Mochi-owned icon outlives the last state naming it, so the interface thread never paints a destroyed
/// one.
const GRAVE_DELAY: Duration = Duration::from_secs(5);
/// How long an app started with Win+number may take to open its window and still come to the front.
const START_WITHIN: Duration = Duration::from_secs(10);

pub(crate) struct Tasks(Looper);

impl Service for Tasks {
    fn command(&self, command: ServiceCommand) {
        self.0.command(command);
    }
}

/// What callbacks on other threads leave for this one.
enum Note {
    Taskband(TaskbandNews),
    Number { number: u8, new: bool },
    JumpList { key: String, groups: Vec<JumpGroup> },
}

/// Posts notes from other threads and wakes the window.
#[derive(Clone)]
struct Notes(Sender<Note>, Waker);

impl Notes {
    fn post(&self, note: Note) {
        if self.0.send(note).is_ok() {
            self.1.wake();
        }
    }
}

struct Options {
    numbers: bool,
    progress: bool,
    /// `tasks.txt`; None keeps pins for this run only.
    path: Option<PathBuf>,
    /// Take Windows' own pins over when there is no file yet.
    import: bool,
    /// Show Mochi's own windows too (tests).
    own: bool,
}

pub(crate) fn start(numbers: bool, progress: bool, sink: Sink) -> Tasks {
    start_with(
        move || {
            let path = match store::state_dir() {
                Ok(dir) => Some(dir.join("tasks.txt")),
                Err(error) => {
                    eprintln!("mochi: no state folder for taskbar pins: {error}");
                    None
                }
            };
            Options { numbers, progress, path, import: true, own: false }
        },
        sink,
    )
}

fn start_with(options: impl FnOnce() -> Options + Send + 'static, sink: Sink) -> Tasks {
    Tasks(Looper::spawn("mochi-tasks", move |commands| {
        let options = options();
        let (tx, notes) = mpsc::channel();
        let news: Rc<RefCell<Vec<WatchNews>>> = Rc::default();
        let armed = Rc::new(Cell::new(false));
        let run = Rc::new(RefCell::new(Run::new(&options, sink, tx.clone(), notes, armed.clone())));

        let (on_event, on_news, on_armed) = (run.clone(), news.clone(), armed.clone());
        let spec = WindowSpec { title: "Mochi tasks", kind: WindowKind::Hidden, rect: Rect::default() };
        let window = Window::create(&spec, move |window, event| {
            let look = match event {
                WindowEvent::Wake => false,
                WindowEvent::Timer(LOOK_TIMER) => {
                    window.kill_timer(LOOK_TIMER);
                    true
                }
                WindowEvent::Timer(SWEEP_TIMER) => {
                    if let Ok(mut run) = on_event.try_borrow_mut() {
                        run.sweep(window);
                    }
                    return;
                }
                _ => return,
            };
            // Busy means a look is under way and let messages in (COM may); the timer comes back for this.
            let Ok(mut run) = on_event.try_borrow_mut() else {
                run_later(window, &on_armed);
                return;
            };
            if look {
                run.armed.set(false);
                run.look(window, on_news.take(), false);
            }
            run.woke(window, &commands);
        })
        .ok()?;

        let watcher = TaskWatcher::start(options.own, move |item| {
            news.borrow_mut().push(item);
            run_later(window, &armed);
        });
        let watcher = match watcher {
            Ok(watcher) => watcher,
            Err(error) => {
                eprintln!("mochi: cannot watch the taskbar's windows: {error}");
                window.destroy();
                return None;
            }
        };
        let notes = Notes(tx, window.waker());
        let taskband = options.progress.then(|| {
            let notes = notes.clone();
            Taskband::acquire(move |news| notes.post(Note::Taskband(news)))
                .map_err(|error| eprintln!("mochi: cannot receive taskbar progress: {error}"))
                .ok()
        });
        let hook = options.numbers.then(|| {
            let policy = KeyPolicy { win_numbers: true, ..KeyPolicy::default() };
            KeyboardHook::start(policy, move |event| {
                if let HookEvent::Shortcut(Shortcut::WinNumber { number, shift }) = event {
                    notes.post(Note::Number { number, new: shift });
                }
            })
            .map_err(|error| eprintln!("mochi: cannot take Win+number: {error}"))
            .ok()
        });
        run.borrow_mut().look(window, Vec::new(), true);
        run.borrow_mut().send(window);
        // Dropped in this order: no key arrives, then no taskband news, then no window news.
        Some((window, (hook, taskband, watcher, run)))
    }))
}

/// Arms the look timer unless it already is, so a steady stream of news cannot keep pushing it back.
fn run_later(window: Window, armed: &Cell<bool>) {
    if !armed.replace(true) {
        window.set_timer(LOOK_TIMER, LOOK_DELAY_MS);
    }
}

/// Something Mochi owns that the interface thread may still show for a moment.
enum Grave {
    Icon(IconRef),
    /// Held only to be dropped later: its entries destroy their icons.
    JumpList {
        _groups: Vec<JumpGroup>,
    },
}

impl Drop for Grave {
    fn drop(&mut self) {
        // Jump list entries destroy their own icons.
        if let Grave::Icon(icon) = self {
            icons::destroy(*icon);
        }
    }
}

/// An app just started with Win+number. Letting go of Win is input to the window in front, after which Windows opens
/// the app's window behind it, so Mochi brings it forward.
struct Started {
    key: String,
    /// The window in front then. Once another one is, the user has moved on.
    front: Option<WindowId>,
    at: Instant,
}

/// The service's state on its thread.
struct Run {
    sink: Sink,
    tx: Sender<Note>,
    notes: Receiver<Note>,
    armed: Rc<Cell<bool>>,
    path: Option<PathBuf>,
    own: bool,
    board: Board,
    /// Windows that never get a button (Start, Search), until they go.
    ignored: HashSet<isize>,
    started: Option<Started>,
    sent: Option<TasksState>,
    /// Send the next state even when it did not change (`Refresh`).
    force: bool,
    graves: Vec<(Instant, Grave)>,
    /// The jump list sent last, with its first entry's id.
    jump_list: Option<(u64, Vec<JumpGroup>)>,
    next_jump_id: u64,
    readers: Vec<JoinHandle<()>>,
}

impl Run {
    fn new(options: &Options, sink: Sink, tx: Sender<Note>, notes: Receiver<Note>, armed: Rc<Cell<bool>>) -> Self {
        let import = || if options.import { pins::from_links(tasks::windows_pins()) } else { Vec::new() };
        let mut path = options.path.clone();
        let mut pins = store::load(&mut path, |path| pins::load(path, import)).unwrap_or_default();
        for pin in &mut pins {
            pin.exe = pin.exe.take().or_else(|| program_of(&pin.target));
        }
        let looks: Vec<(String, Look)> = pins
            .iter()
            .map(|pin| (pin.key.clone(), Look { name: pin.name.clone(), icon: tasks::app_icon(&pin.target) }))
            .collect();
        let mut board = Board::new(pins);
        for (key, look) in looks {
            board.set_look(&key, look);
        }
        Self {
            sink,
            tx,
            notes,
            armed,
            path,
            own: options.own,
            board,
            ignored: HashSet::new(),
            started: None,
            sent: None,
            force: false,
            graves: Vec::new(),
            jump_list: None,
            next_jump_id: 1,
            readers: Vec::new(),
        }
    }

    /// Handles waiting commands and notes, then sends the state if it changed.
    fn woke(&mut self, window: Window, commands: &Receiver<ServiceCommand>) {
        while let Ok(command) = commands.try_recv() {
            self.command(window, command);
        }
        let mut later = false;
        while let Ok(note) = self.notes.try_recv() {
            match note {
                Note::Taskband(news) => later |= self.taskband(window, news),
                Note::Number { number, new } => self.number(number, new),
                Note::JumpList { key, groups } => self.jump_list_read(window, key, groups),
            }
        }
        // Progress can tick many times a second; it goes out with the next look.
        if later {
            run_later(window, &self.armed);
        }
        self.send(window);
    }

    /// Reads the windows again: buttons that came and went, titles, minimised states, and icons where news said
    /// they changed; then applies activations and flashes in the order they came.
    fn look(&mut self, window: Window, news: Vec<WatchNews>, first: bool) {
        let mut redrawn = HashSet::new();
        let mut later = Vec::new();
        for item in news {
            match item {
                WatchNews::Changed(id) | WatchNews::Redrawn(id) => {
                    redrawn.insert(id.raw());
                }
                WatchNews::Replaced { old, new } => {
                    self.board.replace(old.raw(), new.raw());
                    redrawn.insert(new.raw());
                }
                WatchNews::Activated(_) | WatchNews::Flash(_) => later.push(item),
            }
        }
        let candidates = tasks::task_windows(self.own);
        let listed: HashSet<isize> = candidates.iter().map(|c| c.id.raw()).collect();
        for icon in self.board.retain(&listed) {
            self.bury(window, Grave::Icon(icon));
        }
        self.ignored.retain(|id| listed.contains(id));
        let order: Vec<WindowId> = candidates.iter().map(|c| c.id).collect();
        for candidate in candidates {
            let id = candidate.id.raw();
            if self.ignored.contains(&id) {
                continue;
            }
            if let Some(known) = self.board.window_mut(id) {
                known.title = candidate.title;
                known.minimised = candidate.minimised;
                if redrawn.contains(&id) {
                    known.icon = tasks::window_icon(candidate.id);
                }
                if !known.identity.settled
                    && let Some(identity) = tasks::identity(candidate.id)
                {
                    known.identity = identity.clone();
                    let icon = known.icon;
                    self.dress(window, &identity, icon);
                }
                continue;
            }
            let Some(identity) = tasks::identity(candidate.id) else {
                self.ignored.insert(id);
                continue;
            };
            if self.started.as_ref().is_some_and(|started| started.key == identity.key)
                && let Some(started) = self.started.take()
                && started.at.elapsed() < START_WITHIN
                && toplevel::foreground() == started.front
            {
                toplevel::force_to_front(candidate.id);
            }
            let icon = tasks::window_icon(candidate.id);
            self.dress(window, &identity, icon);
            self.board.add(id, candidate.title, icon, candidate.minimised, identity);
        }
        if first {
            // Front to back: the window in front was used last.
            for id in order.iter().rev() {
                self.board.touch(id.raw());
            }
            later.push(WatchNews::Activated(toplevel::foreground()));
        }
        for item in later {
            match item {
                WatchNews::Activated(id) => {
                    // Mochi's own pop-ups taking the keyboard leave the app that was in front as it was.
                    if self.own || !id.is_some_and(tasks::is_mochi) {
                        self.board.activate(id.map(WindowId::raw));
                    }
                }
                WatchNews::Flash(id) => self.board.flash(id.raw()),
                _ => {}
            }
        }
    }

    /// Gives a new app that is not pinned its name, and an icon of its own when its window has none (Store apps'
    /// frames).
    fn dress(&mut self, window: Window, identity: &AppIdentity, window_icon: Option<IconRef>) {
        if self.board.pin_of(&identity.key).is_some() {
            return;
        }
        let look = self.board.look(&identity.key);
        let named = look.is_some();
        let needs_icon = window_icon.is_none() && identity.settled && look.is_none_or(|look| look.icon.is_none());
        if named && !needs_icon {
            return;
        }
        let name = match look {
            Some(look) => look.name.clone(),
            None => tasks::app_name(identity),
        };
        let icon = if needs_icon { tasks::app_icon(&tasks::launch_target(identity)) } else { None };
        if let Some(old) = self.board.set_look(&identity.key, Look { name, icon }) {
            self.bury(window, Grave::Icon(old));
        }
    }

    fn send(&mut self, window: Window) {
        let state = self.board.state();
        for icon in self.board.prune_looks() {
            self.bury(window, Grave::Icon(icon));
        }
        if self.force || self.sent.as_ref() != Some(&state) {
            self.force = false;
            self.sink.send(Event::Tasks(state.clone()));
            self.sent = Some(state);
        }
    }

    fn command(&mut self, window: Window, command: ServiceCommand) {
        match command {
            ServiceCommand::TaskLaunch(key) => self.launch(&key),
            ServiceCommand::TaskPin(key, true) => self.pin(window, &key),
            ServiceCommand::TaskPin(key, false) => {
                if self.board.unpin(&key) {
                    self.save();
                }
            }
            ServiceCommand::TaskMove(key, to) => {
                if self.board.move_app(&key, to) == Some(true) {
                    self.save();
                }
            }
            ServiceCommand::TaskClose(key) => {
                let windows: Vec<WindowId> =
                    self.board.app_windows(&key).iter().map(|w| WindowId::from_raw(w.id)).collect();
                tasks::close_all(&windows);
            }
            ServiceCommand::TaskNumber { number, new } => self.number(number, new),
            ServiceCommand::TaskJumpList(key) => self.read_jump_list(window, key),
            ServiceCommand::TaskJump(id) => self.jump(id),
            ServiceCommand::Refresh => {
                self.force = true;
                self.look(window, Vec::new(), false);
            }
            // Other services' commands never come here.
            _ => {}
        }
    }

    /// What starts an app: its pin's target, else what started its windows.
    fn target(&self, key: &str) -> Option<String> {
        if let Some(pin) = self.board.pin_of(key) {
            return Some(pin.target.clone());
        }
        let windows = self.board.app_windows(key);
        windows.first().map(|w| tasks::launch_target(&w.identity)).filter(|target| !target.is_empty())
    }

    fn launch(&self, key: &str) {
        let Some(target) = self.target(key) else { return };
        if let Err(error) = tasks::launch(&target) {
            eprintln!("mochi: cannot start {target}: {error}");
        }
    }

    /// Pins a running app: through the Start menu when it knows the app's AppUserModelID, else its program.
    fn pin(&mut self, window: Window, key: &str) {
        if self.board.pin_of(key).is_some() {
            return;
        }
        let identity = match self.board.app_windows(key).first() {
            Some(w) => w.identity.clone(),
            None => return,
        };
        let target = tasks::launch_target(&identity);
        if target.is_empty() {
            return;
        }
        let look = self.board.look(key).cloned().unwrap_or_default();
        let name = Some(look.name).filter(|name| !name.is_empty()).unwrap_or_else(|| tasks::app_name(&identity));
        let exe = (!identity.exe.is_empty()).then(|| identity.exe.to_lowercase());
        let icon = look.icon.or_else(|| tasks::app_icon(&target));
        self.board.pin(Pin { key: key.to_string(), target, name: name.clone(), exe });
        if let Some(old) = self.board.set_look(key, Look { name, icon }) {
            self.bury(window, Grave::Icon(old));
        }
        self.save();
    }

    fn save(&self) {
        if let Some(path) = &self.path
            && let Err(error) = pins::save(path, self.board.pins())
        {
            eprintln!("mochi: cannot save taskbar pins: {error}");
        }
    }

    fn number(&mut self, number: u8, new: bool) {
        let front = toplevel::foreground().map(WindowId::raw);
        match self.board.number(number, new, front) {
            Some(NumberAction::Launch(key)) => {
                self.launch(&key);
                self.started = Some(Started { key, front: toplevel::foreground(), at: Instant::now() });
            }
            Some(NumberAction::Front(id)) => {
                if !tiles::switch_to(WindowId::from_raw(id)) {
                    eprintln!("mochi: Windows kept Win+{number}'s window from the front");
                }
            }
            Some(NumberAction::Minimise(id)) => toplevel::minimise(WindowId::from_raw(id)),
            None => {}
        }
    }

    /// Hands taskband news to the board; true when the state changed.
    fn taskband(&mut self, window: Window, news: TaskbandNews) -> bool {
        match news {
            TaskbandNews::ProgressState { window: id, state } => self.board.set_progress_state(id, state),
            TaskbandNews::ProgressValue { window: id, value } => self.board.set_progress_value(id, value),
            TaskbandNews::Overlay { window: id, icon } => {
                if let Some(old) = self.board.set_overlay(id, icon) {
                    self.bury(window, Grave::Icon(old));
                }
            }
            TaskbandNews::OverlayText { window: id, text } => self.board.set_overlay_text(id, text),
            TaskbandNews::Icon(_) | TaskbandNews::ExplorerRestarted => return false,
        }
        true
    }

    /// Reads an app's jump list on a thread of its own.
    fn read_jump_list(&mut self, window: Window, key: String) {
        let (aumid, exe) = match self.board.app_windows(&key).first() {
            Some(w) => (w.identity.aumid.clone(), w.identity.exe.clone()),
            None => {
                let Some(pin) = self.board.pin_of(&key) else { return };
                // Keys are AppUserModelIDs or programs' paths.
                let program = key.contains('\\');
                let exe = pin.exe.clone().or_else(|| program.then(|| key.clone())).unwrap_or_default();
                ((!program).then(|| key.clone()), exe)
            }
        };
        self.readers.retain(|reader| !reader.is_finished());
        let notes = Notes(self.tx.clone(), window.waker());
        let reader = std::thread::Builder::new().name("mochi-tasks-jumplist".into()).spawn(move || {
            let groups = jumplist::read(aumid.as_deref(), &exe);
            notes.post(Note::JumpList { key, groups });
        });
        match reader {
            Ok(reader) => self.readers.push(reader),
            Err(error) => eprintln!("mochi: cannot read a jump list: {error}"),
        }
    }

    /// Numbers a jump list's entries for `tasks.jump`, keeps it to open them, and sends it.
    fn jump_list_read(&mut self, window: Window, key: String, groups: Vec<JumpGroup>) {
        let first = self.next_jump_id;
        let mut id = first;
        let categories = groups
            .iter()
            .map(|group| JumpCategory {
                name: group.name.clone(),
                items: group
                    .entries
                    .iter()
                    .map(|entry| {
                        let item = JumpItem { id, title: entry.title.clone(), icon: entry.icon };
                        id += 1;
                        item
                    })
                    .collect(),
            })
            .collect();
        self.next_jump_id = id;
        if let Some((_, old)) = self.jump_list.replace((first, groups)) {
            self.bury(window, Grave::JumpList { _groups: old });
        }
        self.sink.send(Event::JumpList(JumpList { app: key, categories }));
    }

    fn jump(&self, id: u64) {
        let Some((first, groups)) = &self.jump_list else { return };
        let Some(index) = id.checked_sub(*first) else { return };
        let Some(entry) = groups.iter().flat_map(|group| &group.entries).nth(index as usize) else { return };
        if let Err(error) = entry.open() {
            eprintln!("mochi: cannot open jump list entry {}: {error}", entry.title);
        }
    }

    fn bury(&mut self, window: Window, grave: Grave) {
        if self.graves.is_empty() {
            window.set_timer(SWEEP_TIMER, SWEEP_EVERY_MS);
        }
        self.graves.push((Instant::now(), grave));
    }

    fn sweep(&mut self, window: Window) {
        self.graves.retain(|(buried, _)| buried.elapsed() < GRAVE_DELAY);
        if self.graves.is_empty() {
            window.kill_timer(SWEEP_TIMER);
        }
    }
}

impl Drop for Run {
    fn drop(&mut self) {
        for icon in self.board.take_icons() {
            icons::destroy(icon);
        }
        for reader in self.readers.drain(..) {
            let _ = reader.join();
        }
    }
}

/// The program behind a pin's target, in lower case: the target itself, or what its shortcut starts.
fn program_of(target: &str) -> Option<String> {
    let path = Path::new(target);
    let extension = path.extension()?.to_string_lossy().to_lowercase();
    let program = match extension.as_str() {
        "exe" => target.to_string(),
        "lnk" => tasks::read_link(path)?.target,
        _ => return None,
    };
    (!program.is_empty()).then(|| program.to_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::Receiver;

    /// Waits for a state that passes `check`, returning it.
    fn wait_for(rx: &Receiver<Event>, what: &str, check: impl Fn(&TasksState) -> bool) -> TasksState {
        let end = Instant::now() + Duration::from_secs(10);
        while let Some(left) = end.checked_duration_since(Instant::now()) {
            match rx.recv_timeout(left) {
                Ok(Event::Tasks(state)) if check(&state) => return state,
                Ok(_) => {}
                Err(_) => break,
            }
        }
        panic!("no state with {what}");
    }

    #[test]
    fn tasks_service_follows_a_window_and_keeps_pins() {
        let dir = std::env::temp_dir().join(format!("mochi-tasks-service-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("tasks.txt");
        let (tx, rx) = mpsc::channel();
        let options = Options { numbers: false, progress: false, path: Some(path.clone()), import: false, own: true };
        let service = start_with(move || options, Sink::detached(tx));
        wait_for(&rx, "a first state", |_| true);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "", "nothing imported");

        // The window lives on a thread with a message loop: reading a title of this process's own window sends it
        // WM_GETTEXT, which a thread waiting on a channel would never answer.
        let title = format!("Mochi tasks service test {}", std::process::id());
        let (made, waker) = mpsc::channel();
        let shown = title.clone();
        let owner = std::thread::spawn(move || {
            let spec = WindowSpec { title: &shown, kind: WindowKind::Normal, rect: Rect::new(120, 120, 300, 200) };
            let window = Window::create(&spec, |window, event| {
                if event == WindowEvent::Wake {
                    window.destroy();
                    mochi_windows::window::quit();
                }
            })
            .unwrap();
            window.show();
            made.send(window.waker()).unwrap();
            mochi_windows::window::run_message_loop();
        });
        let test_window = waker.recv().unwrap();
        let key = std::env::current_exe().unwrap().to_string_lossy().to_lowercase();
        let has_window = |state: &TasksState| {
            state.apps.iter().any(|app| app.key == key && app.windows.iter().any(|w| w.title == title))
        };
        wait_for(&rx, "the test window", has_window);

        service.command(ServiceCommand::TaskPin(key.clone(), true));
        wait_for(&rx, "the app pinned", |state| state.apps.first().is_some_and(|app| app.key == key && app.pinned));
        let saved = std::fs::read_to_string(&path).unwrap();
        assert!(saved.starts_with(&format!("{key}\t")), "{saved}");

        test_window.wake();
        owner.join().unwrap();
        let state = wait_for(&rx, "the pin without windows", |state| {
            state.apps.iter().any(|app| app.key == key && app.pinned && app.windows.is_empty())
        });
        assert!(!has_window(&state));

        service.command(ServiceCommand::TaskPin(key.clone(), false));
        wait_for(&rx, "the app gone", |state| state.apps.iter().all(|app| app.key != key));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "");
        drop(service);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
