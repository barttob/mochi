//! The crash test: hide the taskbar in a child process, crash it, and check that Bounce brings the taskbar back.

use std::io::{BufRead, BufReader};
use std::process::{Command, ExitCode, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

use mochi_windows::taskbar;

use crate::paths;
use crate::taskbar_guard;

const RESTORE_LIMIT: Duration = Duration::from_secs(5);
const POLL: Duration = Duration::from_millis(20);

#[derive(Clone, Copy, Debug)]
enum Crash {
    /// TerminateProcess from outside: no code of the victim runs.
    Kill,
    /// A panic on the interface thread, which aborts the process.
    Panic,
}

pub fn run(runs: u32) -> crate::Result {
    if !taskbar::exists() || !taskbar::is_visible() {
        return Err("the taskbar must be running and shown; try `mochi taskbar restore`".into());
    }
    let state = paths::taskbar_state()?;
    let original = taskbar::auto_hide();
    let exe = std::env::current_exe()?;
    println!("auto-hide before: {original}");

    let mut passed = 0;
    for run in 1..=runs {
        let crash = if run % 2 == 1 { Crash::Kill } else { Crash::Panic };
        let mut command = Command::new(&exe);
        command.args(["taskbar", "hold"]).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
        if let Crash::Panic = crash {
            command.args(["--panic-after-ms", "300"]);
        }
        let mut child = command.spawn()?;
        let mut line = String::new();
        BufReader::new(child.stdout.take().ok_or("no child output")?).read_line(&mut line)?;
        let was_hidden = line.trim() == "hidden" && !taskbar::is_visible();
        if let Crash::Kill = crash {
            child.kill()?;
        }
        let status = child.wait()?;

        let name = format!("{crash:?}");
        let ended = Instant::now();
        let restored = loop {
            if taskbar::is_visible() && taskbar::auto_hide() == original && !state.exists() {
                break Some(ended.elapsed());
            }
            if ended.elapsed() > RESTORE_LIMIT {
                break None;
            }
            sleep(POLL);
        };
        match (was_hidden, restored) {
            (true, Some(after)) => {
                passed += 1;
                println!("run {run:>2}/{runs} {name:<5}: back {:>4} ms after exit ({status})", after.as_millis());
            }
            (false, _) => println!("run {run:>2}/{runs} {name:<5}: FAIL, taskbar was never hidden (said {line:?})"),
            (true, None) => {
                println!("run {run:>2}/{runs} {name:<5}: FAIL, taskbar not back within {RESTORE_LIMIT:?}");
                taskbar_guard::restore(&state)?;
                taskbar::show();
            }
        }
        // Give Explorer a moment before hiding again.
        sleep(Duration::from_millis(300));
    }
    println!("{passed}/{runs} crashes: taskbar came back");
    Ok(if passed == runs { ExitCode::SUCCESS } else { ExitCode::FAILURE })
}
