//! The Tune, install, uninstall and release roles: Mochi's own windows for settings and setup, and the maintainer's
//! signing tools.

use std::path::Path;
use std::process::ExitCode;

use mochi_core::config::Config;
use mochi_glaze::Theme;
use mochi_windows::{colours, system};

use crate::args::ReleaseCommand;
use crate::paths;
use crate::theme::{SystemColours, theme};

/// Whether an executable with this file name (without extension) is the setup program: `MochiShellSetup`,
/// `mochi-setup` and the like install when started without arguments.
pub fn is_setup_name(stem: &str) -> bool {
    stem.to_ascii_lowercase().ends_with("setup")
}

/// The theme the user's mochi.toml asks for, or the default one when it is missing or broken.
fn current_theme() -> Theme {
    let config = paths::config()
        .ok()
        .and_then(|path| std::fs::read_to_string(path).ok())
        .and_then(|text| Config::parse(&text).ok())
        .unwrap_or_default();
    let system = SystemColours { dark: colours::dark_mode(), accent: colours::accent(), wallpaper: None };
    theme(&config.glaze, &system, system::animations_enabled())
}

pub fn tune() -> crate::Result {
    mochi_fresh::crash::install("tune");
    mochi_tune::run_tune(paths::config()?, current_theme())?;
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
    }
    Ok(ExitCode::SUCCESS)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn setup_names() {
        for name in ["MochiShellSetup", "mochi-setup", "SETUP"] {
            assert!(is_setup_name(name), "{name}");
        }
        for name in ["mochi", "setup-mochi", "MochiShellSetup (1)"] {
            assert!(!is_setup_name(name), "{name}");
        }
    }
}
