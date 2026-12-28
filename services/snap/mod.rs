//! The Snap service: moves windows to zones, by keyboard command or while one is dragged with Shift held, and saves
//! and reopens sets of windows (`snap.txt`).
//!
//! One thread with a hidden window and a message loop hears Windows say that a window is being moved. Until it is let
//! go, the thread looks 60 times a second at Shift and the pointer, and tells the overlay which zones to show;
//! otherwise it sleeps. It moves windows without waiting for their programs, so a hung one holds nothing up, and
//! moves each a second time shortly after, since a window that changes to a screen with another scale resizes itself.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use mochi_core::events::{Event, ServiceCommand, SnapMove, SnapNews, SnapSettings, WorkspaceSummary};
use mochi_core::geometry::Rect;
use mochi_core::keys::vk;
use mochi_core::snap::{self, Open, Saved, Shown, Workspace, Zone};
use mochi_windows::monitors::{self, Monitor};
use mochi_windows::placement::{self, MoveNews, MoveWatch};
use mochi_windows::tasks;
use mochi_windows::toplevel::{self, WindowId};
use mochi_windows::window::{self, Window, WindowEvent, WindowKind, WindowSpec};

use crate::worker::Looper;
use crate::{Service, Sink, store};

/// Looks at Shift and the pointer while a window is dragged.
const DRAG_TIMER: usize = 1;
const DRAG_MS: u32 = 16;
/// Moves windows a second time.
const AGAIN_TIMER: usize = 2;
const AGAIN_MS: u32 = 120;
/// Looks for the windows of apps being started.
const WAIT_TIMER: usize = 3;
const WAIT_MS: u32 = 400;
/// How long a started app may take to show its window.
const PATIENCE: Duration = Duration::from_secs(30);

pub(crate) struct Snap(Looper);

impl Service for Snap {
    fn command(&self, command: ServiceCommand) {
        self.0.command(command);
    }
}

pub(crate) fn start(settings: SnapSettings, sink: Sink) -> Snap {
    let file = store::state_dir().ok().map(|dir| dir.join("snap.txt"));
    Snap(Looper::spawn("mochi-snap", move |commands| {
        let drag = settings.drag;
        let run = Rc::new(RefCell::new(Run::new(settings, file, sink)));
        let on_event = run.clone();
        let spec = WindowSpec { title: "Mochi snap", kind: WindowKind::Hidden, rect: Rect::default() };
        let window = Window::create(&spec, move |window, event| {
            // Busy means a lookup further up let messages in (COM may); its timers and wakes come again.
            let Ok(mut run) = on_event.try_borrow_mut() else {
                window.waker().wake();
                return;
            };
            run.window_event(window, event, &commands);
        })
        .ok()?;
        let on_move = run.clone();
        let watch = drag.then(|| {
            MoveWatch::start(move |news| {
                if let Ok(mut run) = on_move.try_borrow_mut() {
                    run.moved(window, news);
                }
            })
        });
        Some((window, (run, watch)))
    }))
}

/// Windows of a workspace that have not shown up yet.
struct Waiting {
    windows: Vec<Saved>,
    /// Windows already put in place.
    taken: Vec<isize>,
    until: Instant,
}

struct Run {
    settings: SnapSettings,
    sink: Sink,
    file: Option<PathBuf>,
    workspaces: Vec<Workspace>,
    /// The window being dragged.
    dragged: Option<WindowId>,
    /// What the overlay shows.
    shown: Option<SnapNews>,
    /// Where windows were before Snap first moved them, and whether maximised, by handle.
    before: HashMap<isize, (Shown, Rect)>,
    /// Moves to make a second time.
    again: Vec<(WindowId, Rect, Shown)>,
    waiting: Option<Waiting>,
}

impl Run {
    fn new(settings: SnapSettings, mut file: Option<PathBuf>, sink: Sink) -> Self {
        let read = store::load(&mut file, |path| Ok(snap::parse_workspaces(&std::fs::read_to_string(path)?)));
        let run = Self {
            settings,
            sink,
            file,
            workspaces: read.unwrap_or_default(),
            dragged: None,
            shown: None,
            before: HashMap::new(),
            again: Vec::new(),
            waiting: None,
        };
        run.tell();
        run
    }

    fn tell(&self) {
        let summary = |w: &Workspace| WorkspaceSummary { name: w.name.clone(), windows: w.windows.len() };
        self.sink.send(Event::Workspaces(self.workspaces.iter().map(summary).collect()));
    }

