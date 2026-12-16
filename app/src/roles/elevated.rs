//! The elevated role: lists what Mochi cannot do to windows of programs running as administrator.

use std::cell::RefCell;
use std::process::ExitCode;
use std::rc::Rc;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use mochi_core::geometry::Rect;
use mochi_core::keys::{KeyPolicy, vk};
use mochi_windows::elevation::{self, TokenInfo};
use mochi_windows::keyboard::{self, KeyboardHook};
use mochi_windows::system;
use mochi_windows::toplevel::{self, AppWindow, ForegroundWatch};
use mochi_windows::window::{self, Window, WindowEvent, WindowKind, WindowSpec};

use crate::args::ElevatedOptions;

const EXIT_TIMER: usize = 1;

/// Integrity of a window's process, as text; an unreadable token means the process is more trusted than this one.
fn trust(window: &AppWindow) -> (String, bool, Option<TokenInfo>) {
    match elevation::of_process(window.pid) {
        Ok(info) => {
            (format!("{}{}", info.integrity, if info.ui_access { " +uiAccess" } else { "" }), false, Some(info))
        }
        Err(error) => (format!("unreadable ({})", error.message()), true, None),
    }
}

pub fn run(options: ElevatedOptions) -> crate::Result {
    let me = elevation::current()?;
    println!("this process: integrity {}, elevated {}, uiAccess {}", me.integrity, me.elevated, me.ui_access);
    let spec = WindowSpec { title: "Mochi elevation probe", kind: WindowKind::Hidden, rect: Rect::default() };
    let segment: Rc<RefCell<Option<(String, u64, Instant)>>> = Rc::default();
    let (tx, rx) = mpsc::channel();
    let host = Window::create(&spec, move |window, event| match event {
        WindowEvent::Wake => {
            for event in rx.try_iter() {
                let front = toplevel::foreground().map(AppWindow::of);
                let label = front.as_ref().map(|w| format!("{:?} ({})", w.title, trust(w).0)).unwrap_or_default();
                println!("  caught {event:?} while {label} was in front");
            }
        }
        WindowEvent::Timer(EXIT_TIMER) | WindowEvent::CloseRequested => {
            window.destroy();
            window::quit();
        }
        _ => {}
    })?;

    // Counts keys while an elevated window is in front, to see whether keys injected into it reach the hook.
    let probe_hook = if options.activate { Some(KeyboardHook::start(KeyPolicy::SWITCHING, |_| {})?) } else { None };
    let mut above = 0;
    println!("\nwindows:");
    for w in toplevel::app_windows() {
        let (label, unreadable, info) = trust(&w);
        let is_above = unreadable || info.is_some_and(|i| i.integrity > me.integrity || (i.elevated && !me.elevated));
        println!("  {:<48} pid {:<6} {label}", truncate(&w.title, 48), w.pid);
        if !is_above {
            continue;
        }
        above += 1;
        for probe in elevation::probe(w.id, &host) {
            match probe.outcome {
                Ok(()) => println!("      {:<22} allowed", probe.name),
                Err(error) => println!("      {:<22} BLOCKED: {}", probe.name, error.message()),
            }
        }
        if let Some(hook) = &probe_hook {
            let ok = toplevel::activate(w.id);
            println!("      {:<22} {}", "bring to front", if ok { "allowed" } else { "BLOCKED" });
            std::thread::sleep(Duration::from_millis(300));
            let before = hook.callbacks();
            keyboard::tap(vk::F24);
            std::thread::sleep(Duration::from_millis(300));
            let seen = hook.callbacks() - before;
            println!("      {:<22} hook saw {seen}/2 key events", "inject a key into it");
        }
    }
    if above == 0 {
        println!("\nNo window of a more trusted process is open. Start one as administrator and run again.");
    }

    let Some(seconds) = options.watch_seconds else { return Ok(ExitCode::SUCCESS) };
    system::quit_on_console_close(window::current_thread_id());
    let waker = host.waker();
    let hook = Rc::new(KeyboardHook::start(KeyPolicy::SWITCHING, move |event| {
        if tx.send(event).is_ok() {
            waker.wake();
        }
    })?);
    println!(
        "\nFor {seconds} s: type in an elevated window and in a normal one, and try Win and Alt+Tab in both.\n\
         Win and Alt+Tab are caught (and do nothing) while this runs."
    );
    let close_segment = {
        let hook = hook.clone();
        let segment = segment.clone();
        move |next: Option<String>| {
            let now = (hook.callbacks(), Instant::now());
            if let Some((label, from, since)) = segment.borrow_mut().take() {
                let secs = now.1.duration_since(since).as_secs_f32();
                println!("  {label}: hook saw {} key events in {secs:.1} s", now.0 - from);
            }
            *segment.borrow_mut() = next.map(|label| (label, now.0, now.1));
        }
    };
    let describe = |w: AppWindow| format!("{:?} ({})", w.title, trust(&w).0);
    close_segment(toplevel::foreground().map(AppWindow::of).map(describe));
    let on_change = close_segment.clone();
    let watch = ForegroundWatch::start(move |id| on_change(Some(describe(AppWindow::of(id)))));
    host.set_timer(EXIT_TIMER, seconds * 1000);
    window::run_message_loop();
    drop(watch);
    close_segment(None);
    Ok(ExitCode::SUCCESS)
}

fn truncate(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let mut cut: String = text.chars().take(max - 1).collect();
    cut.push('…');
    cut
}
