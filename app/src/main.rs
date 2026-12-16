//! mochi.exe: reads the command line and runs the chosen role in this process.

mod args;
mod paths;
mod roles;
mod taskbar_guard;
mod theme;

use std::process::ExitCode;

use args::Role;

pub type Result<T = ExitCode> = std::result::Result<T, Box<dyn std::error::Error>>;

fn main() -> ExitCode {
    let role = match args::parse(std::env::args().skip(1)) {
        Ok(role) => role,
        Err(error) => {
            eprintln!("mochi: {error}\n\n{}", args::USAGE);
            return ExitCode::from(2);
        }
    };
    let result = match role {
        Role::Shell(options) => roles::shell::run(options),
        Role::Blob(options) => roles::blob::run(options),
        Role::Run(line) => roles::run::run(&line),
        Role::Commands => roles::run::list(),
        Role::Render(options) => roles::render::run(options),
        Role::Keys(options) => roles::keys::run(options),
        Role::Taskbar(command) => roles::taskbar::run(command),
        Role::CrashTest { runs } => roles::crash_test::run(runs),
        Role::Previews(options) => roles::previews::run(options),
        Role::Elevated(options) => roles::elevated::run(options),
        Role::Bounce { watch } => roles::bounce::run(watch),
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
