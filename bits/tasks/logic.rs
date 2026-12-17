//! What a task button shows under its icon, how it is tinted and named, and what clicks on it do.

use mochi_core::command::{Action, Invocation};
use mochi_core::events::{ProgressState, TaskApp, TaskProgress};
use mochi_ui::ItemState;
use mochi_ui::Tone;

use crate::bit::{Click, Response};

/// Item keys of the popovers: an app's windows, and its jump list with Pin and Close.
pub const WINDOWS: &str = "windows:";
pub const MENU: &str = "menu:";

/// The thin mark under an app's icon.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mark {
    /// Pinned, not running.
    None,
    Running,
    /// One of its windows is in front.
    Active,
    /// A window shows progress: how full, in which tone.
    Progress {
        value: f32,
        tone: Tone,
    },
}

pub fn mark(app: &TaskApp) -> Mark {
    if let Some(progress) = app.windows.iter().find_map(|w| w.progress) {
        let (value, tone) = progress_look(progress);
        return Mark::Progress { value, tone };
    }
    match app.windows.as_slice() {
        [] => Mark::None,
        windows if windows.iter().any(|w| w.active) => Mark::Active,
        _ => Mark::Running,
    }
}

/// Normal is the accent, paused and busy are muted, errors warn; busy without an amount shows full.
fn progress_look(progress: TaskProgress) -> (f32, Tone) {
    match progress.state {
        ProgressState::Normal => (progress.value.clamp(0.0, 1.0), Tone::Normal),
        ProgressState::Paused => (progress.value.clamp(0.0, 1.0), Tone::Muted),
        ProgressState::Error => (progress.value.clamp(0.0, 1.0), Tone::Warning),
        ProgressState::Indeterminate => (1.0, Tone::Muted),
    }
}

/// Attention wins over being in front: a flashing window wants a look even when another of the app's is active.
pub fn item_state(app: &TaskApp) -> ItemState {
    if app.windows.iter().any(|w| w.flashing) {
        ItemState::Attention
    } else if app.windows.iter().any(|w| w.active) {
        ItemState::Active
    } else {
        ItemState::Plain
    }
}

/// What a screen reader says: the name, then how many windows.
pub fn label(app: &TaskApp) -> String {
    match app.windows.len() {
        0 => app.name.clone(),
        1 => format!("{}, 1 window", app.name),
        n => format!("{}, {n} windows", app.name),
    }
}

/// Left starts, brings up the one window, or lists several; right opens the jump list; middle starts another.
pub fn click(app: &TaskApp, click: Click) -> Response {
    match click {
        Click::Left => match app.windows.as_slice() {
            [] => Response::Do(launch(&app.key)),
            [window] => Response::Do(activate(window.id)),
            _ => Response::OpenItem { key: format!("{WINDOWS}{}", app.key), fetch: None },
        },
        Click::Right => Response::OpenItem {
            key: format!("{MENU}{}", app.key),
            fetch: Some(Action::Command(Invocation::with_arg("tasks.jumplist", &app.key))),
        },
        Click::Middle => Response::Do(launch(&app.key)),
    }
}

pub fn activate(window: isize) -> Action {
    Action::Command(Invocation::with_arg("tasks.activate", window.to_string()))
}

pub fn launch(key: &str) -> Action {
    Action::Command(Invocation::with_arg("tasks.launch", key))
}

pub fn pin(key: &str, pinned: bool) -> Action {
    Action::Command(Invocation::with_arg(if pinned { "tasks.unpin" } else { "tasks.pin" }, key))
}

pub fn close_all(key: &str) -> Action {
    Action::Command(Invocation::with_arg("tasks.close", key))
}

pub fn close_window(window: isize) -> Action {
    Action::Command(Invocation::with_arg("window.close", window.to_string()))
}

pub fn jump(id: u64) -> Action {
    Action::Command(Invocation::with_arg("tasks.jump", id.to_string()))
}

