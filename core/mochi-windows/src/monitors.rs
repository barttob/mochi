//! Screens: their bounds, work areas and scales.

use mochi_core::geometry::Rect;
use windows::Win32::Foundation::{LPARAM, POINT, RECT};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTONULL, MONITORINFO,
    MONITORINFOEXW, MonitorFromPoint, MonitorFromWindow,
};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::WindowsAndMessaging::{GetCursorPos, MONITORINFOF_PRIMARY};
use windows::core::BOOL;

use crate::toplevel::WindowId;
use crate::window::from_rect;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Monitor {
    /// Device name such as `\\.\DISPLAY1`; stable while the screen stays connected.
    pub name: String,
    pub rect: Rect,
    /// `rect` minus taskbars and other app bars.
    pub work: Rect,
    /// 96 is 100%.
    pub dpi: u32,
    pub primary: bool,
}

impl Monitor {
    pub fn scale(&self) -> f32 {
        self.dpi as f32 / 96.0
    }
}

/// Every screen, the main one first.
pub fn all() -> Vec<Monitor> {
    let mut found: Vec<Monitor> = Vec::new();
    let _ = unsafe { EnumDisplayMonitors(None, None, Some(collect), LPARAM((&raw mut found) as isize)) };
    found.sort_by_key(|m| !m.primary);
    found
}

/// The screen showing most of window `id`; None when it is on no screen or gone.
pub fn of_window(id: WindowId) -> Option<Monitor> {
    describe(unsafe { MonitorFromWindow(id.hwnd(), MONITOR_DEFAULTTONULL) })
}

/// The screen under the pointer, or the nearest one.
pub fn at_cursor() -> Option<Monitor> {
    let mut point = POINT::default();
    unsafe { GetCursorPos(&mut point) }.ok()?;
    describe(unsafe { MonitorFromPoint(point, MONITOR_DEFAULTTONEAREST) })
}

unsafe extern "system" fn collect(monitor: HMONITOR, _: HDC, _: *mut RECT, found: LPARAM) -> BOOL {
    if let Some(m) = describe(monitor) {
        // SAFETY: `all` passes a pointer to its Vec, which outlives EnumDisplayMonitors.
        unsafe { (*(found.0 as *mut Vec<Monitor>)).push(m) };
    }
    BOOL(1)
}

fn describe(monitor: HMONITOR) -> Option<Monitor> {
    if monitor.is_invalid() {
        return None;
    }
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    if !unsafe { GetMonitorInfoW(monitor, (&raw mut info).cast::<MONITORINFO>()) }.as_bool() {
        return None;
    }
    let (mut dpi_x, mut dpi_y) = (96, 96);
    let _ = unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y) };
    let len = info.szDevice.iter().position(|&c| c == 0).unwrap_or(info.szDevice.len());
    Some(Monitor {
        name: String::from_utf16_lossy(&info.szDevice[..len]),
        rect: from_rect(info.monitorInfo.rcMonitor),
        work: from_rect(info.monitorInfo.rcWork),
        dpi: dpi_x,
        primary: info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0,
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn finds_the_screen_under_the_pointer() {
        // Without screens there is nothing to find; with them, the pointer is always on one of them.
        if !super::all().is_empty() {
            let found = super::at_cursor().expect("the pointer is on a screen");
            assert!(super::all().contains(&found));
        }
    }

    #[test]
    fn lists_the_main_screen_first() {
        let monitors = super::all();
        // CI machines may run without a screen; when there are screens, exactly one is the main one, listed first.
        if let Some(first) = monitors.first() {
            assert!(first.primary);
            assert_eq!(monitors.iter().filter(|m| m.primary).count(), 1);
            assert!(first.dpi >= 96 && first.rect.width > 0);
        }
    }
}
