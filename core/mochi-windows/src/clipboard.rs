//! The clipboard: watching it for copied text, putting text back on it, and DPAPI encryption for what is kept.

use std::cell::{Cell, RefCell};
use std::sync::Once;
use std::time::Duration;

use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL, HLOCAL, HWND, LPARAM, LRESULT, LocalFree, WPARAM};
use windows::Win32::Security::Cryptography::{
    CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
};
use windows::Win32::System::DataExchange::{
    AddClipboardFormatListener, CloseClipboard, EmptyClipboard, GetClipboardData, GetClipboardSequenceNumber,
    IsClipboardFormatAvailable, OpenClipboard, RegisterClipboardFormatW, RemoveClipboardFormatListener,
    SetClipboardData,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GWLP_USERDATA, GetWindowLongPtrW, HWND_MESSAGE, KillTimer,
    RegisterClassExW, SetTimer, SetWindowLongPtrW, WINDOW_EX_STYLE, WINDOW_STYLE, WM_CLIPBOARDUPDATE, WM_TIMER,
    WNDCLASSEXW,
};
use windows::core::{PCWSTR, w};

/// Windows' number for UTF-16 text on the clipboard.
const CF_UNICODETEXT: u32 = 13;
/// Windows' number for a picture: a `BITMAPINFOHEADER` and its pixels.
const CF_DIB: u32 = 8;
const CLASS: PCWSTR = w!("MochiClipboardWatcher");
/// Other apps hold the clipboard open for a moment; opening it is tried this often, this far apart.
const OPEN_TRIES: u32 = 4;
const OPEN_PAUSE: Duration = Duration::from_millis(10);
/// A copy that found the clipboard busy is read again on a timer instead, at most `RETRIES` times.
const RETRY_TIMER: usize = 1;
const RETRY_EVERY_MS: u32 = 150;
const RETRIES: u8 = 4;
/// Longer text, in UTF-16 units (about half a megabyte), is not read: it is a file's worth, not a snippet.
pub const MAX_TEXT: usize = 256 * 1024;

/// Text someone copied.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Copied {
    pub text: String,
    /// A password manager marked it as not for clipboard history or monitors.
    pub secret: bool,
}

/// The registered formats password managers and Windows' own history use to mark secrets.
struct Formats {
    /// `ExcludeClipboardContentFromMonitorProcessing`: present means "do not record".
    exclude: u32,
    /// `Clipboard Viewer Ignore`: the older form of the same.
    viewer_ignore: u32,
    /// `CanIncludeInClipboardHistory`: a DWORD, 0 keeps it out of Windows' history.
    history: u32,
    /// `CanUploadToCloudClipboard`: a DWORD, 0 keeps it off the cloud clipboard.
    cloud: u32,
}

impl Formats {
    fn register() -> Self {
        // SAFETY (all four): the names are static, NUL-terminated wide strings.
        Self {
            exclude: unsafe { RegisterClipboardFormatW(w!("ExcludeClipboardContentFromMonitorProcessing")) },
            viewer_ignore: unsafe { RegisterClipboardFormatW(w!("Clipboard Viewer Ignore")) },
            history: unsafe { RegisterClipboardFormatW(w!("CanIncludeInClipboardHistory")) },
            cloud: unsafe { RegisterClipboardFormatW(w!("CanUploadToCloudClipboard")) },
        }
    }

    /// Whether what is on the (open) clipboard is marked as a secret.
    fn secret(&self) -> bool {
        // SAFETY: takes a format number only.
        let present = |format: u32| format != 0 && unsafe { IsClipboardFormatAvailable(format) }.is_ok();
        present(self.exclude) || present(self.viewer_ignore) || (self.history != 0 && dword(self.history) == Some(0))
    }
}

/// What the watcher's window procedure reaches through the window's user data.
struct State {
    formats: Formats,
    on_copy: RefCell<Box<dyn FnMut(Copied)>>,
    /// True while Mochi itself writes, so the change it causes is not reported.
    writing: Cell<bool>,
    /// The clipboard's sequence number right after Mochi's last write; a change still at that number is Mochi's.
    own: Cell<Option<u32>>,
    retries: Cell<u8>,
}

