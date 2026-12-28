//! The icons Explorer's classic tray holds now: those whose app added them where Mochi did not hear, and never adds
//! them again. Only the classic taskbar (which ExplorerPatcher brings back) keeps them in toolbars that can be read;
//! Windows 11's own has none.

use std::ffi::c_void;

use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::Diagnostics::Debug::ReadProcessMemory;
use windows::Win32::System::Memory::{
    MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_READWRITE, VirtualAllocEx, VirtualFreeEx,
};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_VM_OPERATION, PROCESS_VM_READ,
};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowExW, GetWindowThreadProcessId, SMTO_ABORTIFHUNG, SMTO_BLOCK, SendMessageTimeoutW, WM_USER,
};
use windows::core::{PCWSTR, w};

use crate::tray::{self, IconMessage};

const TB_GETBUTTON: u32 = WM_USER + 23;
const TB_BUTTONCOUNT: u32 = WM_USER + 24;
const TBSTATE_HIDDEN: u8 = 0x08;
/// A 64-bit `TBBUTTON`, and where its state and the app's data are.
const BUTTON: usize = 32;
const BUTTON_STATE: usize = 8;
const BUTTON_DATA: usize = 16;
/// How long Explorer may take to answer.
const ANSWER_MS: u32 = 1000;

/// The icons in the tray of `taskbar` (Explorer's) and in its overflow, each as the message that adds it. None when
/// this taskbar has no toolbars with icons in them, or does not answer.
pub(crate) fn icons(taskbar: HWND) -> Option<Vec<IconMessage>> {
    let toolbars = toolbars(taskbar);
    if toolbars.is_empty() {
        return None;
    }
    let mut explorer = Reader::open(process_of(taskbar))?;
    let mut icons = Vec::new();
    for toolbar in toolbars {
        for index in 0..send(toolbar, TB_BUTTONCOUNT, 0, 0)?.0 as usize {
            let Some(button) = explorer.button(toolbar, index)? else { continue };
            let data = usize::from_le_bytes(button[BUTTON_DATA..BUTTON_DATA + 8].try_into().ok()?);
            if button[BUTTON_STATE] & TBSTATE_HIDDEN != 0 || data == 0 {
                continue;
            }
            let mut record = [0u8; tray::RECORD];
            if explorer.read(data, &mut record)
                && let Some(icon) = tray::from_record(&record)
                && tray::alive(icon.owner)
            {
                icons.push(icon);
            }
        }
    }
    (!icons.is_empty()).then_some(icons)
}

fn toolbars(taskbar: HWND) -> Vec<HWND> {
    const TOOLBAR: PCWSTR = w!("ToolbarWindow32");
    let find = |parent, class| unsafe { FindWindowExW(parent, None, class, PCWSTR::null()) }.ok();
    let promoted = find(Some(taskbar), w!("TrayNotifyWnd"))
        .and_then(|area| find(Some(area), w!("SysPager")))
        .and_then(|pager| find(Some(pager), TOOLBAR));
    let overflow = find(None, w!("NotifyIconOverflowWindow"))
        .filter(|&window| process_of(window) == process_of(taskbar))
        .and_then(|window| find(Some(window), TOOLBAR));
    promoted.into_iter().chain(overflow).collect()
}

fn process_of(window: HWND) -> u32 {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(window, Some(&mut pid)) };
    pid
}

/// None when Explorer did not answer in time.
fn send(to: HWND, message: u32, wparam: usize, lparam: isize) -> Option<LRESULT> {
    let mut result = 0usize;
    let flags = SMTO_ABORTIFHUNG | SMTO_BLOCK;
    let sent = unsafe {
        SendMessageTimeoutW(to, message, WPARAM(wparam), LPARAM(lparam), flags, ANSWER_MS, Some(&mut result))
    };
    (sent.0 != 0).then_some(LRESULT(result as isize))
}

/// Explorer's process, with a block in it for the buttons its toolbars copy out.
struct Reader {
    process: HANDLE,
    block: *mut c_void,
    /// Explorer may still write to the block, so it must stay.
    in_use: bool,
}

impl Reader {
    fn open(pid: u32) -> Option<Self> {
        let access = PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_VM_OPERATION | PROCESS_VM_READ;
        let process = unsafe { OpenProcess(access, false, pid) }.ok()?;
        let block = unsafe { VirtualAllocEx(process, None, BUTTON, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE) };
        let reader = Self { process, block, in_use: false };
        (!block.is_null()).then_some(reader)
    }

    /// One `TBBUTTON`; Some(None) when the toolbar has no such button any more, None when it did not answer.
    fn button(&mut self, toolbar: HWND, index: usize) -> Option<Option<[u8; BUTTON]>> {
        let Some(answer) = send(toolbar, TB_GETBUTTON, index, self.block as isize) else {
            self.in_use = true;
            return None;
        };
        let mut button = [0u8; BUTTON];
        Some((answer.0 != 0 && self.read(self.block as usize, &mut button)).then_some(button))
    }

    /// Fills `into` from Explorer's memory at `from`; false when that is not all there.
    fn read(&self, from: usize, into: &mut [u8]) -> bool {
        unsafe { ReadProcessMemory(self.process, from as *const _, into.as_mut_ptr().cast(), into.len(), None) }.is_ok()
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        // Freed while a late answer is still being written, the block would take Explorer down.
        if !self.block.is_null() && !self.in_use {
            let _ = unsafe { VirtualFreeEx(self.process, self.block, 0, MEM_RELEASE) };
        }
        let _ = unsafe { CloseHandle(self.process) };
    }
}
