//! The run role: sends one command to the running shell over the local command pipe.

use std::process::ExitCode;

use mochi_core::command::{Invocation, is_command};

pub fn run(line: &str) -> crate::Result {
    let invocation = Invocation::parse(line);
    if !is_command(&invocation.name) {
        return Err(format!("'{}' is not a command; `mochi commands` lists them", invocation.name).into());
    }
    let reply = mochi_services::send_command(line)?;
    println!("{reply}");
    Ok(ExitCode::SUCCESS)
}

/// The commands role: every command and every kind of Bit, for scripts and shortcuts.
pub fn list() -> crate::Result {
    use mochi_core::command::{BIT_COMMANDS, BUILT_IN};
    println!("commands:");
    for (name, about) in BUILT_IN.iter().chain(mochi_core::panel::COMMANDS) {
        println!("  {name:<22} {about}");
    }
    for (suffix, about) in BIT_COMMANDS {
        println!("  {:<22} {about}", format!("bit.<id>.{suffix}"));
    }
    println!("\nBits:");
    for kind in mochi_bits::KINDS {
        println!("  {:<20} {}", kind.name, kind.summary);
    }
    Ok(ExitCode::SUCCESS)
}