impl State {
    fn changed(&self, hwnd: HWND) {
        // SAFETY: takes no arguments; 0 when this session may not see the clipboard.
        let sequence = unsafe { GetClipboardSequenceNumber() };
        if self.writing.get() || self.own.get() == Some(sequence) {
            return;
        }
        match read(hwnd, &self.formats) {
            Some(Some(copied)) => {
                // Busy means a report is under way on this thread already (a write from inside `on_copy`).
                if let Ok(mut on_copy) = self.on_copy.try_borrow_mut() {
                    on_copy(copied);
                }
            }
            Some(None) => {}
            None if self.retries.get() < RETRIES => {
                self.retries.set(self.retries.get() + 1);
                // SAFETY: `hwnd` is the watcher's own window, on this thread.
                unsafe { SetTimer(Some(hwnd), RETRY_TIMER, RETRY_EVERY_MS, None) };
            }
            None => {}
        }
    }
}

/// Watches the clipboard on the thread that starts it, through a message-only window of its own; the thread must
/// run a message loop. Dropping it stops watching.
pub struct ClipboardWatcher {
    hwnd: HWND,
    /// Owned here; the window holds a plain pointer to it until `drop` clears that.
    state: Box<State>,
}

impl ClipboardWatcher {
    /// Calls `on_copy` on this thread with each text copied from now on, except Mochi's own `set_text`.
    pub fn start(on_copy: impl FnMut(Copied) + 'static) -> crate::Result<Self> {
        register_class();
        let state = Box::new(State {
            formats: Formats::register(),
            on_copy: RefCell::new(Box::new(on_copy)),
            writing: Cell::new(false),
            own: Cell::new(None),
            retries: Cell::new(0),
        });
        // SAFETY: takes no pointers; None asks for this executable's module.
        let instance = unsafe { GetModuleHandleW(None) }.ok().map(Into::into);
        // SAFETY: the class is registered above and the strings are static; HWND_MESSAGE makes it message-only.
        let hwnd = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                CLASS,
                w!("Mochi clipboard"),
                WINDOW_STYLE(0),
                0,
                0,
                0,
                0,
                Some(HWND_MESSAGE),
                None,
                instance,
                None,
            )
        }?;
        // SAFETY: the pointer stays valid while the window exists: `drop` clears it before releasing `state`.
        unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, &*state as *const State as isize) };
        // SAFETY: `hwnd` is the window just created on this thread.
        if let Err(error) = unsafe { AddClipboardFormatListener(hwnd) } {
            // SAFETY: as above; nothing else refers to the window yet.
            let _ = unsafe { DestroyWindow(hwnd) };
            return Err(error);
        }
        Ok(Self { hwnd, state })
    }

    /// Puts `text` on the clipboard. A secret also carries the formats that keep it out of Windows' clipboard
    /// history and cloud clipboard (and other watchers that respect them). The watcher does not report it.
    pub fn set_text(&self, text: &str, secret: bool) -> crate::Result<()> {
        let units: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
        // SAFETY: a u16 slice is readable as twice as many bytes.
        let bytes = unsafe { std::slice::from_raw_parts(units.as_ptr().cast::<u8>(), units.len() * 2) };
        self.state.writing.set(true);
        let written = (|| {
            let _open = Opened::new(self.hwnd)?;
            // SAFETY: the clipboard is open for this window.
            unsafe { EmptyClipboard() }?;
            put(CF_UNICODETEXT, bytes)?;
            if secret {
                let formats = &self.state.formats;
                for format in [formats.exclude, formats.history, formats.cloud].into_iter().filter(|&f| f != 0) {
                    put(format, &0u32.to_ne_bytes())?;
                }
            }
            Ok(())
        })();
        // SAFETY: takes no arguments.
        self.state.own.set(Some(unsafe { GetClipboardSequenceNumber() }));
        self.state.writing.set(false);
        written
    }
}

