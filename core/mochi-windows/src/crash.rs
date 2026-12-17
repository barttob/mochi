//! Native crashes (access violations and other unhandled exceptions): one last call to write a report.

use std::sync::Mutex;

use windows::Win32::Foundation::HMODULE;
use windows::Win32::System::Diagnostics::Debug::{
    EXCEPTION_CONTINUE_SEARCH, EXCEPTION_POINTERS, SetUnhandledExceptionFilter,
};
use windows::Win32::System::LibraryLoader::{
    GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, GetModuleFileNameW,
    GetModuleHandleExW,
};
use windows::core::PCWSTR;

/// What Windows says about an unhandled exception.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NativeCrash {
    /// The exception code, e.g. 0xC0000005 for an access violation.
    pub code: u32,
    /// Where it happened, as the file name of the module (`mochi.exe`, `ntdll.dll`) and the offset in it.
    pub module: String,
    pub offset: usize,
}

/// The report to make; taken out by the first crash, so it runs once even when threads crash together.
static REPORT: Mutex<Option<fn(&NativeCrash)>> = Mutex::new(None);

/// Calls `report` once, on the crashing thread, when the process is about to die of an unhandled exception; the
/// process then ends as it would have. `report` must not allocate much or take locks other threads may hold.
pub fn on_native_crash(report: fn(&NativeCrash)) {
    *REPORT.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(report);
    unsafe { SetUnhandledExceptionFilter(Some(on_exception)) };
}

unsafe extern "system" fn on_exception(info: *const EXCEPTION_POINTERS) -> i32 {
    // Never wait here: a thread that crashed while holding the lock would hang the process instead of ending it.
    let report = REPORT.try_lock().ok().and_then(|mut report| report.take());
    if let Some(report) = report {
        // SAFETY: Windows passes valid exception pointers to the filter for the duration of the call.
        let record = unsafe { info.as_ref() }.and_then(|info| unsafe { info.ExceptionRecord.as_ref() });
        if let Some(record) = record {
            let address = record.ExceptionAddress as usize;
            let (module, offset) = module_of(address).unwrap_or_else(|| (String::new(), address));
            report(&NativeCrash { code: record.ExceptionCode.0 as u32, module, offset });
        }
    }
    EXCEPTION_CONTINUE_SEARCH
}

/// The file name of the module holding `address`, and the offset from its start.
fn module_of(address: usize) -> Option<(String, usize)> {
    let mut module = HMODULE::default();
    let flags = GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT;
    unsafe { GetModuleHandleExW(flags, PCWSTR(address as *const u16), &mut module) }.ok()?;
    let mut path = [0u16; 512];
    let len = unsafe { GetModuleFileNameW(Some(module), &mut path) } as usize;
    let path = &path[..len.min(path.len())];
    let name = path.rsplit(|&unit| unit == u16::from(b'\\')).next().unwrap_or(path);
    Some((String::from_utf16_lossy(name), address - module.0 as usize))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_the_module_holding_an_address() {
        let address = module_of as fn(usize) -> Option<(String, usize)> as usize;
        let (module, offset) = module_of(address).unwrap();
        let exe = std::env::current_exe().unwrap();
        assert!(exe.file_name().unwrap().eq_ignore_ascii_case(&module), "{module}");
        assert!(offset > 0 && offset < address);
    }
}
