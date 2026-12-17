//! The taskbar without Windows: pins and windows grouped into apps in the order shown, moves, pins, progress and
//! badges, and what Win+number does.

use std::collections::{HashMap, HashSet};

use mochi_core::events::{IconRef, ProgressState, TaskApp, TaskProgress, TaskWindow, TasksState};
use mochi_windows::tasks::AppIdentity;

/// An app kept on the taskbar, as `tasks.txt` stores it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Pin {
    pub key: String,
    /// What starts it: a shortcut, `shell:AppsFolder\<AUMID>` or a program.
    pub target: String,
    pub name: String,
    /// The program behind it in lower case, when known (not stored): windows of that program that carry no
    /// AppUserModelID join a pin keyed by one, as they do on Windows' taskbar.
    pub exe: Option<String>,
}

/// One window with a button.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Win {
    pub id: isize,
    pub title: String,
    pub icon: Option<IconRef>,
    pub minimised: bool,
    pub identity: AppIdentity,
    pub flashing: bool,
    /// When it was last active: higher is more recent, 0 never.
    pub used: u64,
    /// When it was first seen, which orders the apps that are not pinned and the windows Win+number cycles.
    pub seen: u64,
}

/// How an app looks when its windows do not say: its name, and an icon Mochi owns.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Look {
    pub name: String,
    pub icon: Option<IconRef>,
}

#[derive(Clone, Debug, Default, PartialEq)]
struct Overlay {
    icon: Option<IconRef>,
    text: String,
}

/// What Win+number does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum NumberAction {
    /// Start the app (by key).
    Launch(String),
    /// Bring this window to the front.
    Front(isize),
    Minimise(isize),
}

#[derive(Default)]
pub(crate) struct Board {
    pins: Vec<Pin>,
    /// Apps that are not pinned, in the order shown; only those with windows once `settle` ran.
    others: Vec<String>,
    windows: Vec<Win>,
    looks: HashMap<String, Look>,
    active: Option<isize>,
    progress: HashMap<isize, TaskProgress>,
    overlays: HashMap<isize, Overlay>,
    /// What a replaced window leaves to the window replacing it: (used, seen, flashing).
    carried: HashMap<isize, (u64, u64, bool)>,
    clock: u64,
}

impl Board {
    pub(crate) fn new(pins: Vec<Pin>) -> Self {
        Self { pins, ..Self::default() }
    }

    pub(crate) fn pins(&self) -> &[Pin] {
        &self.pins
    }

    pub(crate) fn pin_of(&self, key: &str) -> Option<&Pin> {
        self.pins.iter().find(|pin| pin.key == key)
    }

    fn tick(&mut self) -> u64 {
        self.clock += 1;
        self.clock
    }

    /// The app a window shows under: a pin with its key, else a pin of its program when the window has no
    /// AppUserModelID, else its own key.
    fn group<'a>(&'a self, identity: &'a AppIdentity) -> &'a str {
        if let Some(pin) = self.pin_of(&identity.key) {
            return &pin.key;
        }
        if identity.aumid.is_none() {
            let exe = identity.exe.to_lowercase();
            if let Some(pin) = self.pins.iter().find(|pin| pin.exe.as_deref() == Some(exe.as_str())) {
                return &pin.key;
            }
        }
        &identity.key
    }

    pub(crate) fn window_mut(&mut self, id: isize) -> Option<&mut Win> {
        self.windows.iter_mut().find(|w| w.id == id)
    }

    #[cfg(test)]
    pub(crate) fn windows(&self) -> impl Iterator<Item = &Win> {
        self.windows.iter()
    }

    /// Adds a window, seen now; a window that replaced another takes its place.
    pub(crate) fn add(
        &mut self,
        id: isize,
        title: String,
        icon: Option<IconRef>,
        minimised: bool,
        identity: AppIdentity,
    ) {
        let (used, seen, flashing) = match self.carried.remove(&id) {
            Some(carried) => carried,
            None => (0, self.tick(), false),
        };
        self.windows.push(Win { id, title, icon, minimised, identity, flashing, used, seen });
    }

