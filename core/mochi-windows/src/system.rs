//! Machine-wide facts and process-wide switches: the main screen, the animation setting, and console Ctrl+C.

use std::sync::atomic::{AtomicU32, Ordering};

use mochi_core::geometry::Rect;
use windows::Win32::Foundation::{GENERIC_READ, GENERIC_WRITE, MAX_PATH, POINT};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromPoint};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE, GetVolumeInformationW, OPEN_EXISTING,
};
use windows::Win32::System::Console::{
    ATTACH_PARENT_PROCESS, AttachConsole, GetStdHandle, STD_ERROR_HANDLE, STD_OUTPUT_HANDLE, SetConsoleCtrlHandler,
    SetStdHandle,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_CAPITAL};
use windows::Win32::UI::WindowsAndMessaging::{
    GetSystemMetrics, SM_MAXIMUMTOUCHES, SPI_GETCLIENTAREAANIMATION, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
    SystemParametersInfoW,
};
use windows::core::{BOOL, HSTRING, w};

use crate::window::{from_rect, quit_thread};

/// Full bounds of the main screen, in physical pixels.
pub fn primary_monitor() -> Rect {
    let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    let monitor = unsafe { MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY) };
    let _ = unsafe { GetMonitorInfoW(monitor, &mut info) };
    from_rect(info.rcMonitor)
}

/// False when the user switched animations off in Settings > Accessibility > Visual effects.
pub fn animations_enabled() -> bool {
    let mut enabled = BOOL(1);
    let read = unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some((&raw mut enabled).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    read.is_err() || enabled.as_bool()
}

/// Whether a touch screen is connected.
pub fn touch_screen() -> bool {
    unsafe { GetSystemMetrics(SM_MAXIMUMTOUCHES) > 0 }
}

/// What Explorer calls drive `letter`: its label and letter, e.g. `USB DISK (E:)`, or `Drive (E:)` without a label.
pub fn drive_name(letter: char) -> String {
    let root = HSTRING::from(format!("{letter}:\\"));
    let mut label = [0u16; MAX_PATH as usize + 1];
    // A drive without a disk in it (an empty card reader) has no label either.
    let read = unsafe { GetVolumeInformationW(&root, Some(&mut label), None, None, None, None) };
    let end = label.iter().position(|&unit| unit == 0).unwrap_or(label.len());
    let label = String::from_utf16_lossy(&label[..end]);
    match read {
        Ok(()) if !label.trim().is_empty() => format!("{} ({letter}:)", label.trim()),
        _ => format!("Drive ({letter}:)"),
    }
}

/// Whether Caps Lock is on, as the keyboard lights show it. Any thread.
pub fn caps_lock_on() -> bool {
    // The low bit is the toggle; the high bit only says the key is held down.
    let state = unsafe { GetKeyState(VK_CAPITAL.0 as i32) };
    state & 1 != 0
}

/// Sends this process's output to the console it was started from, when it was started from one without its output
/// being redirected (mochi.exe is a windowed program, which gets no console of its own).
pub fn attach_parent_console() {
    let missing = |which| !unsafe { GetStdHandle(which) }.is_ok_and(|handle| !handle.is_invalid());
    // Pipes and files given by whoever started this process stay as they are.
    let (output, error) = (missing(STD_OUTPUT_HANDLE), missing(STD_ERROR_HANDLE));
    if !(output || error) || unsafe { AttachConsole(ATTACH_PARENT_PROCESS) }.is_err() {
        return;
    }
    let access = (GENERIC_READ | GENERIC_WRITE).0;
    let share = FILE_SHARE_READ | FILE_SHARE_WRITE;
    // The handle stays open for the life of the process, as standard handles do.
    let Ok(console) =
        (unsafe { CreateFileW(w!("CONOUT$"), access, share, None, OPEN_EXISTING, FILE_FLAGS_AND_ATTRIBUTES(0), None) })
    else {
        return;
    };
    for (which, missing) in [(STD_OUTPUT_HANDLE, output), (STD_ERROR_HANDLE, error)] {
        if missing {
            let _ = unsafe { SetStdHandle(which, console) };
        }
    }
}

static QUIT_THREAD: AtomicU32 = AtomicU32::new(0);

/// Makes Ctrl+C, Ctrl+Break and closing the console end `thread_id`'s message loop instead of killing the process.
pub fn quit_on_console_close(thread_id: u32) {
    QUIT_THREAD.store(thread_id, Ordering::Relaxed);
    let _ = unsafe { SetConsoleCtrlHandler(Some(on_console_event), true) };
}

unsafe extern "system" fn on_console_event(_: u32) -> BOOL {
    quit_thread(QUIT_THREAD.load(Ordering::Relaxed));
    BOOL(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_drives_by_label_and_letter() {
        let name = drive_name('C');
        assert!(name.ends_with(" (C:)") && name.len() > " (C:)".len(), "{name}");
    }
}
