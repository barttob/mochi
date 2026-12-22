//! The Snap Bit's words.

use mochi_core::events::WorkspaceSummary;

pub fn windows(count: usize) -> String {
    if count == 1 { "1 window".into() } else { format!("{count} windows") }
}

pub fn tooltip(sets: &[WorkspaceSummary]) -> String {
    match sets.len() {
        0 => "Snap: save the open windows as a set".into(),
        1 => "Snap: 1 saved set of windows".into(),
        count => format!("Snap: {count} saved sets of windows"),
    }
}
