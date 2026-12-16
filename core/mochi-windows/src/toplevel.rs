//! Top-level application windows: listing them as Alt+Tab would, and following which one is in front.

use std::cell::RefCell;

use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::WindowsAndMessaging::{
    EVENT_SYSTEM_FOREGROUND, EnumWindows, GW_OWNER, GWL_EXSTYLE, GetClassNameW, GetForegroundWindow, GetWindow,
    GetWindowLongW, GetWindowTextW, GetWindowThreadProcessId, IsWindowVisible, SetForegroundWindow,
    WINEVENT_OUTOFCONTEXT, WS_EX_APPWINDOW, WS_EX_TOOLWINDOW,
};
use windows::core::BOOL;

/// Names a top-level window of any process. Plain data: safe to keep after the window closes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct WindowId(isize);

impl WindowId {
    pub(crate) fn from_hwnd(hwnd: HWND) -> Self {
        Self(hwnd.0 as isize)
    }

    pub(crate) fn hwnd(self) -> HWND {
        HWND(self.0 as _)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppWindow {
    pub id: WindowId,
    pub title: String,
    pub class: String,
    pub pid: u32,
}

impl AppWindow {
    pub fn of(id: WindowId) -> Self {
        let hwnd = id.hwnd();
        let mut pid = 0;
        unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
        let mut buffer = [0u16; 256];
        let len = unsafe { GetWindowTextW(hwnd, &mut buffer) }.max(0) as usize;
        let title = String::from_utf16_lossy(&buffer[..len]);
        let len = unsafe { GetClassNameW(hwnd, &mut buffer) }.max(0) as usize;
        let class = String::from_utf16_lossy(&buffer[..len]);
        Self { id, title, class, pid }
    }
}

/// Windows that Alt+Tab would list, front to back.
pub fn app_windows() -> Vec<AppWindow> {
    let mut found: Vec<WindowId> = Vec::new();
    let _ = unsafe { EnumWindows(Some(collect), LPARAM((&raw mut found) as isize)) };
    found.into_iter().map(AppWindow::of).filter(|w| !w.title.is_empty()).collect()
}

unsafe extern "system" fn collect(hwnd: HWND, found: LPARAM) -> BOOL {
    if is_app_window(hwnd) {
        // SAFETY: `app_windows` passes a pointer to its Vec, which outlives EnumWindows.
        unsafe { (*(found.0 as *mut Vec<WindowId>)).push(WindowId::from_hwnd(hwnd)) };
    }
    BOOL(1)
}

fn is_app_window(hwnd: HWND) -> bool {
    if !unsafe { IsWindowVisible(hwnd) }.as_bool() || unsafe { GetWindow(hwnd, GW_OWNER) }.is_ok() {
        return false;
    }
    let ex_style = unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) } as u32;
    if ex_style & WS_EX_TOOLWINDOW.0 != 0 && ex_style & WS_EX_APPWINDOW.0 == 0 {
        return false;
    }
    // Cloaked windows are on another virtual desktop or are suspended Store apps.
    let mut cloaked = 0u32;
    let size = size_of::<u32>() as u32;
    let read = unsafe { DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, (&raw mut cloaked).cast(), size) };
    read.is_err() || cloaked == 0
}

pub fn foreground() -> Option<WindowId> {
    let hwnd = unsafe { GetForegroundWindow() };
    (!hwnd.is_invalid()).then(|| WindowId::from_hwnd(hwnd))
}

/// Brings a window to the front. Windows may refuse; returns whether it agreed.
pub fn activate(id: WindowId) -> bool {
    unsafe { SetForegroundWindow(id.hwnd()) }.as_bool()
}

type ForegroundCallback = Box<dyn FnMut(WindowId)>;

thread_local! {
    static ON_FOREGROUND: RefCell<Option<ForegroundCallback>> = const { RefCell::new(None) };
}

/// Calls back on this thread whenever another window comes to the front. Needs this thread's message loop;
/// one per thread.
pub struct ForegroundWatch(HWINEVENTHOOK);

impl ForegroundWatch {
    pub fn start(callback: impl FnMut(WindowId) + 'static) -> Self {
        ON_FOREGROUND.set(Some(Box::new(callback)));
        let flags = WINEVENT_OUTOFCONTEXT;
        let hook = unsafe {
            SetWinEventHook(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND, None, Some(on_foreground), 0, 0, flags)
        };
        Self(hook)
    }
}

impl Drop for ForegroundWatch {
    fn drop(&mut self) {
        let _ = unsafe { UnhookWinEvent(self.0) };
        ON_FOREGROUND.set(None);
    }
}

unsafe extern "system" fn on_foreground(_: HWINEVENTHOOK, _: u32, hwnd: HWND, _: i32, _: i32, _: u32, _: u32) {
    let Some(mut callback) = ON_FOREGROUND.take() else { return };
    callback(WindowId::from_hwnd(hwnd));
    ON_FOREGROUND.with_borrow_mut(|slot| {
        slot.get_or_insert(callback);
    });
}