    fn window_event(&mut self, window: Window, event: WindowEvent, commands: &Receiver<ServiceCommand>) {
        match event {
            WindowEvent::Wake => {
                while let Ok(command) = commands.try_recv() {
                    self.command(window, command);
                }
            }
            WindowEvent::Timer(DRAG_TIMER) => self.look(),
            WindowEvent::Timer(AGAIN_TIMER) => {
                window.kill_timer(AGAIN_TIMER);
                for (id, rect, shown) in std::mem::take(&mut self.again) {
                    let _ = placement::place(id, rect);
                    if shown != Shown::Normal {
                        placement::show(id, shown);
                    }
                }
            }
            WindowEvent::Timer(WAIT_TIMER) => self.wait(window),
            _ => {}
        }
    }

    fn command(&mut self, window: Window, command: ServiceCommand) {
        match command {
            ServiceCommand::SnapMove(to) => self.move_front(window, &to),
            ServiceCommand::SnapSave(name) => {
                let Some(name) = snap::clean_name(&name) else { return };
                let windows = open_windows();
                self.workspaces.retain(|workspace| workspace.name != name);
                self.workspaces.push(Workspace { name, windows });
                self.save();
            }
            ServiceCommand::SnapForget(name) => {
                let count = self.workspaces.len();
                self.workspaces.retain(|workspace| workspace.name != name.trim());
                if self.workspaces.len() == count {
                    eprintln!("mochi: no windows are saved as \"{}\"", name.trim());
                } else {
                    self.save();
                }
            }
            ServiceCommand::SnapOpen(name) => self.open(window, &name, true),
            ServiceCommand::SnapArrange(name) => self.open(window, &name, false),
            _ => {}
        }
    }

    fn save(&self) {
        if let Some(path) = &self.file
            && let Err(error) = store::write_atomically(path, snap::workspaces_text(&self.workspaces).as_bytes())
        {
            eprintln!("mochi: snap: cannot save {}: {error}", path.display());
        }
        self.tell();
    }

    /// The zones of screen `index` (0 is the main one), which is `monitor`.
    fn zones(&self, index: usize, monitor: &Monitor) -> &[Zone] {
        let own = self.settings.screens.iter().find(|(number, _)| *number == index + 1);
        own.map_or(&self.settings.zones, |(_, layout)| layout).on(monitor.rect)
    }

    fn rects(&self, index: usize, monitor: &Monitor) -> Vec<Rect> {
        let gap = (f32::from(self.settings.gap) * monitor.scale()).round() as i32;
        self.zones(index, monitor).iter().map(|zone| zone.rect(monitor.work, gap)).collect()
    }

    /// Puts a window at `rect`, now and once more when it has settled.
    fn put(&mut self, window: Window, id: WindowId, rect: Rect, shown: Shown) {
        if let Some((Shown::Maximised | Shown::Minimised, _)) = placement::placement(id) {
            placement::show(id, Shown::Normal);
        }
        match placement::place(id, rect) {
            Ok(()) => {
                self.again.retain(|(other, ..)| *other != id);
                self.again.push((id, rect, shown));
                window.set_timer(AGAIN_TIMER, AGAIN_MS);
            }
            Err(error) => eprintln!("mochi: Windows does not let Mochi move that window: {error}"),
        }
    }

    /// Moves a window into a zone, remembering where it was.
    fn snap(&mut self, window: Window, id: WindowId, rect: Rect) {
        if let Some(was) = placement::placement(id) {
            self.before.retain(|raw, _| placement::placement(WindowId::from_raw(*raw)).is_some());
            self.before.entry(id.raw()).or_insert(was);
        }
        self.put(window, id, rect, Shown::Normal);
    }

