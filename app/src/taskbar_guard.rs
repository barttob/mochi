//! Hides the taskbar for as long as the guard lives, with Bounce watching in case this process dies first.
//!
//! Order matters: Bounce is watching before the state is saved, and the state is on disk before anything changes,
//! so there is no moment where a crash leaves the taskbar hidden with nobody able to bring it back.

use std::fs;
use std::io::{BufRead, BufReader};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

use mochi_core::taskbar::{Owner, SavedTaskbar};
use mochi_windows::{process, taskbar};

use crate::paths;

const DETACHED_PROCESS: u32 = 0x0000_0008;
const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;

pub struct TaskbarGuard {
    state: PathBuf,
    bounce: Child,
    keeper: Option<taskbar::Keeper>,
}

impl TaskbarGuard {
    /// Hides the taskbar. Must be called on a thread that runs a message loop.
    pub fn hide() -> crate::Result<Self> {
        if !taskbar::exists() {
            return Err("the Windows taskbar is not running".into());
        }
        let state = paths::taskbar_state()?;
        restore_leftover(&state)?;
        let bounce = spawn_bounce()?;
        let pid = std::process::id();
        let saved =
            SavedTaskbar { auto_hide: taskbar::auto_hide(), owner: Owner { pid, started: process::start_time(pid)? } };
        let temporary = state.with_extension("tmp");
        fs::write(&temporary, saved.to_text())?;
        fs::rename(&temporary, &state)?;

        // Auto-hide hands the reserved screen space back to other windows; hiding removes the bar itself.
        taskbar::set_auto_hide(true);
        taskbar::hide();
        let keeper = taskbar::Keeper::start()?;
        Ok(Self { state, bounce, keeper: Some(keeper) })
    }
}

impl Drop for TaskbarGuard {
    fn drop(&mut self) {
        drop(self.keeper.take());
        if let Err(error) = restore(&self.state) {
            eprintln!("mochi: restoring the taskbar: {error}");
        }
        // The taskbar is back; Bounce has nothing left to do.
        let _ = self.bounce.kill();
        let _ = self.bounce.wait();
    }
}

/// Starts Bounce and waits until it holds a handle on this process.
fn spawn_bounce() -> crate::Result<Child> {
    let exe = std::env::current_exe()?;
    let spawn = |flags| {
        Command::new(&exe)
            .args(["bounce", "--watch", &std::process::id().to_string()])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .creation_flags(flags)
            .spawn()
    };
    // Leave this process's job if allowed, so whoever started us cannot take Bounce down with us.
    let flags = DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP;
    let mut bounce = spawn(flags | CREATE_BREAKAWAY_FROM_JOB).or_else(|_| spawn(flags))?;
    let mut line = String::new();
    BufReader::new(bounce.stdout.take().ok_or("Bounce has no output")?).read_line(&mut line)?;
    if line.trim() != "watching" {
        let _ = bounce.kill();
        return Err(format!("Bounce did not start (said {:?})", line.trim()).into());
    }
    Ok(bounce)
}

/// Restores the taskbar from a state file left by a process that is no longer running.
fn restore_leftover(state: &Path) -> crate::Result<()> {
    let Ok(text) = fs::read_to_string(state) else { return Ok(()) };
    if let Ok(saved) = SavedTaskbar::parse(&text)
        && process::is_running(saved.owner.pid, saved.owner.started)
    {
        return Err(format!("Mochi process {} already has the taskbar hidden", saved.owner.pid).into());
    }
    restore(state)?;
    Ok(())
}

/// Puts the taskbar back as saved in `state` and removes the file. Returns false when there was nothing saved.
/// A damaged file still brings the taskbar back; only the auto-hide setting is then left as it is.
pub fn restore(state: &Path) -> crate::Result<bool> {
    let text = match fs::read_to_string(state) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(error.into()),
    };
    let saved = SavedTaskbar::parse(&text);
    if let Ok(saved) = &saved {
        taskbar::set_auto_hide(saved.auto_hide);
    }
    taskbar::show();
    match saved {
        Ok(_) => fs::remove_file(state)?,
        Err(error) => {
            fs::rename(state, state.with_extension("broken"))?;
            return Err(format!("{} is damaged ({error}); the taskbar is shown again", state.display()).into());
        }
    }
    Ok(true)
}
