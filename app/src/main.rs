//! mochi.exe: reads the command line and runs the chosen role in this process.
//!
//! A windowed program, so the shell, Tune and setup never show a console; started from a terminal, its output
//! goes back to that terminal.

#![windows_subsystem = "windows"]

mod args;
mod paths;
mod roles;
mod taskbar_guard;
mod theme;

use std::process::ExitCode;

use args::Role;

pub type Result<T = ExitCode> = std::result::Result<T, Box<dyn std::error::Error>>;

fn main() -> ExitCode {
    mochi_windows::system::attach_parent_console();
    let mut arguments: Vec<String> = std::env::args().skip(1).collect();
    // MochiShellSetup.exe, double-clicked: install.
    let stem = std::env::current_exe().ok().and_then(|exe| exe.file_stem().map(|s| s.to_string_lossy().into_owned()));
    if arguments.is_empty() && stem.is_some_and(|stem| roles::fresh::is_setup_name(&stem)) {
        arguments.push("install".into());
    }
    let role = match args::parse(arguments) {
        Ok(role) => role,
        Err(error) => {
            eprintln!("mochi: {error}\n\n{}", args::USAGE);
            return ExitCode::from(2);
        }
    };
    let result = match role {
        Role::Shell(options) => roles::shell::run(options),
        Role::Tune => roles::fresh::tune(),
        Role::Install { update } => roles::fresh::install(update),
        Role::Uninstall => roles::fresh::uninstall(),
        Role::Release(command) => roles::fresh::release(command),
        Role::Identity(command) => roles::identity::run(command),
        Role::Ask { request, json } => roles::run::ask(&request, json),
        Role::Commands { json } => roles::run::list(json),
        Role::ClaudeStatus { passthrough } => {
            mochi_services::claude_status(std::io::stdin().lock(), std::io::stdout().lock(), passthrough)
                .map(|()| ExitCode::SUCCESS)
                .map_err(Into::into)
        }
        Role::Render(options) => roles::render::run(options),
        Role::Keys(options) => roles::keys::run(options),
        Role::Taskbar(command) => roles::taskbar::run(command),
        Role::CrashTest { runs } => roles::crash_test::run(runs),
        Role::Previews(options) => roles::previews::run(options),
        Role::Elevated(options) => roles::elevated::run(options),
        Role::Bounce { watch } => roles::bounce::run(watch),
        Role::MoveWindow { window, desktop } => roles::move_window::run(window, &desktop),
        Role::ModHost => mochi_windows::fence::host().map(|()| ExitCode::SUCCESS).map_err(Into::into),
        Role::Dummy { index } => roles::dummy::run(index),
        Role::Help => {
            println!("{}", args::USAGE);
            Ok(ExitCode::SUCCESS)
        }
    };
    result.unwrap_or_else(|error| {
        eprintln!("mochi: {error}");
        ExitCode::FAILURE
    })
}
