//! System-wide shortcuts registered on a window; pressing one sends `WindowEvent::Hotkey(id)` to it.

use mochi_core::hotkey::Hotkey;
use windows::Win32::UI::Input::KeyboardAndMouse::{HOT_KEY_MODIFIERS, MOD_NOREPEAT, RegisterHotKey, UnregisterHotKey};

use crate::window::Window;

/// Fails when another program (or Windows) already owns the shortcut.
pub fn register(window: &Window, id: i32, hotkey: Hotkey) -> crate::Result<()> {
    // Hotkey's modifier bits are RegisterHotKey's MOD_ALT, MOD_CONTROL, MOD_SHIFT and MOD_WIN.
    let modifiers = HOT_KEY_MODIFIERS(hotkey.modifiers) | MOD_NOREPEAT;
    unsafe { RegisterHotKey(Some(window.hwnd()), id, modifiers, u32::from(hotkey.vk)) }
}

pub fn unregister(window: &Window, id: i32) {
    let _ = unsafe { UnregisterHotKey(Some(window.hwnd()), id) };
}