    /// Marks a window as used now without making it the active one, for the order found at start.
    pub(crate) fn touch(&mut self, id: isize) {
        let now = self.tick();
        if let Some(window) = self.window_mut(id) {
            window.used = now;
        }
    }

    /// Forgets every window not in `listed`, with its progress and badge; returns the badges' icons to destroy.
    pub(crate) fn retain(&mut self, listed: &HashSet<isize>) -> Vec<IconRef> {
        self.windows.retain(|w| listed.contains(&w.id));
        self.progress.retain(|id, _| listed.contains(id));
        let (kept, gone) = std::mem::take(&mut self.overlays).into_iter().partition(|(id, _)| listed.contains(id));
        self.overlays = kept;
        self.carried.retain(|id, _| listed.contains(id));
        gone.into_values().filter_map(|overlay: Overlay| overlay.icon).collect()
    }

    /// `new` takes `old`'s place: its order, its flashing, its progress and badge.
    pub(crate) fn replace(&mut self, old: isize, new: isize) {
        if let Some(window) = self.windows.iter().find(|w| w.id == old) {
            self.carried.insert(new, (window.used, window.seen, window.flashing));
        }
        if let Some(progress) = self.progress.remove(&old) {
            self.progress.insert(new, progress);
        }
        if let Some(overlay) = self.overlays.remove(&old) {
            self.overlays.insert(new, overlay);
        }
        if self.active == Some(old) {
            self.active = Some(new);
        }
    }

    /// A window came to the front (None: no window did); it stops flashing.
    pub(crate) fn activate(&mut self, id: Option<isize>) {
        self.active = id;
        let now = self.tick();
        if let Some(window) = id.and_then(|id| self.window_mut(id)) {
            window.used = now;
            window.flashing = false;
        }
    }

    /// A window asks for attention. The window in front never needs to.
    pub(crate) fn flash(&mut self, id: isize) {
        if self.active == Some(id) {
            return;
        }
        if let Some(window) = self.window_mut(id) {
            window.flashing = true;
        }
    }

    /// `ITaskbarList3::SetProgressState`; None removes the progress.
    pub(crate) fn set_progress_state(&mut self, id: isize, state: Option<ProgressState>) {
        match state {
            None => {
                self.progress.remove(&id);
            }
            Some(state) => self.progress.entry(id).or_insert(TaskProgress { state, value: 0.0 }).state = state,
        }
    }

    /// `ITaskbarList3::SetProgressValue`, which turns no progress or busy progress into normal progress.
    pub(crate) fn set_progress_value(&mut self, id: isize, value: f32) {
        let progress = self.progress.entry(id).or_insert(TaskProgress { state: ProgressState::Normal, value });
        if progress.state == ProgressState::Indeterminate {
            progress.state = ProgressState::Normal;
        }
        progress.value = value.clamp(0.0, 1.0);
    }

    /// Sets a window's overlay icon; returns the icon it replaces, to destroy.
    pub(crate) fn set_overlay(&mut self, id: isize, icon: Option<IconRef>) -> Option<IconRef> {
        let overlay = self.overlays.entry(id).or_default();
        let old = std::mem::replace(&mut overlay.icon, icon);
        if overlay.icon.is_none() {
            self.overlays.remove(&id);
        }
        old.filter(|old| Some(*old) != icon)
    }

    pub(crate) fn set_overlay_text(&mut self, id: isize, text: String) {
        if let Some(overlay) = self.overlays.get_mut(&id) {
            overlay.text = text;
        } else {
            self.overlays.insert(id, Overlay { icon: None, text });
        }
    }

    pub(crate) fn look(&self, key: &str) -> Option<&Look> {
        self.looks.get(key)
    }

    /// Sets how an app looks; returns the icon it replaces, to destroy.
    pub(crate) fn set_look(&mut self, key: &str, look: Look) -> Option<IconRef> {
        let new = look.icon;
        self.looks.insert(key.to_string(), look).and_then(|old| old.icon).filter(|old| Some(*old) != new)
    }

