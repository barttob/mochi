//! The Poke roles: ask the running shell something (`run`, `open`, `flavour`, `profile`) and print what came of it, as
//! text or as JSON; and `commands`, which lists every command.

use std::process::ExitCode;

use mochi_core::command::{BIT_COMMANDS, BUILT_IN};
use mochi_core::json::Json;
use mochi_core::poke::{self, Request};

/// With `json`, the answer goes to standard output even when it is a failure; the exit code says which it is.
pub fn ask(request: &Request, json: bool) -> crate::Result {
    let reply = request.check().and_then(|()| mochi_services::ask(request));
    if json {
        println!("{}", poke::reply_json(&reply));
        return Ok(if reply.is_ok() { ExitCode::SUCCESS } else { ExitCode::FAILURE });
    }
    println!("{}", poke::plain(&reply?));
    Ok(ExitCode::SUCCESS)
}

/// The commands role: every command and every kind of Bit, for scripts and shortcuts.
pub fn list(json: bool) -> crate::Result {
    let bit_commands = BIT_COMMANDS.iter().map(|(suffix, about)| (format!("bit.<id>.{suffix}"), *about));
    let commands = BUILT_IN
        .iter()
        .chain(mochi_core::panel::COMMANDS)
        .map(|(name, about)| (name.to_string(), *about))
        .chain(bit_commands);
    if json {
        let entry = |name: &str, about: &str| poke::object([("name", poke::text(name)), ("about", poke::text(about))]);
        let bits = mochi_bits::KINDS.iter().map(|kind| entry(kind.name, kind.summary)).collect();
        let fields = vec![
            ("commands".into(), Json::Array(commands.map(|(name, about)| entry(&name, about)).collect())),
            ("bits".into(), Json::Array(bits)),
        ];
        println!("{}", poke::reply_json(&Ok(fields)));
        return Ok(ExitCode::SUCCESS);
    }
    println!("commands:");
    for (name, about) in commands {
        println!("  {name:<22} {about}");
    }
    println!("\nBits:");
    for kind in mochi_bits::KINDS {
        println!("  {:<20} {}", kind.name, kind.summary);
    }
    Ok(ExitCode::SUCCESS)
}