    fn move_front(&mut self, window: Window, to: &SnapMove) {
        let Some(id) = toplevel::foreground().map(toplevel::root_owner).filter(|id| tasks::is_app(*id)) else {
            return;
        };
        if *to == SnapMove::Restore {
            if let Some((shown, rect)) = self.before.remove(&id.raw()) {
                self.put(window, id, rect, shown);
            }
            return;
        }
        let screens = monitors::all();
        let own = monitors::of_window(id);
        let Some(here) = own.and_then(|own| screens.iter().position(|screen| screen.name == own.name)) else { return };
        let Some((shown, frame)) = placement::placement(id) else { return };
        // A maximised window is wherever its screen is, and in none of the zones.
        let frame = if shown == Shown::Maximised { screens[here].work } else { frame };
        let rects: Vec<Vec<Rect>> = screens.iter().enumerate().map(|(i, screen)| self.rects(i, screen)).collect();
        let zone = match to {
            SnapMove::To(dir) => snap::toward(&rects, here, frame, *dir),
            SnapMove::Next => {
                let next = snap::zone_of(&rects[here], frame).map_or(0, |zone| (zone + 1) % rects[here].len());
                Some((here, next))
            }
            SnapMove::Zone(name) => {
                let zones = self.zones(here, &screens[here]);
                let named = zones.iter().position(|zone| zone.name.eq_ignore_ascii_case(name.trim()));
                let numbered = || name.trim().parse::<usize>().ok()?.checked_sub(1);
                let zone = named.or_else(numbered).filter(|zone| *zone < rects[here].len());
                if zone.is_none() {
                    eprintln!("mochi: that screen has no zone \"{}\"", name.trim());
                }
                zone.map(|zone| (here, zone))
            }
            SnapMove::Restore => None,
        };
        if let Some((screen, zone)) = zone {
            self.snap(window, id, rects[screen][zone]);
        }
    }

    fn moved(&mut self, window: Window, news: MoveNews) {
        match news {
            MoveNews::Start(id) if !placement::resizing() && tasks::is_app(id) => {
                self.dragged = Some(id);
                window.set_timer(DRAG_TIMER, DRAG_MS);
                self.look();
            }
            MoveNews::Start(_) => {}
            MoveNews::End(id) => {
                window.kill_timer(DRAG_TIMER);
                // Shift may have been let go since the timer last looked.
                self.look();
                self.dragged = None;
                if let Some(SnapNews::Show { zones, active: Some(active), .. }) = self.shown.take() {
                    self.snap(window, id, zones[active].0);
                }
                self.sink.send(Event::Snap(SnapNews::Hide));
            }
        }
    }

    /// Shows the zones of the screen under the pointer while Shift is held, or takes them away.
    fn look(&mut self) {
        if self.dragged.is_none() {
            return;
        }
        let news = if window::key_down(vk::SHIFT) { self.under_pointer() } else { None };
        if news == self.shown {
            return;
        }
        self.sink.send(Event::Snap(news.clone().unwrap_or(SnapNews::Hide)));
        self.shown = news;
    }

    fn under_pointer(&self) -> Option<SnapNews> {
        let (x, y) = placement::pointer()?;
        let screen = monitors::at_cursor()?;
        let index = monitors::all().iter().position(|other| other.name == screen.name)?;
        let rects = self.rects(index, &screen);
        let active = snap::at(&rects, x, y);
        let names = self.zones(index, &screen).iter().map(|zone| zone.name.clone());
        Some(SnapNews::Show {
            work: screen.work,
            zones: rects.into_iter().zip(names).collect(),
            scale_percent: (screen.scale() * 100.0).round() as u32,
            active,
        })
    }

    /// Puts the windows of the workspace `name` in place, and with `start` starts the apps whose windows are missing.
    fn open(&mut self, window: Window, name: &str, start: bool) {
        let Some(workspace) = self.workspaces.iter().find(|workspace| workspace.name == name.trim()) else {
            eprintln!("mochi: no windows are saved as \"{}\"", name.trim());
            return;
        };
        let windows = workspace.windows.clone();
        self.waiting = Some(Waiting { windows, taken: Vec::new(), until: Instant::now() + PATIENCE });
        self.place_waiting(window);
        if !start {
            self.waiting = None;
        }
        let Some(waiting) = &self.waiting else { return };
        for missing in &waiting.windows {
            if let Err(error) = tasks::launch(&missing.target) {
                eprintln!("mochi: cannot start {}: {error}", missing.target);
            }
        }
        window.set_timer(WAIT_TIMER, WAIT_MS);
    }

    fn wait(&mut self, window: Window) {
        self.place_waiting(window);
        if self.waiting.as_ref().is_none_or(|waiting| Instant::now() > waiting.until) {
            self.waiting = None;
            window.kill_timer(WAIT_TIMER);
        }
    }

