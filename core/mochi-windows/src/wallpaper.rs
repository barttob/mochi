//! The desktop's wallpaper: which picture it is, and choosing another for every screen.

use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance, CoTaskMemFree};
use windows::Win32::UI::Shell::{DesktopWallpaper, IDesktopWallpaper};
use windows::core::{HSTRING, PCWSTR, PWSTR};

use crate::com::Com;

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
