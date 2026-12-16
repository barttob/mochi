//! COM for the calling thread while a guard lives, shared by the modules that create COM objects.

use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};

/// COM for the calling thread while it lives. A thread already in another apartment keeps it, which serves every
/// caller here just as well.
pub(crate) struct Com(bool);

impl Com {
    pub(crate) fn init() -> Self {
        // RPC_E_CHANGED_MODE (already in another apartment) is a failure that must not be balanced by an uninit.
        let result = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        Self(result.is_ok())
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        if self.0 {
            unsafe { CoUninitialize() };
        }
    }
}