    /// Brings the order of apps that are not pinned up to date: apps without windows leave, new apps join at the
    /// end in the order their first window was seen.
    fn settle(&mut self) {
        let mut seen: Vec<(u64, String)> = self
            .windows
            .iter()
            .map(|w| (w.seen, self.group(&w.identity).to_string()))
            .filter(|(_, key)| self.pin_of(key).is_none())
            .collect();
        seen.sort();
        let running: HashSet<&str> = seen.iter().map(|(_, key)| key.as_str()).collect();
        self.others.retain(|key| running.contains(key.as_str()));
        for (_, key) in seen {
            if !self.others.contains(&key) {
                self.others.push(key);
            }
        }
    }

    /// Every app's key in the order shown.
    pub(crate) fn order(&mut self) -> Vec<String> {
        self.settle();
        self.pins.iter().map(|pin| pin.key.clone()).chain(self.others.iter().cloned()).collect()
    }

    /// An app's windows, the most recently active first.
    pub(crate) fn app_windows(&self, key: &str) -> Vec<&Win> {
        let mut windows: Vec<&Win> = self.windows.iter().filter(|w| self.group(&w.identity) == key).collect();
        windows.sort_by(|a, b| b.used.cmp(&a.used).then(a.seen.cmp(&b.seen)));
        windows
    }

    /// Forgets how apps that are gone looked; returns their icons, to destroy.
    pub(crate) fn prune_looks(&mut self) -> Vec<IconRef> {
        let shown: HashSet<String> = self.order().into_iter().collect();
        let (kept, gone) = std::mem::take(&mut self.looks).into_iter().partition(|(key, _)| shown.contains(key));
        self.looks = kept;
        gone.into_values().filter_map(|look: Look| look.icon).collect()
    }

    /// Every icon the board holds that Mochi owns (looks and badges), leaving it without them, to destroy.
    pub(crate) fn take_icons(&mut self) -> Vec<IconRef> {
        let looks = self.looks.values_mut().filter_map(|look| look.icon.take());
        let badges = self.overlays.values_mut().filter_map(|overlay| overlay.icon.take());
        looks.chain(badges).collect()
    }

    pub(crate) fn state(&mut self) -> TasksState {
        let apps = self
            .order()
            .into_iter()
            .map(|key| {
                let pin = self.pin_of(&key);
                let look = self.looks.get(&key);
                let windows: Vec<TaskWindow> = self
                    .app_windows(&key)
                    .into_iter()
                    .map(|w| TaskWindow {
                        id: w.id,
                        title: w.title.clone(),
                        icon: w.icon,
                        active: self.active == Some(w.id),
                        minimised: w.minimised,
                        flashing: w.flashing,
                        progress: self.progress.get(&w.id).copied(),
                        badge: self.overlays.get(&w.id).and_then(|o| o.icon.map(|icon| (icon, o.text.clone()))),
                    })
                    .collect();
                let name = pin
                    .map(|pin| pin.name.clone())
                    .filter(|name| !name.is_empty())
                    .or_else(|| look.map(|look| look.name.clone()).filter(|name| !name.is_empty()))
                    .unwrap_or_else(|| key.clone());
                let icon = windows.iter().find_map(|w| w.icon).or_else(|| look.and_then(|look| look.icon));
                TaskApp { name, icon, pinned: pin.is_some(), windows, key }
            })
            .collect();
        TasksState { apps }
    }

    /// Shows an app at `to` (0 is first) among the apps shown, keeping pins first. Returns whether pins moved
    /// (which is kept), Some(false) when an app that is not pinned moved (for this run only), None for no app.
    pub(crate) fn move_app(&mut self, key: &str, to: usize) -> Option<bool> {
        self.settle();
        if let Some(from) = self.pins.iter().position(|pin| pin.key == key) {
            let pin = self.pins.remove(from);
            let to = to.min(self.pins.len());
            self.pins.insert(to, pin);
            return Some(from != to);
        }
        let from = self.others.iter().position(|other| other == key)?;
        let other = self.others.remove(from);
        let to = to.saturating_sub(self.pins.len()).min(self.others.len());
        self.others.insert(to, other);
        Some(false)
    }

