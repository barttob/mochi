//! The low-level keyboard hook: runs on a thread of its own, only decides what passes, and recovers when Windows drops it.
//!
//! Windows silently removes a low-level hook that answers slower than `LowLevelHooksTimeout`. The hook thread
//! reinstalls the hook right after any slow or late callback, when its own timer fires late, and every
//! `REFRESH_MS` regardless, installing the new hook before removing the old one so no key slips through.

use std::cell::RefCell;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

use mochi_core::keys::{KeyInput, KeyMachine, KeyPolicy, Shortcut, Verdict, vk};
use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::SystemInformation::GetTickCount;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, SendInput,
    VIRTUAL_KEY,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, GetMessageW, HC_ACTION, HHOOK, KBDLLHOOKSTRUCT, LLKHF_EXTENDED, MSG, PM_NOREMOVE, PeekMessageW,
    PostThreadMessageW, SetTimer, SetWindowsHookExW, UnhookWindowsHookEx, WH_KEYBOARD_LL, WM_APP, WM_KEYDOWN, WM_QUIT,
    WM_SYSKEYDOWN, WM_TIMER,
};

/// Marks input Mochi injects itself, so the hook lets it through untouched.
const MARK: usize = 0x4D4F_4348; // "MOCH"
const WM_REINSTALL: u32 = WM_APP + 2;
const TICK_MS: u32 = 5_000;
const REFRESH_MS: u32 = 30_000;
/// A callback this late, or this slow, may have outlived Windows' patience.
const LATE_MS: u32 = 300;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reinstall {
    /// A key reached the hook `late_ms` after it was pressed, or the hook took that long to answer.
    Late { late_ms: u32 },
    /// The hook thread itself was blocked: its timer fired `late_ms` late.
    Stalled { late_ms: u32 },
    /// Routine re-registration.
    Refresh,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HookEvent {
    Shortcut(Shortcut),
    /// The hook was registered again. `old_was_live` is false when Windows had already removed the old one.
    Reinstalled {
        reason: Reinstall,
        old_was_live: bool,
    },
}

#[derive(Default)]
struct Shared {
    callbacks: AtomicU64,
    stall_next_ms: AtomicU32,
    /// `KeyboardHook::hand_over` asked to give the Alt+Tab under way to Windows; the next key event does.
    hand_over: AtomicBool,
}

struct HookState {
    machine: KeyMachine,
    sink: Box<dyn Fn(HookEvent) + Send>,
    shared: Arc<Shared>,
    hook: HHOOK,
    reinstall_queued: bool,
}

thread_local! {
    static STATE: RefCell<Option<HookState>> = const { RefCell::new(None) };
}

/// A running keyboard hook. Dropping it removes the hook and ends its thread.
pub struct KeyboardHook {
    thread_id: u32,
    thread: Option<JoinHandle<()>>,
    shared: Arc<Shared>,
}

impl KeyboardHook {
    /// Starts the hook thread. `sink` is called on that thread and must return at once.
    pub fn start(policy: KeyPolicy, sink: impl Fn(HookEvent) + Send + 'static) -> crate::Result<Self> {
        let shared = Arc::new(Shared::default());
        let (ready_tx, ready_rx) = mpsc::sync_channel(1);
        let thread_shared = shared.clone();
        let thread = thread::Builder::new()
            .name("mochi-keyboard-hook".into())
            .spawn(move || hook_thread(policy, Box::new(sink), thread_shared, ready_tx))
            .expect("spawning the keyboard hook thread");
        let thread_id = ready_rx.recv().expect("keyboard hook thread reports start")?;
        Ok(Self { thread_id, thread: Some(thread), shared })
    }

    /// Key events the hook has been called for, including ones it let through.
    pub fn callbacks(&self) -> u64 {
        self.shared.callbacks.load(Ordering::Relaxed)
    }

    /// Gives the Alt+Tab under way to Windows' own switcher: presses Tab for it (Alt is still held), and lets the
    /// following Tab, Escape and Alt release through. Does nothing once Alt is up. Any thread may call it.
    pub fn hand_over(&self) {
        if !crate::window::key_down(vk::MENU) {
            return;
        }
        self.shared.hand_over.store(true, Ordering::SeqCst);
        send(&[key_input(vk::TAB, false, false, MARK), key_input(vk::TAB, true, false, MARK)]);
    }

    /// Makes the next callback block for `ms`, as a hung hook would. For recovery experiments only.
    pub fn stall_once(&self, ms: u32) {
        self.shared.stall_next_ms.store(ms, Ordering::Relaxed);
    }
}

impl Drop for KeyboardHook {
    fn drop(&mut self) {
        let _ = unsafe { PostThreadMessageW(self.thread_id, WM_QUIT, WPARAM(0), LPARAM(0)) };
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Presses and releases a key as if typed, without Mochi's mark. For experiments only.
pub fn tap(key: u16) {
    send(&[key_input(key, false, false, 0), key_input(key, true, false, 0)]);
}

/// Lets focus move back to the window that was in front.
const PASTE_DELAY: Duration = Duration::from_millis(80);

/// Presses and releases Ctrl+V about 80 ms from now, on a short-lived thread, so whatever window is in front by
/// then pastes. The keys carry Mochi's mark: its own hook lets them through without counting them as the user's.
pub fn paste_soon() {
    let paste = || {
        thread::sleep(PASTE_DELAY);
        send(&[
            key_input(vk::CONTROL, false, false, MARK),
            key_input(u16::from(b'V'), false, false, MARK),
            key_input(u16::from(b'V'), true, false, MARK),
            key_input(vk::CONTROL, true, false, MARK),
        ]);
    };
    let _ = thread::Builder::new().name("mochi-paste".into()).spawn(paste);
}

fn hook_thread(
    policy: KeyPolicy,
    sink: Box<dyn Fn(HookEvent) + Send>,
    shared: Arc<Shared>,
    ready: mpsc::SyncSender<crate::Result<u32>>,
) {
    let mut msg = MSG::default();
    // Create this thread's message queue before anyone posts to it.
    let _ = unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE) };
    let hook = match install() {
        Ok(hook) => hook,
        Err(error) => {
            let _ = ready.send(Err(error));
            return;
        }
    };
    STATE.with_borrow_mut(|state| {
        *state = Some(HookState { machine: KeyMachine::new(policy), sink, shared, hook, reinstall_queued: false })
    });
    let _ = ready.send(Ok(unsafe { GetCurrentThreadId() }));

    unsafe { SetTimer(None, 0, TICK_MS, None) };
    let mut last_tick = now();
    let mut last_refresh = last_tick;
    while unsafe { GetMessageW(&mut msg, None, 0, 0) }.0 > 0 {
        match msg.message {
            WM_TIMER => {
                let tick = now();
                let late_ms = tick.wrapping_sub(last_tick).saturating_sub(TICK_MS);
                last_tick = tick;
                if late_ms > LATE_MS {
                    reinstall(Reinstall::Stalled { late_ms });
                    last_refresh = tick;
                } else if tick.wrapping_sub(last_refresh) >= REFRESH_MS {
                    reinstall(Reinstall::Refresh);
                    last_refresh = tick;
                }
            }
            WM_REINSTALL => {
                reinstall(Reinstall::Late { late_ms: msg.wParam.0 as u32 });
                last_refresh = now();
            }
            _ => {}
        }
    }
    STATE.with_borrow_mut(|state| {
        if let Some(state) = state.take() {
            let _ = unsafe { UnhookWindowsHookEx(state.hook) };
        }
    });
}

fn install() -> crate::Result<HHOOK> {
    let module = unsafe { GetModuleHandleW(None)? };
    unsafe { SetWindowsHookExW(WH_KEYBOARD_LL, Some(hook_proc), Some(module.into()), 0) }
}

fn reinstall(reason: Reinstall) {
    let fresh = match install() {
        Ok(hook) => hook,
        // Keep the old hook; the next tick tries again.
        Err(_) => return,
    };
    STATE.with_borrow_mut(|state| {
        let Some(state) = state else { return };
        let old_was_live = unsafe { UnhookWindowsHookEx(state.hook) }.is_ok();
        state.hook = fresh;
        state.reinstall_queued = false;
        (state.sink)(HookEvent::Reinstalled { reason, old_was_live });
    });
}

fn now() -> u32 {
    unsafe { GetTickCount() }
}

unsafe extern "system" fn hook_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        // SAFETY: for HC_ACTION, lparam points to the KBDLLHOOKSTRUCT of this key event.
        let info = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
        if info.dwExtraInfo != MARK && handle(info, wparam.0 as u32) {
            return LRESULT(1);
        }
    }
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

