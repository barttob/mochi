//! Machine-wide facts and process-wide switches: the main screen, the animation setting, and console Ctrl+C.

use std::sync::atomic::{AtomicU32, Ordering};

use mochi_core::geometry::Rect;
use windows::Win32::Foundation::POINT;
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromPoint};
use windows::Win32::System::Console::SetConsoleCtrlHandler;
use windows::Win32::UI::WindowsAndMessaging::{
    SPI_GETCLIENTAREAANIMATION, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
};
use windows::core::BOOL;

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
