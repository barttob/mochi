//! What the window Bit's buttons do to a window, as commands carrying its id.

use mochi_core::command::{Action, Invocation};
use mochi_core::events::WindowSummary;

/// `window.<verb> <id>`.
pub fn action(verb: &str, window: &WindowSummary) -> Action {
    Action::Command(Invocation::with_arg(format!("window.{verb}"), window.id.to_string()))
}

/// The tooltip: the full title, then the app on its own line.
pub fn tooltip(window: Option<&WindowSummary>) -> String {
    match window {
        None => "Desktop".into(),
        Some(w) if w.app.is_empty() => w.title.clone(),
        Some(w) if w.title.is_empty() => w.app.clone(),
        Some(w) => format!("{}\n{}", w.title, w.app),
    }
}

/// What the Bar shows as the window's name: its title, or the app when the title is empty.
pub fn label(window: &WindowSummary) -> &str {
    if window.title.trim().is_empty() { &window.app } else { &window.title }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn window(title: &str, app: &str) -> WindowSummary {
        WindowSummary { id: 42, title: title.into(), app: app.into(), icon: None, maximised: false, topmost: false }
    }

    #[test]
    fn actions_carry_the_id() {
        assert_eq!(action("close", &window("a", "b")), Action::Command(Invocation::with_arg("window.close", "42")));
    }

    #[test]
    fn labels_and_tooltips() {
        assert_eq!(label(&window(" ", "Code")), "Code");
        assert_eq!(tooltip(Some(&window("main.rs", "Code"))), "main.rs\nCode");
        assert_eq!(tooltip(Some(&window("", "Code"))), "Code");
        assert_eq!(tooltip(None), "Desktop");
    }
}
