//! The keys role: prints the shortcuts the keyboard hook catches, or checks that the hook survives being dropped.

use std::process::ExitCode;
use std::sync::mpsc;
use std::thread::sleep;
use std::time::{Duration, Instant};

use mochi_core::keys::{KeyPolicy, vk};
use mochi_windows::keyboard::{self, HookEvent, KeyboardHook};

use crate::args::KeysOptions;

const TAPS: u64 = 5;

pub fn run(options: KeysOptions) -> crate::Result {
    let (tx, rx) = mpsc::channel();
    let hook = KeyboardHook::start(KeyPolicy::SWITCHING, move |event| {
        let _ = tx.send(event);
    })?;
    if options.self_test {
        return self_test(&hook, &rx, options.stall_ms);
    }
    println!("Catching Win (tapped alone) and Alt+Tab. Ctrl+C to stop.");
    let deadline = options.seconds.map(|s| Instant::now() + Duration::from_secs(u64::from(s)));
    loop {
        let event = match deadline {
            Some(deadline) => match rx.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
                Ok(event) => event,
                Err(_) => break,
            },
            None => rx.recv()?,
        };
        println!("{event:?}");
    }
    println!("{} key events seen", hook.callbacks());
    Ok(ExitCode::SUCCESS)
}

/// Taps F24 (no key on a real keyboard) and counts how many presses and releases the hook was called for.
fn seen_of(hook: &KeyboardHook, taps: u64) -> u64 {
    let before = hook.callbacks();
    for _ in 0..taps {
        keyboard::tap(vk::F24);
    }
    sleep(Duration::from_millis(300));
    hook.callbacks() - before
}

fn self_test(hook: &KeyboardHook, rx: &mpsc::Receiver<HookEvent>, stall_ms: u32) -> crate::Result {
    sleep(Duration::from_millis(200));
    let expected = TAPS * 2;
    let healthy = seen_of(hook, TAPS);
    println!("before stall: hook saw {healthy}/{expected} key events");

    hook.stall_once(stall_ms);
    let started = Instant::now();
    keyboard::tap(vk::F24);
    sleep(Duration::from_millis(1_200));
    // The hook is still stuck in its callback here; Windows has given up on it.
    let sent_at = started.elapsed().as_millis();
    let during = seen_of(hook, TAPS);
    println!(
        "during stall: sent at {sent_at} ms, counted at {} ms: hook saw {during}/{expected} key events",
        started.elapsed().as_millis()
    );

    let reinstalled = loop {
        match rx.recv_timeout(Duration::from_secs(10)) {
            Ok(HookEvent::Reinstalled { reason, old_was_live }) => break Some((reason, old_was_live)),
            Ok(_) => continue,
            Err(_) => break None,
        }
    };
    let Some((reason, old_was_live)) = reinstalled else {
        println!("FAIL: hook was not reinstalled within 10 s");
        return Ok(ExitCode::FAILURE);
    };
    println!(
        "reinstalled {} ms after the stall began: {reason:?}, old hook {}",
        started.elapsed().as_millis(),
        if old_was_live { "still registered" } else { "already removed by Windows" }
    );
    let after = seen_of(hook, TAPS);
    println!("after reinstall: hook saw {after}/{expected} key events");

    let pass = healthy == expected && after == expected;
    println!("{}", if pass { "PASS: the hook recovers" } else { "FAIL" });
    Ok(if pass { ExitCode::SUCCESS } else { ExitCode::FAILURE })
}