impl Drop for ClipboardWatcher {
    fn drop(&mut self) {
        // SAFETY: `hwnd` is this watcher's window; clearing the user data first means no message reaches `state`
        // once it is released.
        unsafe {
            let _ = RemoveClipboardFormatListener(self.hwnd);
            SetWindowLongPtrW(self.hwnd, GWLP_USERDATA, 0);
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

/// Puts `text` on the clipboard as Unicode text, with `owner` (a window of the calling thread) as the clipboard's
/// window. A clipboard watcher reports it like any other copy.
pub fn put_text(owner: &crate::window::Window, text: &str) -> crate::Result<()> {
    let units: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    // SAFETY: a u16 slice is readable as twice as many bytes.
    let bytes = unsafe { std::slice::from_raw_parts(units.as_ptr().cast::<u8>(), units.len() * 2) };
    let _open = Opened::new(owner.hwnd())?;
    // SAFETY: the clipboard is open for `owner`.
    unsafe { EmptyClipboard() }?;
    put(CF_UNICODETEXT, bytes)
}

/// The clipboard for the text fields in a window of the calling thread.
impl mochi_ui::edit::Clipboard for crate::window::Window {
    fn get(&self) -> Option<String> {
        let _open = Opened::new(self.hwnd()).ok()?;
        text()
    }

    fn set(&self, text: &str) -> bool {
        put_text(self, text).is_ok()
    }
}

/// Puts a picture on the clipboard, as `CF_DIB` lays it out. The clipboard needs a window of the calling thread, so
/// it gets one for the moment.
pub(crate) fn put_picture(dib: &[u8]) -> crate::Result<()> {
    use crate::window::{Window, WindowKind, WindowSpec};
    let spec = WindowSpec { title: "Mochi clipboard", kind: WindowKind::Hidden, rect: Default::default() };
    let owner = Window::create(&spec, |_, _| {})?;
    let written = (|| {
        let _open = Opened::new(owner.hwnd())?;
        // SAFETY: the clipboard is open for `owner`.
        unsafe { EmptyClipboard() }?;
        put(CF_DIB, dib)
    })();
    owner.destroy();
    written
}

/// Encrypts `data` for the current user (DPAPI); only this user on this machine can decrypt it.
pub fn protect(data: &[u8]) -> crate::Result<Vec<u8>> {
    let input = blob(data)?;
    let mut output = CRYPT_INTEGER_BLOB::default();
    // SAFETY: `input` points at `data`, which DPAPI only reads; `output` receives a block freed in `take`.
    unsafe { CryptProtectData(&input, PCWSTR::null(), None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut output) }?;
    Ok(take(output))
}

/// Decrypts what `protect` made, for the same user.
pub fn unprotect(data: &[u8]) -> crate::Result<Vec<u8>> {
    let input = blob(data)?;
    let mut output = CRYPT_INTEGER_BLOB::default();
    // SAFETY: as in `protect`.
    unsafe { CryptUnprotectData(&input, None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut output) }?;
    Ok(take(output))
}

fn blob(data: &[u8]) -> crate::Result<CRYPT_INTEGER_BLOB> {
    let length = u32::try_from(data.len()).map_err(|_| crate::Error::from(windows::Win32::Foundation::E_INVALIDARG))?;
    Ok(CRYPT_INTEGER_BLOB { cbData: length, pbData: data.as_ptr().cast_mut() })
}

/// Copies DPAPI's output and frees it.
fn take(output: CRYPT_INTEGER_BLOB) -> Vec<u8> {
    if output.pbData.is_null() {
        return Vec::new();
    }
    // SAFETY: DPAPI returned `cbData` readable bytes at `pbData`; they are copied before being freed.
    let bytes = unsafe { std::slice::from_raw_parts(output.pbData, output.cbData as usize) }.to_vec();
    // SAFETY: DPAPI allocates its output with LocalAlloc and leaves freeing it to the caller.
    unsafe { LocalFree(Some(HLOCAL(output.pbData.cast()))) };
    bytes
}

/// The clipboard, open for one window; closed again on drop.
struct Opened;

impl Opened {
    /// Tries a few times, briefly, since other apps hold the clipboard while they write it.
    fn new(hwnd: HWND) -> crate::Result<Self> {
        let mut tries = 0;
        loop {
            // SAFETY: `hwnd` is a window of this thread.
            match unsafe { OpenClipboard(Some(hwnd)) } {
                Ok(()) => return Ok(Self),
                Err(error) if tries + 1 >= OPEN_TRIES => return Err(error),
                Err(_) => tries += 1,
            }
            std::thread::sleep(OPEN_PAUSE);
        }
    }
}

impl Drop for Opened {
    fn drop(&mut self) {
        // SAFETY: this thread opened the clipboard in `Opened::new`.
        let _ = unsafe { CloseClipboard() };
    }
}

/// A global memory block, locked for reading or writing; unlocked on drop.
struct Locked {
    global: HGLOBAL,
    pointer: *mut core::ffi::c_void,
    size: usize,
}

impl Locked {
    fn new(global: HGLOBAL) -> Option<Self> {
        // SAFETY: `global` is a global memory handle from the clipboard or `GlobalAlloc`.
        let pointer = unsafe { GlobalLock(global) };
        // SAFETY: as above.
        let size = unsafe { GlobalSize(global) };
        (!pointer.is_null()).then_some(Self { global, pointer, size })
    }
}

impl Drop for Locked {
    fn drop(&mut self) {
        // SAFETY: locked in `Locked::new`; reports an "error" when the lock count reaches zero, which is fine.
        let _ = unsafe { GlobalUnlock(self.global) };
    }
}

/// The open clipboard's text, unless there is none, it is blank, or it is longer than `MAX_TEXT`.
fn text() -> Option<String> {
    // SAFETY: the clipboard is open; the handle stays the clipboard's and is only read.
    let handle = unsafe { GetClipboardData(CF_UNICODETEXT) }.ok()?;
    let locked = Locked::new(HGLOBAL(handle.0))?;
    let units = (locked.size / 2).min(MAX_TEXT + 1);
    // SAFETY: the locked block holds `size` bytes, and global memory is aligned for u16.
    let all = unsafe { std::slice::from_raw_parts(locked.pointer.cast::<u16>(), units) };
    let end = all.iter().position(|&u| u == 0)?;
    let text = &all[..end];
    (!text.is_empty()).then(|| String::from_utf16_lossy(text))
}

/// A DWORD the open clipboard holds in `format`, if it has one.
fn dword(format: u32) -> Option<u32> {
    // SAFETY: the clipboard is open; the handle stays the clipboard's and is only read.
    let handle = unsafe { GetClipboardData(format) }.ok()?;
    let locked = Locked::new(HGLOBAL(handle.0))?;
    // SAFETY: the block holds at least four bytes, checked first; the read does not assume alignment.
    (locked.size >= 4).then(|| unsafe { locked.pointer.cast::<u32>().read_unaligned() })
}

/// Reads the clipboard: None when it stayed busy, Some(None) when it holds no text to report.
fn read(hwnd: HWND, formats: &Formats) -> Option<Option<Copied>> {
    let _open = Opened::new(hwnd).ok()?;
    Some(text().map(|text| Copied { text, secret: formats.secret() }))
}

/// Puts a copy of `bytes` on the open clipboard in `format`.
fn put(format: u32, bytes: &[u8]) -> crate::Result<()> {
    // SAFETY: allocates a block of `bytes.len()` bytes; freed below unless the clipboard takes it.
    let global = unsafe { GlobalAlloc(GMEM_MOVEABLE, bytes.len()) }?;
    let Some(locked) = Locked::new(global) else {
        // SAFETY: the block was allocated above and is not shared.
        let _ = unsafe { GlobalFree(Some(global)) };
        return Err(crate::Error::from_thread());
    };
    // SAFETY: the locked block is at least `bytes.len()` long and nothing else uses it yet.
    unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), locked.pointer.cast::<u8>(), bytes.len()) };
    drop(locked);
    // SAFETY: the clipboard is open and emptied by this thread; on success it owns the block.
    match unsafe { SetClipboardData(format, Some(HANDLE(global.0))) } {
        Ok(_) => Ok(()),
        Err(error) => {
            // SAFETY: the clipboard did not take the block, so it is still ours to free.
            let _ = unsafe { GlobalFree(Some(global)) };
            Err(error)
        }
    }
}