/// `tasks.move <position> <key>`, the position 1-based; the key last as it may hold spaces.
pub fn moved(key: &str, to: usize) -> Action {
    Action::Command(Invocation::with_arg("tasks.move", format!("{} {key}", to + 1)))
}

#[cfg(test)]
mod tests {
    use mochi_core::events::TaskWindow;

    use super::*;

    fn window(id: isize) -> TaskWindow {
        TaskWindow {
            id,
            title: format!("window {id}"),
            icon: None,
            active: false,
            minimised: false,
            flashing: false,
            progress: None,
            badge: None,
        }
    }

    fn app(windows: Vec<TaskWindow>) -> TaskApp {
        TaskApp { key: "c:\\apps\\my app.exe".into(), name: "My App".into(), icon: None, pinned: true, windows }
    }

    fn command(name: &str, arg: &str) -> Action {
        Action::Command(Invocation::with_arg(name, arg))
    }

    #[test]
    fn marks_and_tints_follow_the_windows() {
        let pinned = app(vec![]);
        assert_eq!((mark(&pinned), item_state(&pinned)), (Mark::None, ItemState::Plain));
        let running = app(vec![window(1)]);
        assert_eq!((mark(&running), item_state(&running)), (Mark::Running, ItemState::Plain));
        let active = app(vec![window(1), TaskWindow { active: true, ..window(2) }]);
        assert_eq!((mark(&active), item_state(&active)), (Mark::Active, ItemState::Active));
        let flashing = app(vec![TaskWindow { active: true, ..window(1) }, TaskWindow { flashing: true, ..window(2) }]);
        assert_eq!((mark(&flashing), item_state(&flashing)), (Mark::Active, ItemState::Attention));
    }

    #[test]
    fn progress_tone_follows_its_state() {
        let with = |state, value| {
            mark(&app(vec![window(1), TaskWindow { progress: Some(TaskProgress { state, value }), ..window(2) }]))
        };
        assert_eq!(with(ProgressState::Normal, 0.4), Mark::Progress { value: 0.4, tone: Tone::Normal });
        assert_eq!(with(ProgressState::Paused, 0.5), Mark::Progress { value: 0.5, tone: Tone::Muted });
        assert_eq!(with(ProgressState::Error, 1.5), Mark::Progress { value: 1.0, tone: Tone::Warning });
        assert_eq!(with(ProgressState::Indeterminate, 0.0), Mark::Progress { value: 1.0, tone: Tone::Muted });
    }

    #[test]
    fn clicks_by_window_count() {
        let key = "c:\\apps\\my app.exe";
        let launch = Response::Do(command("tasks.launch", key));
        let jump_list = Response::OpenItem { key: format!("menu:{key}"), fetch: Some(command("tasks.jumplist", key)) };
        let none = app(vec![]);
        let one = app(vec![window(7)]);
        let two = app(vec![window(7), window(8)]);
        assert_eq!(click(&none, Click::Left), launch);
        assert_eq!(click(&one, Click::Left), Response::Do(command("tasks.activate", "7")));
        assert_eq!(click(&two, Click::Left), Response::OpenItem { key: format!("windows:{key}"), fetch: None });
        for app in [&none, &one, &two] {
            assert_eq!(click(app, Click::Right), jump_list);
            assert_eq!(click(app, Click::Middle), launch);
        }
    }

    #[test]
    fn labels_count_windows_and_moves_put_the_key_last() {
        assert_eq!(label(&app(vec![])), "My App");
        assert_eq!(label(&app(vec![window(1)])), "My App, 1 window");
        assert_eq!(label(&app(vec![window(1), window(2)])), "My App, 2 windows");
        assert_eq!(moved("c:\\apps\\my app.exe", 0), command("tasks.move", "1 c:\\apps\\my app.exe"));
        assert_eq!(pin("k", false), command("tasks.pin", "k"));
        assert_eq!(pin("k", true), command("tasks.unpin", "k"));
    }
}
