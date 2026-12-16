//! The taskbar role: show the taskbar's state, put it back, or hide it until Ctrl+C (or a deliberate crash).

use std::process::ExitCode;

use mochi_core::geometry::Rect;
use mochi_windows::window::{self, Window, WindowEvent, WindowKind, WindowSpec};
use mochi_windows::{system, taskbar};

use crate::args::TaskbarCommand;
use crate::paths;
use crate::taskbar_guard::{self, TaskbarGuard};

const CRASH_TIMER: usize = 1;

pub fn run(command: TaskbarCommand) -> crate::Result {
    match command {
        TaskbarCommand::Status => {
            let state = paths::taskbar_state()?;
            println!("running:   {}", taskbar::exists());
            println!("visible:   {}", taskbar::is_visible());
            println!("auto-hide: {}", taskbar::auto_hide());
            match std::fs::read_to_string(&state) {
                Ok(text) => println!("saved by Mochi ({}):\n{text}", state.display()),
                Err(_) => println!("nothing saved by Mochi"),
            }
        }
        TaskbarCommand::Restore => {
            if !taskbar_guard::restore(&paths::taskbar_state()?)? {
                taskbar::show();
                println!("nothing was saved; the taskbar is shown");
            } else {
                println!("taskbar restored");
            }
        }
        TaskbarCommand::Hold { panic_after_ms } => {
            system::quit_on_console_close(window::current_thread_id());
            let guard = TaskbarGuard::hide()?;
            let _crash = match panic_after_ms {
                Some(ms) => {
                    let spec =
                        WindowSpec { title: "Mochi crash timer", kind: WindowKind::Hidden, rect: Rect::default() };
                    let window = Window::create(&spec, |_, event| {
                        if event == WindowEvent::Timer(CRASH_TIMER) {
                            panic!("crashing on purpose (taskbar hold --panic-after-ms)");
                        }
                    })?;
                    window.set_timer(CRASH_TIMER, ms);
                    Some(window)
                }
                None => None,
            };
            println!("hidden");
            window::run_message_loop();
            drop(guard);
            println!("restored");
        }
    }
    Ok(ExitCode::SUCCESS)
}
