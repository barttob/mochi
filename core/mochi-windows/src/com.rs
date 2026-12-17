//! COM for the calling thread while a guard lives, shared by the modules that create COM objects.

use windows::Win32::System::Com::{
    COINIT, COINIT_APARTMENTTHREADED, COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize,
};

/// COM for the calling thread while it lives. A thread already in another apartment keeps it, which serves every
/// caller here just as well.
pub(crate) struct Com(bool);

impl Com {
    pub(crate) fn init() -> Self {
        Self::enter(COINIT_MULTITHREADED)
    }

    /// Like `init`, but a thread without an apartment gets a single-threaded one, which shell objects such as
    /// shortcuts expect.
    pub(crate) fn init_single_threaded() -> Self {
        Self::enter(COINIT_APARTMENTTHREADED)
    }

    fn enter(apartment: COINIT) -> Self {
        // RPC_E_CHANGED_MODE (already in another apartment) is a failure that must not be balanced by an uninit.
        let result = unsafe { CoInitializeEx(None, apartment) };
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
