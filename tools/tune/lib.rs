//! Mochi Tune: the settings window (its own process, `mochi tune`), and the setup and uninstall windows.

mod edits;
mod kit;
mod settings;
mod setup;

use std::path::PathBuf;

use mochi_glaze::Theme;
use mochi_windows::toplevel;

use crate::kit::Spec;

// Every section and step fits the smallest size too (see the layout tests), so nothing is ever cut.
const TUNE: Spec = Spec { title: "Mochi Tune", width: 860.0, height: 610.0, min_width: 720.0, min_height: 600.0 };
const SETUP: Spec =
    Spec { title: "Install Mochi Shell", width: 520.0, height: 300.0, min_width: 520.0, min_height: 260.0 };
const UNINSTALL: Spec =
    Spec { title: "Uninstall Mochi Shell", width: 520.0, height: 260.0, min_width: 520.0, min_height: 220.0 };

/// Runs the settings window for `config` (mochi.toml) until it is closed. A second Tune brings the first to the
/// front instead.
pub fn run_tune(config: PathBuf, mut theme: Theme, palette: settings::PaletteFor) -> Result<(), String> {
    if let Some(open) = toplevel::find_by_title(TUNE.title) {
        toplevel::bring_to_front(open);
        return Ok(());
    }
    // Keep Tune's fixed sidebar and segmented controls usable even at the shell's largest text and gaps.
    theme.font_size = theme.font_size.min(13.0);
    theme.gap = theme.gap.min(6.0);
    kit::run(&TUNE, theme, settings::Settings::new(config, mochi_windows::locale::names(), palette))
}

/// Runs the setup window: Install (with "Start Mochi when I sign in"), then Start Mochi. With `update`, installs at
/// once without asking (an update the user already chose in Tune) and starts the shell again.
pub fn run_setup(update: bool, theme: Theme) -> Result<(), String> {
    kit::run(&SETUP, theme, setup::Setup::new(update))
}

/// Runs the uninstall window: "Keep my settings", then Uninstall.
pub fn run_uninstall(theme: Theme) -> Result<(), String> {
    kit::run(&UNINSTALL, theme, setup::Uninstall::new())
}