fn register_class() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        // SAFETY: takes no pointers; None asks for this executable's module.
        let instance = unsafe { GetModuleHandleW(None) }.unwrap_or_default();
        let class = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(watcher_proc),
            hInstance: instance.into(),
            lpszClassName: CLASS,
            ..Default::default()
        };
        // SAFETY: `class` is fully initialised and its strings are static.
        unsafe { RegisterClassExW(&class) };
    });
}

unsafe extern "system" fn watcher_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let retry = msg == WM_TIMER && wparam.0 == RETRY_TIMER;
    if msg == WM_CLIPBOARDUPDATE || retry {
        // SAFETY: reads this window's own user data.
        let raw = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *const State;
        if !raw.is_null() {
            // SAFETY: the pointer is the watcher's boxed `State`, which outlives the user data (see `drop`).
            let state = unsafe { &*raw };
            // A new copy replaces a retry still waiting for the clipboard.
            // SAFETY: the timer, if any, was set on this window by `State::changed`.
            let _ = unsafe { KillTimer(Some(hwnd), RETRY_TIMER) };
            if !retry {
                state.retries.set(0);
            }
            state.changed(hwnd);
        }
        return LRESULT(0);
    }
    // SAFETY: passes the message on unchanged.
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn protects_for_this_user() {
        let secret = "hunter2 ✓".as_bytes();
        let sealed = protect(secret).unwrap();
        assert_ne!(sealed, secret);
        assert_eq!(unprotect(&sealed).unwrap(), secret);
        assert!(unprotect(b"not sealed").is_err());
    }
}
