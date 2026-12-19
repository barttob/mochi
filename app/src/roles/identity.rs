//! The identity role: whether Mochi has package identity, registering and removing its identity package for this
//! exe's folder, and packing the unsigned package a release signs.

use std::path::Path;
use std::process::ExitCode;

use mochi_fresh::identity::{self, Outcome};
use mochi_windows::identity::has_identity;

use crate::args::IdentityCommand;

pub fn run(command: IdentityCommand) -> crate::Result {
    match command {
        IdentityCommand::Status => status()?,
        IdentityCommand::Register { package } => register(package.as_deref().map(Path::new))?,
        IdentityCommand::Remove => {
            let dir = identity::exe_dir()?;
            match identity::remove_for(&dir)? {
                0 => println!("no identity package is registered for {}", dir.display()),
                n => println!("removing {n} identity package(s) registered for {}", dir.display()),
            }
        }
        IdentityCommand::Pack(out) => {
            identity::pack(Path::new(&out))?;
            println!("{out}: unsigned {} for {}", identity::NAME, identity::PUBLISHER);
        }
    }
    Ok(ExitCode::SUCCESS)
}

fn status() -> crate::Result<()> {
    let dir = identity::exe_dir()?;
    let has = if has_identity() { "has package identity" } else { "has no package identity" };
    println!("this process:   {has}");
    println!("this build:     publisher {}", identity::PUBLISHER);
    let carries = if identity::carries_signed() { "carries a" } else { "carries no" };
    println!("                {carries} signed identity package");
    let registered = identity::registered()?;
    if registered.is_empty() {
        println!("registered:     {} is not registered for this user", identity::NAME);
    }
    for package in &registered {
        let place = package.external.as_ref().map_or("an unknown folder".to_string(), |p| p.display().to_string());
        println!("registered:     {}", package.full_name);
        println!("                version {}, for {place}", identity::version_text(package.version));
        println!("                publisher {}", package.publisher);
    }
    println!("this folder:    {}", dir.display());
    if identity::serves_folder(&registered, &dir) {
        println!("                has this build's identity package registered");
    } else {
        println!("                has no identity package registered for this build");
    }
    Ok(())
}

/// Registers the package this build carries, or `package`, for this exe's folder.
fn register(package: Option<&Path>) -> crate::Result<()> {
    let dir = identity::exe_dir()?;
    let outcome = match package {
        Some(package) => identity::register_file(package, &dir)?,
        None => identity::register_signed(&dir)?,
    };
    match outcome {
        Outcome::NoPackage => {
            return Err(concat!(
                "this build carries no signed identity package (releases made with scripts/release.ps1 -Certificate ",
                "do); give one with --package FILE.msix"
            )
            .into());
        }
        Outcome::Kept => println!("{} was already registered for {}", identity::NAME, dir.display()),
        Outcome::Registered => {
            println!("{} is registered for {}", identity::NAME, dir.display());
            println!("mochi.exe in that folder has package identity from its next start");
        }
    }
    Ok(())
}
