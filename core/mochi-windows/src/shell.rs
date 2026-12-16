//! Opening links, files and settings pages with the Windows shell.

use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{HSTRING, w};

/// Opens `target` (a URL, `ms-settings:` page, file or folder) the way Explorer would.
pub fn open(target: &str) -> crate::Result<()> {
    let result = unsafe { ShellExecuteW(None, w!("open"), &HSTRING::from(target), None, None, SW_SHOWNORMAL) };
    // ShellExecuteW returns a value above 32 on success; below that it is an error code.
    if result.0 as isize > 32 { Ok(()) } else { Err(crate::Error::from_thread()) }
}
