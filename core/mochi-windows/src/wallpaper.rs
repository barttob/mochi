//! The desktop's wallpaper: which picture it is, and choosing another for every screen.

use std::cell::RefCell;

use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance, CoTaskMemFree};
use windows::Win32::UI::Shell::{DesktopWallpaper, IDesktopWallpaper};
use windows::core::{HSTRING, PCWSTR, PWSTR};

use crate::com::Com;
use crate::registry::KeyWatch;

/// The full path of the wallpaper, of the first screen when they differ; None for a plain colour.
pub fn current() -> Option<String> {
    let _com = Com::init();
    let desktop = desktop().ok()?;
    let same = take(unsafe { desktop.GetWallpaper(PCWSTR::null()) }.ok()?);
    if same.is_some() {
        return same;
    }
    let screen = HSTRING::from(take(unsafe { desktop.GetMonitorDevicePathAt(0) }.ok()?)?);
    take(unsafe { desktop.GetWallpaper(&screen) }.ok()?)
}

/// Calls back on a thread of its own after the wallpaper changed, whoever changed it. Windows tells windows of some
/// changes only (`IDesktopWallpaper` sends no `WM_SETTINGCHANGE`), but writes every one to the registry.
pub fn watch(on_change: impl Fn() + Send + 'static) -> crate::Result<KeyWatch> {
    // Some programs show a new picture by writing over the file of the last one.
    let shown = || {
        let path = current();
        let written = path.as_ref().and_then(|path| std::fs::metadata(path).ok()?.modified().ok());
        (path, written)
    };
    let last = RefCell::new(shown());
    KeyWatch::start(r"Control Panel\Desktop", move || {
        // The key holds other settings too, and changes several times for one wallpaper.
        let now = shown();
        if last.replace(now.clone()) != now {
            on_change();
        }
    })
}

/// Shows the picture at `path` on every screen, placed as Windows' settings say. Windows keeps a copy of its own.
pub fn set(path: &str) -> crate::Result<()> {
    let _com = Com::init();
    unsafe { desktop()?.SetWallpaper(PCWSTR::null(), &HSTRING::from(path)) }
}

fn desktop() -> crate::Result<IDesktopWallpaper> {
    unsafe { CoCreateInstance(&DesktopWallpaper, None, CLSCTX_ALL) }
}

/// Reads and frees a text Windows made; None when it is empty.
fn take(text: PWSTR) -> Option<String> {
    if text.is_null() {
        return None;
    }
    // SAFETY: a successful call gave this NUL-terminated text, which is now this function's to free.
    let read = unsafe { text.to_string() }.ok();
    unsafe { CoTaskMemFree(Some(text.0.cast_const().cast())) };
    read.filter(|read| !read.is_empty())
}

#[cfg(test)]
mod tests {
    #[test]
    fn reads_the_wallpaper_and_refuses_a_missing_file() {
        if let Some(path) = super::current() {
            assert!(std::path::Path::new(&path).is_absolute(), "{path}");
        }
        assert!(super::set(r"C:\there is no such picture.png").is_err());
    }
}