/// Returns true when the key must not reach Windows.
fn handle(info: &KBDLLHOOKSTRUCT, message: u32) -> bool {
    let entered = now();
    STATE.with_borrow_mut(|state| {
        let Some(state) = state else { return false };
        state.shared.callbacks.fetch_add(1, Ordering::Relaxed);
        let stall = state.shared.stall_next_ms.swap(0, Ordering::Relaxed);
        if stall > 0 {
            thread::sleep(Duration::from_millis(u64::from(stall)));
        }

        if state.shared.hand_over.swap(false, Ordering::SeqCst) {
            state.machine.hand_over();
        }
        let down = message == WM_KEYDOWN || message == WM_SYSKEYDOWN;
        let key = KeyInput { vk: info.vkCode as u16, down };
        let (verdict, shortcut) = state.machine.feed(key);
        if let Some(shortcut) = shortcut {
            (state.sink)(HookEvent::Shortcut(shortcut));
        }
        if verdict == Verdict::MaskedRelease {
            let extended = info.flags.0 & LLKHF_EXTENDED.0 != 0;
            send(&[
                key_input(vk::MASK, false, false, MARK),
                key_input(vk::MASK, true, false, MARK),
                key_input(key.vk, true, extended, MARK),
            ]);
        }

        let late_ms = entered.wrapping_sub(info.time).max(now().wrapping_sub(entered));
        if late_ms > LATE_MS && !state.reinstall_queued {
            state.reinstall_queued = true;
            let _ =
                unsafe { PostThreadMessageW(GetCurrentThreadId(), WM_REINSTALL, WPARAM(late_ms as usize), LPARAM(0)) };
        }
        verdict != Verdict::Pass
    })
}

fn key_input(key: u16, up: bool, extended: bool, extra: usize) -> INPUT {
    let mut flags = KEYBD_EVENT_FLAGS(0);
    if up {
        flags |= KEYEVENTF_KEYUP;
    }
    if extended {
        flags |= KEYEVENTF_EXTENDEDKEY;
    }
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT { wVk: VIRTUAL_KEY(key), wScan: 0, dwFlags: flags, time: 0, dwExtraInfo: extra },
        },
    }
}

fn send(inputs: &[INPUT]) {
    unsafe { SendInput(inputs, size_of::<INPUT>() as i32) };
}
