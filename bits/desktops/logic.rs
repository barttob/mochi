//! What a dot and the wheel do.

use mochi_core::command::{Action, Invocation};
use mochi_core::desktops::Desktops;

/// Shows the desktop a dot stands for, by its number; None for the one shown.
pub fn action(state: &Desktops, key: &str) -> Option<Action> {
    let steps = state.steps_to(key.parse().ok()?)?;
    (steps != 0).then(|| Action::Command(Invocation::with_arg("desktops.switch", key)))
}

/// Away from the user goes to the left, as it goes up a list.
pub fn wheel(state: &Desktops, steps: i32) -> Option<Action> {
    if steps > 0 {
        (state.current > 0).then(|| Action::command("desktops.previous"))
    } else {
        (steps < 0 && state.current + 1 < state.list.len()).then(|| Action::command("desktops.next"))
    }
}
