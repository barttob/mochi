//! Elevation: integrity levels, UIAccess, and which window operations Windows blocks towards more trusted windows.

use std::fmt;

use windows::Win32::Foundation::{CloseHandle, HANDLE, LPARAM, WPARAM};
use windows::Win32::Security::{
    GetSidSubAuthority, GetSidSubAuthorityCount, GetTokenInformation, TOKEN_ELEVATION, TOKEN_INFORMATION_CLASS,
    TOKEN_MANDATORY_LABEL, TOKEN_QUERY, TokenElevation, TokenIntegrityLevel, TokenUIAccess,
};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows::Win32::UI::WindowsAndMessaging::{
    PostMessageW, SMTO_ABORTIFHUNG, SMTO_ERRORONEXIT, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOOWNERZORDER, SWP_NOSIZE,
    SWP_NOZORDER, SendMessageTimeoutW, SetWindowPos, WM_NULL,
};

use crate::process::Process;
use crate::thumbnails::Thumbnail;
use crate::toplevel::WindowId;
use crate::window::Window;

/// Mandatory integrity level, by its relative id; higher is more trusted.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Integrity(pub u32);

impl Integrity {
    pub const LOW: Self = Self(0x1000);
    pub const MEDIUM: Self = Self(0x2000);
    pub const HIGH: Self = Self(0x3000);
    pub const SYSTEM: Self = Self(0x4000);
}

impl fmt::Display for Integrity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            0x0000 => f.write_str("untrusted"),
            0x1000 => f.write_str("low"),
            0x2000 => f.write_str("medium"),
            0x2100 => f.write_str("medium+"),
            0x3000 => f.write_str("high"),
            0x4000 => f.write_str("system"),
            other => write!(f, "0x{other:x}"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TokenInfo {
    pub integrity: Integrity,
    pub elevated: bool,
    pub ui_access: bool,
}

/// This process's token.
pub fn current() -> crate::Result<TokenInfo> {
    token_info(unsafe { GetCurrentProcess() })
}

/// Another process's token; fails with access denied when it is more trusted than this one.
pub fn of_process(pid: u32) -> crate::Result<TokenInfo> {
    token_info(Process::open(pid)?.handle())
}

fn token_info(process: HANDLE) -> crate::Result<TokenInfo> {
    let mut token = HANDLE::default();
    unsafe { OpenProcessToken(process, TOKEN_QUERY, &mut token)? };
    // Fixed-size classes fail with ERROR_BAD_LENGTH unless `size` is exactly the structure's size.
    let read = |class: TOKEN_INFORMATION_CLASS, buffer: *mut u64, size: usize| {
        let mut len = 0;
        unsafe { GetTokenInformation(token, class, Some(buffer.cast()), size as u32, &mut len) }
    };
    let result = (|| {
        let mut label = [0u64; 16];
        read(TokenIntegrityLevel, label.as_mut_ptr(), size_of_val(&label))?;
        // SAFETY: TokenIntegrityLevel fills the buffer with a TOKEN_MANDATORY_LABEL and the SID it points to.
        let integrity = unsafe {
            let sid = (*label.as_ptr().cast::<TOKEN_MANDATORY_LABEL>()).Label.Sid;
            let count = u32::from(*GetSidSubAuthorityCount(sid));
            *GetSidSubAuthority(sid, count - 1)
        };
        let mut elevation = 0u64;
        read(TokenElevation, &mut elevation, size_of::<TOKEN_ELEVATION>())?;
        let elevated = unsafe { (*(&raw const elevation).cast::<TOKEN_ELEVATION>()).TokenIsElevated } != 0;
        let mut ui_access = 0u64;
        read(TokenUIAccess, &mut ui_access, size_of::<u32>())?;
        Ok(TokenInfo { integrity: Integrity(integrity), elevated, ui_access: ui_access as u32 != 0 })
    })();
    let _ = unsafe { CloseHandle(token) };
    result
}

/// One window operation tried against a window, and whether Windows allowed it.
#[derive(Debug)]
pub struct Probe {
    pub name: &'static str,
    pub outcome: crate::Result<()>,
}

/// Tries the harmless operations Mochi's surfaces rely on against `target`. `host` receives a live preview.
pub fn probe(target: WindowId, host: &Window) -> Vec<Probe> {
    let hwnd = target.hwnd();
    let post = unsafe { PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0)) };
    let flags = SMTO_ABORTIFHUNG | SMTO_ERRORONEXIT;
    let sent = unsafe { SendMessageTimeoutW(hwnd, WM_NULL, WPARAM(0), LPARAM(0), flags, 500, None) };
    let send = if sent.0 != 0 { Ok(()) } else { Err(crate::Error::from_thread()) };
    let unchanged = SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER;
    let position = unsafe { SetWindowPos(hwnd, None, 0, 0, 0, 0, unchanged) };
    let preview = Thumbnail::register(host, target).map(drop);
    vec![
        Probe { name: "post a message", outcome: post },
        Probe { name: "send a message", outcome: send },
        Probe { name: "set its position", outcome: position },
        Probe { name: "show a live preview", outcome: preview },
    ]
}
