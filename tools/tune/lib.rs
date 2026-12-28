//! Mochi Tune: the settings window (its own process, `mochi tune`), and the setup and uninstall windows.

mod dropdown;
mod edits;
mod fields;
mod kit;
mod settings;
mod setup;

pub use settings::{ThemeFor, samples};

use std::path::PathBuf;

use mochi_glaze::Theme;
use mochi_windows::toplevel;

use crate::kit::Spec;

// Tune's sections scroll; its sidebar and the setup's steps fit the smallest size too (see the layout tests).
const TUNE: Spec = Spec { title: "Mochi Tune", width: 980.0, height: 720.0, min_width: 780.0, min_height: 600.0 };
const SETUP: Spec =
    Spec { title: "Install Mochi Shell", width: 520.0, height: 300.0, min_width: 520.0, min_height: 260.0 };
const UNINSTALL: Spec =
    Spec { title: "Uninstall Mochi Shell", width: 520.0, height: 260.0, min_width: 520.0, min_height: 220.0 };

/// mochi.toml's `text` with the flavour `name` chosen, as Tune writes it, or why it cannot be.
pub fn choose_flavour(text: &str, name: &str) -> Result<String, String> {
    edits::apply(text, &edits::flavour(name))
}

/// Between things in these windows, DIPs. The user's `[glaze] gap` is for pills on a Bar, and may be 0.
const GAP: f32 = 6.0;

/// Runs the settings window for `config` (mochi.toml) until it is closed. A second Tune brings the first to the
/// front instead.
pub fn run_tune(config: PathBuf, mut theme: Theme, themes: ThemeFor) -> Result<(), String> {
    if let Some(open) = toplevel::find_by_title(TUNE.title) {
        toplevel::bring_to_front(open);
        return Ok(());
    }
    // Keep Tune's fixed sidebar and rows usable even at the shell's largest text and gaps.
    theme.font_size = theme.font_size.min(13.0);
    theme.gap = GAP;
    kit::run(&TUNE, theme, settings::Settings::new(config, mochi_windows::locale::names(), themes))
}

/// Runs the setup window: Install (with "Start Mochi when I sign in"), then Start Mochi. With `update`, installs at
/// once without asking (an update the user already chose in Tune) and starts the shell again.
pub fn run_setup(update: bool, theme: Theme) -> Result<(), String> {
    let theme = Theme { gap: GAP, ..theme };
    kit::run(&SETUP, theme, setup::Setup::new(update))
}

/// Runs the uninstall window: "Keep my settings", then Uninstall.
pub fn run_uninstall(theme: Theme) -> Result<(), String> {
    kit::run(&UNINSTALL, theme, setup::Uninstall::new())
}
