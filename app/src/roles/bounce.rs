//! Bounce: a second process that waits for Mochi to end and puts the taskbar back if Mochi could not.

use std::fs;
use std::io::Write;
use std::process::ExitCode;
use std::time::Instant;

use mochi_core::taskbar::SavedTaskbar;
use mochi_windows::process::Watch;

use crate::paths;
use crate::taskbar_guard;

pub fn run(watch: u32) -> crate::Result {
    // Opening the handle first means even an instant crash after "watching" is seen.
    let handle = Watch::open(watch);
    let mut stdout = std::io::stdout();
    writeln!(stdout, "watching")?;
    stdout.flush()?;
    match &handle {
        Ok(handle) => handle.wait(),
        Err(error) => paths::log_bounce(&format!("pid {watch}: could not watch ({error}); checking at once")),
    }

    let started = Instant::now();
    let state = paths::taskbar_state()?;
    let Ok(text) = fs::read_to_string(&state) else {
        // Mochi restored the taskbar itself.
        return Ok(ExitCode::SUCCESS);
    };
    // Only restore what the watched process saved; a newer Mochi may own the file by now.
    if SavedTaskbar::parse(&text).is_ok_and(|saved| saved.owner.pid != watch) {
        return Ok(ExitCode::SUCCESS);
    }
    let outcome = taskbar_guard::restore(&state);
    let ms = started.elapsed().as_millis();
    match &outcome {
        Ok(_) => paths::log_bounce(&format!("pid {watch} ended without restoring the taskbar; restored in {ms} ms")),
        Err(error) => paths::log_bounce(&format!("pid {watch} ended; restore failed after {ms} ms: {error}")),
    }
    outcome.map(|_| ExitCode::SUCCESS)
}