    /// Keeps an app on the taskbar, after the other pins; false when it already is.
    pub(crate) fn pin(&mut self, pin: Pin) -> bool {
        if self.pin_of(&pin.key).is_some() {
            return false;
        }
        self.others.retain(|other| *other != pin.key);
        self.pins.push(pin);
        true
    }

    /// Stops keeping an app; while it runs it stays first among the others. False when it was not pinned.
    pub(crate) fn unpin(&mut self, key: &str) -> bool {
        let Some(at) = self.pins.iter().position(|pin| pin.key == key) else { return false };
        self.pins.remove(at);
        self.others.insert(0, key.to_string());
        true
    }

    /// What Win+`number` does (1 to 10) with `front` in front: start the app when asked for a new one or when it
    /// has no windows; with one of its windows in front, minimise it when it is the only one, else bring the next
    /// one (in the order they were first seen) forward; else bring its most recent window forward.
    pub(crate) fn number(&mut self, number: u8, new: bool, front: Option<isize>) -> Option<NumberAction> {
        let key = self.order().into_iter().nth(usize::from(number).checked_sub(1)?)?;
        let windows = self.app_windows(&key);
        if new || windows.is_empty() {
            return Some(NumberAction::Launch(key));
        }
        let Some(front) = front.filter(|front| windows.iter().any(|w| w.id == *front)) else {
            return Some(NumberAction::Front(windows[0].id));
        };
        if windows.len() == 1 {
            return Some(NumberAction::Minimise(front));
        }
        let mut cycle = windows;
        cycle.sort_by_key(|w| w.seen);
        let at = cycle.iter().position(|w| w.id == front).unwrap_or(0);
        Some(NumberAction::Front(cycle[(at + 1) % cycle.len()].id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn exe(name: &str) -> AppIdentity {
        AppIdentity::new(None, format!(r"C:\Apps\{name}.exe"), true)
    }

    fn store(aumid: &str) -> AppIdentity {
        AppIdentity::new(Some(aumid.into()), r"C:\Program Files\WindowsApps\x.exe".into(), true)
    }

    fn pin(key: &str, exe: Option<&str>) -> Pin {
        Pin { key: key.into(), target: format!("{key}.lnk"), name: format!("{key} pin"), exe: exe.map(String::from) }
    }

    fn add(board: &mut Board, id: isize, identity: AppIdentity) {
        board.add(id, format!("window {id}"), None, false, identity);
    }

    fn shown(board: &mut Board) -> Vec<(String, Vec<isize>)> {
        board.state().apps.into_iter().map(|app| (app.key, app.windows.iter().map(|w| w.id).collect())).collect()
    }

    fn keyed(list: &[(&str, &[isize])]) -> Vec<(String, Vec<isize>)> {
        list.iter().map(|(key, ids)| (key.to_string(), ids.to_vec())).collect()
    }

    #[test]
    fn tasks_group_windows_pins_first() {
        let mut board = Board::new(vec![pin("Chrome", Some(r"c:\apps\chrome.exe")), pin(r"c:\apps\code.exe", None)]);
        add(&mut board, 1, exe("Terminal"));
        add(&mut board, 2, exe("Code"));
        add(&mut board, 3, store("Microsoft.WindowsCalculator!App"));
        add(&mut board, 4, exe("Chrome")); // no AUMID: joins the Chrome pin through its program
        add(&mut board, 5, AppIdentity::new(Some("Chrome.Profile2".into()), r"C:\Apps\chrome.exe".into(), true));
        add(&mut board, 6, exe("Terminal"));
        assert_eq!(
            shown(&mut board),
            keyed(&[
                ("Chrome", &[4]),
                (r"c:\apps\code.exe", &[2]),
                (r"c:\apps\terminal.exe", &[1, 6]),
                ("Microsoft.WindowsCalculator!App", &[3]),
                ("Chrome.Profile2", &[5]),
            ])
        );

        // Windows come most recently active first; activation ends flashing.
        board.flash(1);
        board.activate(Some(6));
        board.activate(Some(1));
        let state = board.state();
        let terminal = &state.apps[2];
        assert_eq!(
            terminal.windows.iter().map(|w| (w.id, w.active, w.flashing)).collect::<Vec<_>>(),
            [(1, true, false), (6, false, false)]
        );
        assert_eq!(terminal.name, r"c:\apps\terminal.exe", "the key when nothing better is known");
        assert!(state.apps[0].pinned && !terminal.pinned);
        assert_eq!(state.apps[0].name, "Chrome pin");

        // An app whose windows all closed leaves; pins stay without windows.
        board.retain(&HashSet::from([1, 3, 5, 6]));
        assert_eq!(
            shown(&mut board),
            keyed(&[
                ("Chrome", &[]),
                (r"c:\apps\code.exe", &[]),
                (r"c:\apps\terminal.exe", &[1, 6]),
                ("Microsoft.WindowsCalculator!App", &[3]),
                ("Chrome.Profile2", &[5]),
            ])
        );
        // Starting again puts it at the end.
        add(&mut board, 7, exe("Code"));
        add(&mut board, 8, exe("Paint"));
        let order: Vec<String> = board.order();
        assert_eq!(order[5..], [r"c:\apps\paint.exe".to_string()]);
    }

    #[test]
    fn tasks_flash_only_windows_not_in_front() {
        let mut board = Board::new(Vec::new());
        add(&mut board, 1, exe("A"));
        add(&mut board, 2, exe("A"));
        board.activate(Some(1));
        board.flash(1);
        board.flash(2);
        let flashing: Vec<_> = board.windows().map(|w| (w.id, w.flashing)).collect();
        assert_eq!(flashing, [(1, false), (2, true)]);
        board.activate(None);
        board.flash(1);
        assert!(board.windows().all(|w| w.flashing));
    }

    #[test]
    fn tasks_move_keeps_pins_first() {
        let mut board = Board::new(vec![pin("A", None), pin("B", None), pin("C", None)]);
        add(&mut board, 1, store("X"));
        add(&mut board, 2, store("Y"));
        add(&mut board, 3, store("Z"));
        let order = |board: &mut Board| board.order().join(" ");
        assert_eq!(order(&mut board), "A B C X Y Z");
        assert_eq!(board.move_app("A", 2), Some(true), "pins moved are kept");
        assert_eq!(order(&mut board), "B C A X Y Z");
        assert_eq!(board.move_app("B", 9), Some(true), "pins stay among pins");
        assert_eq!(order(&mut board), "C A B X Y Z");
        assert_eq!(board.move_app("C", 0), Some(false), "no move");
        assert_eq!(board.move_app("Z", 0), Some(false), "others never go before pins");
        assert_eq!(order(&mut board), "C A B Z X Y");
        assert_eq!(board.move_app("Z", 4), Some(false));
        assert_eq!(order(&mut board), "C A B X Z Y");
        assert_eq!(board.move_app("nothing", 0), None);

        // Pinning a running app puts it after the pins; unpinning a running app puts it first among the others.
        assert!(board.pin(pin("Y", None)));
        assert!(!board.pin(pin("Y", None)));
        assert_eq!(order(&mut board), "C A B Y X Z");
        assert!(board.unpin("A"));
        assert!(board.unpin("Y"));
        assert!(!board.unpin("Y"));
        assert_eq!(order(&mut board), "C B Y X Z", "A has no windows, so it leaves");
    }

    #[test]
    fn tasks_number_decisions() {
        let mut board = Board::new(vec![pin("P", None)]);
        add(&mut board, 1, store("One"));
        add(&mut board, 2, store("Many"));
        add(&mut board, 3, store("Many"));
        add(&mut board, 4, store("Many"));
        board.activate(Some(3));
        board.activate(Some(1));
        use NumberAction::*;
        let cases: &[(u8, bool, Option<isize>, Option<NumberAction>)] = &[
            // A pin without windows starts; so does any app with `new`.
            (1, false, None, Some(Launch("P".into()))),
            (2, true, Some(1), Some(Launch("One".into()))),
            // Not in front: its most recent window comes forward.
            (2, false, Some(3), Some(Front(1))),
            (3, false, Some(1), Some(Front(3))),
            (3, false, None, Some(Front(3))),
            // In front: the only window minimises; with several, the next in the order first seen comes forward.
            (2, false, Some(1), Some(Minimise(1))),
            (3, false, Some(3), Some(Front(4))),
            (3, false, Some(4), Some(Front(2))),
            (3, false, Some(2), Some(Front(3))),
            // Past the last app, and Win+0 (10) with fewer apps: nothing.
            (4, false, None, None),
            (10, false, None, None),
            (0, false, None, None),
        ];
        for (number, new, front, expected) in cases {
            assert_eq!(&board.number(*number, *new, *front), expected, "Win+{number} new {new} front {front:?}");
        }
    }

    #[test]
    fn tasks_progress_badges_and_replacements() {
        let icon = |handle| IconRef { handle, serial: handle as u64 };
        let mut board = Board::new(Vec::new());
        add(&mut board, 1, exe("A"));
        board.set_progress_value(1, 0.4);
        board.set_overlay_text(1, "3 unread".into());
        assert_eq!(board.set_overlay(1, Some(icon(10))), None);
        let window = |board: &mut Board| board.state().apps[0].windows[0].clone();
        assert_eq!(window(&mut board).progress, Some(TaskProgress { state: ProgressState::Normal, value: 0.4 }));
        assert_eq!(window(&mut board).badge, Some((icon(10), "3 unread".into())));
        assert_eq!(board.set_overlay(1, Some(icon(11))), Some(icon(10)), "the replaced copy is handed back");

        board.set_progress_state(1, Some(ProgressState::Indeterminate));
        board.set_progress_value(1, 2.0);
        assert_eq!(window(&mut board).progress, Some(TaskProgress { state: ProgressState::Normal, value: 1.0 }));
        board.set_progress_state(1, Some(ProgressState::Error));
        assert_eq!(window(&mut board).progress.map(|p| p.state), Some(ProgressState::Error));

        // A ghost replacing a hung window keeps its place, progress and badge.
        add(&mut board, 2, exe("A"));
        board.activate(Some(1));
        board.flash(2);
        board.replace(2, 9);
        board.replace(1, 8);
        // The next look finds the new windows in place of the old ones.
        let gone = board.retain(&HashSet::from([8, 9]));
        assert!(gone.is_empty(), "replaced badges move rather than go");
        add(&mut board, 9, exe("A"));
        add(&mut board, 8, exe("A"));
        let windows = board.state().apps[0].windows.clone();
        assert_eq!(
            windows.iter().map(|w| (w.id, w.active, w.flashing)).collect::<Vec<_>>(),
            [(8, true, false), (9, false, true)]
        );
        assert_eq!(windows[0].badge, Some((icon(11), "3 unread".into())));

        board.set_progress_state(8, None);
        assert_eq!(window(&mut board).progress, None);
        assert_eq!(board.set_overlay(8, None), Some(icon(11)));
        assert_eq!(window(&mut board).badge, None);
        board.set_overlay(9, Some(icon(12)));
        assert_eq!(board.retain(&HashSet::from([8])), [icon(12)], "a closed window's badge is handed back");
    }

    #[test]
    fn tasks_forget_looks_of_apps_gone() {
        let mut board = Board::new(vec![pin("P", None)]);
        add(&mut board, 1, store("A"));
        let icon = |handle| Some(IconRef { handle, serial: 1 });
        board.set_look("P", Look { name: "P".into(), icon: icon(1) });
        board.set_look("A", Look { name: "A".into(), icon: icon(2) });
        assert_eq!(board.set_look("A", Look { name: "A".into(), icon: icon(3) }), icon(2));
        assert!(board.prune_looks().is_empty());
        board.retain(&HashSet::new());
        assert_eq!(board.prune_looks(), [icon(3).unwrap()]);
        assert!(board.look("P").is_some());
    }
}
