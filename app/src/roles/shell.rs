//! The shell role: the Blob at the top of the main screen, opened by click or by tapping Win.
//!
//! One interface thread that never waits: the keyboard hook runs on its own thread and hands shortcuts over
//! through a channel plus a wake-up message, and Windows runs every animation.

use std::cell::RefCell;
use std::process::ExitCode;
use std::rc::Rc;
use std::sync::mpsc;

use mochi_core::geometry::Rect;
use mochi_core::keys::{KeyPolicy, Shortcut};
use mochi_glaze::Glaze;
use mochi_ui::blob::{self, BlobState};
use mochi_windows::composition::{self, Compositor, Glass, Shape};
use mochi_windows::keyboard::{HookEvent, KeyboardHook};
use mochi_windows::window::{self, Window, WindowEvent, WindowKind, WindowSpec};
use mochi_windows::{process, system};

use crate::args::ShellOptions;
use crate::taskbar_guard::TaskbarGuard;

const CYCLE_TIMER: usize = 1;
const EXIT_TIMER: usize = 2;
const ESCAPE: u16 = 0x1B;

struct Blob {
    window: Window,
    glass: Glass,
    glaze: Glaze,
    state: BlobState,
    scale: f32,
    animate: bool,
}

impl Blob {
    /// Sizes the window for the screen it is on and puts the Blob in place without animating.
    fn layout(&mut self) -> mochi_windows::Result<()> {
        self.scale = self.window.dpi() as f32 / 96.0;
        let host = blob::host_rect(self.window.monitor_rect(), &self.glaze.blob, self.scale);
        self.window.set_rect(host)?;
        let (x, y) = blob::anchor(host, &self.glaze.blob, self.scale);
        self.glass.set_anchor(x, y)?;
        self.glass.set(self.shape())
    }

    fn toggle(&mut self) -> mochi_windows::Result<()> {
        self.state = self.state.toggled();
        if !self.animate {
            return self.glass.set(self.shape());
        }
        let spring = match self.state {
            BlobState::Open => self.glaze.motion.open,
            BlobState::Rest => self.glaze.motion.close,
        };
        self.glass.spring_to(self.shape(), spring)
    }

    fn shape(&self) -> Shape {
        let f = blob::frame(self.state, &self.glaze.blob, self.scale);
        Shape { width: f.width, height: f.height, radius: f.radius }
    }
}

pub fn run(options: ShellOptions) -> crate::Result {
    system::quit_on_console_close(window::current_thread_id());
    let taskbar = options.hide_taskbar.then(TaskbarGuard::hide).transpose()?;

    let compositor = Compositor::for_current_thread()?;
    let (keys_tx, keys_rx) = mpsc::channel::<HookEvent>();
    let blob: Rc<RefCell<Option<Blob>>> = Rc::default();
    let handler_blob = blob.clone();
    let monitor = system::primary_monitor();
    let spec =
        WindowSpec { title: "Mochi Blob", kind: WindowKind::Overlay, rect: Rect::new(monitor.x, monitor.y, 1, 1) };
    let window = Window::create(&spec, move |window, event| {
        let mut slot = handler_blob.borrow_mut();
        let Some(blob) = slot.as_mut() else { return };
        let result = match event {
            WindowEvent::LeftClick | WindowEvent::Timer(CYCLE_TIMER) => blob.toggle(),
            WindowEvent::Key(ESCAPE) if blob.state == BlobState::Open => blob.toggle(),
            WindowEvent::DpiChanged { .. } | WindowEvent::DisplayChanged => blob.layout(),
            WindowEvent::Wake => {
                let mut result = Ok(());
                for event in keys_rx.try_iter() {
                    println!("keys: {event:?}");
                    if event == HookEvent::Shortcut(Shortcut::WinTap) {
                        result = result.and(blob.toggle());
                    }
                }
                result
            }
            WindowEvent::RightClick | WindowEvent::CloseRequested | WindowEvent::Timer(EXIT_TIMER) => {
                // Destroying from inside the handler does not deliver `Destroyed` to it, so quit here.
                window.destroy();
                window::quit();
                Ok(())
            }
            WindowEvent::Destroyed => {
                window::quit();
                Ok(())
            }
            _ => Ok(()),
        };
        if let Err(error) = result {
            eprintln!("mochi: blob: {error}");
        }
    })?;

    let glaze = Glaze::MOCHI;
    let glass = Glass::new(&compositor, &window, glaze.tint)?;
    let animate = system::animations_enabled();
    let mut state = Blob { window, glass, glaze, state: BlobState::Rest, scale: 1.0, animate };
    state.layout()?;
    *blob.borrow_mut() = Some(state);
    window.show();

    let hook = if options.keys {
        let waker = window.waker();
        Some(KeyboardHook::start(KeyPolicy { catch_win: true, catch_alt_tab: false }, move |event| {
            if keys_tx.send(event).is_ok() {
                waker.wake();
            }
        })?)
    } else {
        None
    };
    if let Some(ms) = options.cycle_ms {
        window.set_timer(CYCLE_TIMER, ms);
    }
    if let Some(ms) = options.exit_after_ms {
        window.set_timer(EXIT_TIMER, ms);
    }
    composition::wait_for_frame()?;
    println!(
        "ready startup_ms={} animations={} keys={} taskbar_hidden={}",
        process::uptime_ms(),
        animate,
        hook.is_some(),
        taskbar.is_some()
    );

    window::run_message_loop();
    drop(hook);
    drop(blob.borrow_mut().take());
    drop(taskbar);
    Ok(ExitCode::SUCCESS)
}
