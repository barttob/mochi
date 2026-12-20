//! What the window Bit's buttons do to a window, as commands carrying its id.

use mochi_core::command::{Action, Invocation};
use mochi_core::events::WindowSummary;

/// `window.<verb> <id>`.
pub fn action(verb: &str, window: &WindowSummary) -> Action {
    Action::Command(Invocation::with_arg(format!("window.{verb}"), window.id.to_string()))
}

/// The tooltip: the full title, then the app on its own line.
pub fn tooltip(window: Option<&WindowSummary>) -> String {
    let Some(window) = window else { return "Desktop".into() };
    let mut text = label(window).to_owned();
    let app = window.app.trim();
    if !app.is_empty() && app != text {
        text.push('\n');
        text.push_str(app);
    }
    if window.topmost {
        text.push_str("\nOn top");
    }
    text
}

/// What the Bar shows as the window's name: its title, or the app when the title is empty.
pub fn label(window: &WindowSummary) -> &str {
    match (window.title.trim(), window.app.trim()) {
        ("", "") => "Untitled window",
        ("", app) => app,
        (title, _) => title,
    }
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
        assert_eq!(tooltip(Some(&window("  ", "Code"))), "Code");
        assert_eq!(tooltip(Some(&window("Code", "Code"))), "Code");
        assert_eq!(label(&window("", "")), "Untitled window");
        assert_eq!(tooltip(None), "Desktop");
    }
}
