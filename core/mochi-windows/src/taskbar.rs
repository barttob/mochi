//! The Windows taskbar: hide and show it, read and change its auto-hide setting, and keep it hidden. Never ends
//! or replaces Explorer.

use std::cell::Cell;
use std::rc::Rc;

use mochi_core::geometry::Rect;
use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::Shell::{ABM_GETSTATE, ABM_SETSTATE, ABS_AUTOHIDE, APPBARDATA, SHAppBarMessage};
use windows::Win32::UI::WindowsAndMessaging::{
    EVENT_OBJECT_SHOW, FindWindowExW, GetClassNameW, GetWindowThreadProcessId, IsWindowVisible, OBJID_WINDOW,
    RegisterWindowMessageW, SW_HIDE, SW_SHOWNOACTIVATE, ShowWindow, WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS,
};
use windows::core::{PCWSTR, w};

use crate::window::{Window, WindowEvent, WindowKind, WindowSpec};

const SECONDARY: PCWSTR = w!("Shell_SecondaryTrayWnd");

/// Explorer's main taskbar, never Mochi's stand-in for it (`taskband`).
fn main_bar() -> Option<HWND> {
    crate::taskband::explorer_tray()
}

/// The taskbar on every screen.
fn bars() -> Vec<HWND> {
    let mut bars: Vec<HWND> = main_bar().into_iter().collect();
    let mut after = None;
    while let Ok(bar) = unsafe { FindWindowExW(None, after, SECONDARY, PCWSTR::null()) } {
        bars.push(bar);
        after = Some(bar);
    }
    bars
}

fn is_bar(hwnd: HWND) -> bool {
    let mut name = [0u16; 32];
    let len = unsafe { GetClassNameW(hwnd, &mut name) } as usize;
    let name = String::from_utf16_lossy(&name[..len]);
    name == "Shell_TrayWnd" || name == "Shell_SecondaryTrayWnd"
}

/// False while Explorer is not running (or is restarting).
pub fn exists() -> bool {
    main_bar().is_some()
}

/// True when the main taskbar window is shown, including while auto-hide has slid it off screen.
pub fn is_visible() -> bool {
    main_bar().is_some_and(|bar| unsafe { IsWindowVisible(bar) }.as_bool())
}

fn app_bar_data() -> APPBARDATA {
    APPBARDATA { cbSize: size_of::<APPBARDATA>() as u32, hWnd: main_bar().unwrap_or_default(), ..Default::default() }
}

/// The user's auto-hide setting. Explorer stores it, so a change outlives Mochi.
pub fn auto_hide() -> bool {
    let mut data = app_bar_data();
    let state = unsafe { SHAppBarMessage(ABM_GETSTATE, &mut data) } as u32;
    state & ABS_AUTOHIDE != 0
}

pub fn set_auto_hide(on: bool) {
    let mut data = app_bar_data();
    let state = unsafe { SHAppBarMessage(ABM_GETSTATE, &mut data) } as u32;
    data.lParam = LPARAM(if on { state | ABS_AUTOHIDE } else { state & !ABS_AUTOHIDE } as isize);
    unsafe { SHAppBarMessage(ABM_SETSTATE, &mut data) };
}

pub fn hide() {
    for bar in bars() {
        let _ = unsafe { ShowWindow(bar, SW_HIDE) };
    }
}

pub fn show() {
    for bar in bars() {
        let _ = unsafe { ShowWindow(bar, SW_SHOWNOACTIVATE) };
    }
}

/// The id of `WindowEvent::Broadcast` when Explorer has made its taskbar, or one like it was made.
pub fn created_message() -> u32 {
    unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) }
}

/// Keeps the taskbar hidden while it lives: hides it again whenever Explorer shows it, including after Explorer
/// restarts. Needs the creating thread's message loop. Dropping it stops watching but does not show the taskbar.
pub struct Keeper {
    window: Window,
    hook: Rc<Cell<HWINEVENTHOOK>>,
}

impl Keeper {
    pub fn start() -> crate::Result<Self> {
        let hook = Rc::new(Cell::new(watch_explorer()));
        let taskbar_created = created_message();
        let handler_hook = hook.clone();
        let spec = WindowSpec { title: "Mochi taskbar keeper", kind: WindowKind::Hidden, rect: Rect::default() };
        let window = Window::create(&spec, move |_, event| {
            if event == WindowEvent::Broadcast(taskbar_created) {
                // Explorer restarted: it has a new process to watch and a new taskbar to hide.
                unhook(handler_hook.replace(watch_explorer()));
                hide();
            }
        })?;
        Ok(Self { window, hook })
    }
}

impl Drop for Keeper {
    fn drop(&mut self) {
        unhook(self.hook.get());
        self.window.destroy();
    }
}

fn watch_explorer() -> HWINEVENTHOOK {
    let Some(bar) = main_bar() else { return HWINEVENTHOOK::default() };
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(bar, Some(&mut pid)) };
    let flags = WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS;
    unsafe { SetWinEventHook(EVENT_OBJECT_SHOW, EVENT_OBJECT_SHOW, None, Some(on_show), pid, 0, flags) }
}

fn unhook(hook: HWINEVENTHOOK) {
    if !hook.is_invalid() {
        let _ = unsafe { UnhookWinEvent(hook) };
    }
}

unsafe extern "system" fn on_show(_: HWINEVENTHOOK, _: u32, hwnd: HWND, object: i32, child: i32, _: u32, _: u32) {
    if object == OBJID_WINDOW.0 && child == 0 && is_bar(hwnd) {
        let _ = unsafe { ShowWindow(hwnd, SW_HIDE) };
    }
}