    /// Puts every waited-for window that is there in place; the last one ends the waiting.
    fn place_waiting(&mut self, window: Window) {
        let Some(mut waiting) = self.waiting.take() else { return };
        let screens = monitors::all();
        let found = snap::assign(&waiting.windows, &known_windows(), &waiting.taken);
        let mut missing = Vec::new();
        for (saved, id) in std::mem::take(&mut waiting.windows).into_iter().zip(found) {
            let Some(raw) = id else {
                missing.push(saved);
                continue;
            };
            waiting.taken.push(raw);
            // A screen that is gone gives its windows to the main one.
            if let Some(screen) = screens.get(saved.screen).or(screens.first()) {
                let (id, rect) = (WindowId::from_raw(raw), saved.rect(screen.work));
                // One already in place stays untouched, so a minimised one does not flash.
                let there = |(shown, now): (Shown, Rect)| shown == saved.shown && close_to(now, rect);
                if !placement::placement(id).is_some_and(there) {
                    self.put(window, id, rect, saved.shown);
                }
            }
        }
        if !missing.is_empty() {
            waiting.windows = missing;
            self.waiting = Some(waiting);
        }
    }
}

/// The same place, but for what is lost in saving shares of a screen.
fn close_to(a: Rect, b: Rect) -> bool {
    let near = |a: i32, b: i32| (a - b).abs() <= 1;
    near(a.x, b.x) && near(a.y, b.y) && near(a.width, b.width) && near(a.height, b.height)
}

/// The windows in sight. Those on a hidden workspace are Mochi Tiles' to place.
fn windows_in_sight() -> impl Iterator<Item = tasks::TaskCandidate> {
    tasks::task_windows(false).into_iter().filter(|window| window.workspace.is_none())
}

/// The windows on the desktop shown, to match with saved ones.
fn known_windows() -> Vec<Open> {
    windows_in_sight()
        .filter_map(|w| Some(Open { id: w.id.raw(), key: tasks::identity(w.id)?.key, title: w.title }))
        .collect()
}

/// The windows on the desktop shown and their places, front to back.
fn open_windows() -> Vec<Saved> {
    let screens = monitors::all();
    let describe = |candidate: tasks::TaskCandidate| {
        let identity = tasks::identity(candidate.id)?;
        let (shown, rect) = placement::placement(candidate.id)?;
        // A minimised window is on no screen; its place says which one it goes back to.
        let on = monitors::of_window(candidate.id).and_then(|m| screens.iter().position(|s| s.name == m.name));
        let holds = |m: &Monitor| {
            let (x, y) = (rect.x + rect.width / 2, rect.y + rect.height / 2);
            snap::at(&[m.rect], x, y).is_some()
        };
        let screen = on.or_else(|| screens.iter().position(holds)).unwrap_or(0);
        let work = screens.get(screen)?.work;
        let target = tasks::launch_target(&identity);
        Some(Saved::new(identity.key, target, candidate.title, screen, shown).at(rect, work))
    };
    windows_in_sight().filter_map(describe).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    #[test]
    fn workspaces_are_saved_told_and_forgotten() {
        let dir = std::env::temp_dir().join(format!("mochi-snap-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("snap.txt");
        let (tx, rx) = mpsc::channel();
        let names = || match rx.recv_timeout(Duration::from_secs(5)) {
            Ok(Event::Workspaces(all)) => all.into_iter().map(|w| w.name).collect::<Vec<_>>(),
            other => panic!("unexpected {other:?}"),
        };
        let spec = WindowSpec { title: "Mochi snap test", kind: WindowKind::Hidden, rect: Rect::default() };
        let window = Window::create(&spec, |_, _| {}).unwrap();
        let mut run = Run::new(SnapSettings::default(), Some(file.clone()), Sink::detached(tx.clone()));
        assert!(names().is_empty());
        run.command(window, ServiceCommand::SnapSave(" Work ".into()));
        assert_eq!(names(), ["Work"]);
        run.command(window, ServiceCommand::SnapSave("  ".into()));
        run.command(window, ServiceCommand::SnapForget("Other".into()));
        run.command(window, ServiceCommand::SnapSave("Home".into()));
        assert_eq!(names(), ["Work", "Home"], "a blank name saves nothing, an unknown one forgets nothing");
        run.command(window, ServiceCommand::SnapForget("Work".into()));
        assert_eq!(names(), ["Home"]);
        let kept = run.workspaces.clone();
        drop(run);
        let again = Run::new(SnapSettings::default(), Some(file), Sink::detached(tx));
        assert_eq!((names(), &again.workspaces), (vec!["Home".to_string()], &kept));
        window.destroy();
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
