//! The Tune, install, uninstall and release roles: Mochi's own windows for settings and setup, and the maintainer's
//! signing tools.

use std::path::Path;
use std::process::ExitCode;

use mochi_core::config::{Config, GlazeConfig};
use mochi_glaze::Theme;
use mochi_windows::{colours, system};

use crate::args::ReleaseCommand;
use crate::paths;
use crate::theme::{SystemColours, theme};

/// Whether an executable with this file name (without extension) is the setup program: `MochiShellSetup`,
/// `mochi-setup` and the like install when started without arguments. Browsers add ` (1)` when there is one already;
/// taken for the shell, it would run from the downloads and install nothing.
pub fn is_setup_name(stem: &str) -> bool {
    let number = |c: char| c.is_ascii_digit() || matches!(c, ' ' | '(' | ')');
    stem.trim_end_matches(number).to_ascii_lowercase().ends_with("setup")
}

/// Windows' colours as Mochi's own windows use them; the wallpaper's is not looked for.
fn system_colours() -> SystemColours {
    SystemColours { dark: colours::dark_mode(), accent: colours::accent(), wallpaper: None }
}

/// The theme the user's mochi.toml asks for, its flavour included, or the default one when it is missing or broken.
fn current_theme() -> Theme {
    let glaze = paths::config()
        .ok()
        .and_then(|path| std::fs::read_to_string(path).ok())
        .filter(|text| Config::parse(text).is_ok())
        .and_then(|text| Config::with_profiles(&text, &[]).ok())
        .map(|(config, _)| config.glaze)
        .unwrap_or_default();
    theme(&glaze, &system_colours(), system::animations_enabled())
}

pub fn tune() -> crate::Result {
    mochi_fresh::crash::install("tune");
    let system = system_colours();
    let themes =
        Box::new(move |glaze: &GlazeConfig, wallpaper| theme(glaze, &SystemColours { wallpaper, ..system }, false));
    mochi_tune::run_tune(paths::config()?, current_theme(), themes)?;
    Ok(ExitCode::SUCCESS)
}

pub fn install(update: bool) -> crate::Result {
    mochi_fresh::crash::install("install");
    mochi_tune::run_setup(update, current_theme())?;
    Ok(ExitCode::SUCCESS)
}

pub fn uninstall() -> crate::Result {
    mochi_tune::run_uninstall(current_theme())?;
    Ok(ExitCode::SUCCESS)
}

pub fn release(command: ReleaseCommand) -> crate::Result {
    match command {
        ReleaseCommand::Keygen => println!("{}", mochi_fresh::release::keygen()?),
        ReleaseCommand::Sign(file) => println!("{}", mochi_fresh::release::sign(Path::new(&file))?.display()),
        ReleaseCommand::CopyKey => {
            mochi_fresh::release::copy_key()?;
            println!("The private update key is on the clipboard. Paste it into the secret, then copy something else.");
        }
    }
    Ok(ExitCode::SUCCESS)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn setup_names() {
        for name in ["MochiShellSetup", "mochi-setup", "SETUP", "MochiShellSetup (1)", "MochiShellSetup(12)"] {
            assert!(is_setup_name(name), "{name}");
        }
        for name in ["mochi", "setup-mochi", "mochi (1)"] {
            assert!(!is_setup_name(name), "{name}");
        }
    }
}
