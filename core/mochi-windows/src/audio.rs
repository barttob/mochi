//! Audio devices: the active outputs and inputs with their names, the default of each, change notices, and choosing
//! the default.

use std::ffi::c_void;

use mochi_core::events::{AudioDevice, AudioState};
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Foundation::{E_INVALIDARG, PROPERTYKEY};
use windows::Win32::Media::Audio::{
    DEVICE_STATE, DEVICE_STATE_ACTIVE, EDataFlow, ERole, IMMDevice, IMMDeviceEnumerator, IMMNotificationClient,
    IMMNotificationClient_Impl, MMDeviceEnumerator, eCapture, eCommunications, eConsole, eMultimedia, eRender,
};
use windows::Win32::System::Com::StructuredStorage::{PropVariantClear, PropVariantToBSTR};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance, CoTaskMemFree, STGM_READ};
use windows::core::{GUID, HRESULT, HSTRING, PCWSTR};
use windows_core::{IUnknown, IUnknown_Vtbl, implement, interface};

use crate::com::Com;

/// The class behind `IPolicyConfig`, which Windows' own sound settings use to choose the default device.
const CLSID_POLICY_CONFIG: GUID = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);

/// Windows' undocumented interface for device settings (Windows 7 and later), with COM's method names.
#[allow(non_snake_case, dead_code)]
mod policy {
    use super::*;

    /// Only `SetDefaultEndpoint` is called; the slots before it are declared so it sits at the right place in the
    /// table, with opaque pointer types.
    #[interface("f8679f50-850a-41cf-9c72-430f290290c8")]
    pub(super) unsafe trait IPolicyConfig: IUnknown {
        fn GetMixFormat(&self, device: PCWSTR, format: *mut *mut c_void) -> HRESULT;
        fn GetDeviceFormat(&self, device: PCWSTR, default: i32, format: *mut *mut c_void) -> HRESULT;
        fn ResetDeviceFormat(&self, device: PCWSTR) -> HRESULT;
        fn SetDeviceFormat(&self, device: PCWSTR, endpoint: *mut c_void, mix: *mut c_void) -> HRESULT;
        fn GetProcessingPeriod(&self, device: PCWSTR, default: i32, period: *mut i64, minimum: *mut i64) -> HRESULT;
        fn SetProcessingPeriod(&self, device: PCWSTR, period: *mut i64) -> HRESULT;
        fn GetShareMode(&self, device: PCWSTR, mode: *mut c_void) -> HRESULT;
        fn SetShareMode(&self, device: PCWSTR, mode: *mut c_void) -> HRESULT;
        fn GetPropertyValue(&self, device: PCWSTR, key: *const PROPERTYKEY, value: *mut c_void) -> HRESULT;
        fn SetPropertyValue(&self, device: PCWSTR, key: *const PROPERTYKEY, value: *mut c_void) -> HRESULT;
        pub(super) fn SetDefaultEndpoint(&self, device: PCWSTR, role: ERole) -> HRESULT;
    }
}
use policy::IPolicyConfig;

/// Follows the audio devices. Create and use it on one thread; `on_change` runs on a Windows audio thread whenever
/// a device comes, goes, is renamed or becomes the default output or input, and must not block or call back in here.
pub struct AudioWatcher {
    enumerator: IMMDeviceEnumerator,
    client: IMMNotificationClient,
    /// Last, so COM ends only after the objects above are released.
    _com: Com,
}

impl AudioWatcher {
    pub fn start(on_change: impl Fn() + Send + Sync + 'static) -> crate::Result<Self> {
        let com = Com::init();
        let enumerator: IMMDeviceEnumerator = unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)? };
        let client: IMMNotificationClient = Notifier(Box::new(on_change)).into();
        unsafe { enumerator.RegisterEndpointNotificationCallback(&client)? };
        Ok(Self { enumerator, client, _com: com })
    }

    /// The active output and input devices, in Windows' order, and the default of each (for games and system
    /// sounds, which is what the sound settings show). Volumes and apps are left empty.
    pub fn state(&self) -> crate::Result<AudioState> {
        let devices = self.devices(eRender)?;
        let inputs = self.devices(eCapture)?;
        Ok(AudioState {
            devices,
            default: self.default(eRender),
            inputs,
            default_input: self.default(eCapture),
            ..AudioState::default()
        })
    }

    fn devices(&self, flow: EDataFlow) -> crate::Result<Vec<AudioDevice>> {
        let collection = unsafe { self.enumerator.EnumAudioEndpoints(flow, DEVICE_STATE_ACTIVE)? };
        let count = unsafe { collection.GetCount()? };
        let mut devices = Vec::with_capacity(count as usize);
        for index in 0..count {
            // A device that goes away while being read is left out; its removal brings a fresh read anyway.
            let Ok(device) = (unsafe { collection.Item(index) }) else { continue };
            if let (Ok(id), Ok(name)) = (id(&device), friendly_name(&device)) {
                devices.push(AudioDevice { id, name });
            }
        }
        Ok(devices)
    }

    /// No default is not an error: it is how a machine without an active device of this flow looks.
    fn default(&self, flow: EDataFlow) -> Option<String> {
        let device = unsafe { self.enumerator.GetDefaultAudioEndpoint(flow, eConsole) }.ok()?;
        id(&device).ok()
    }

    /// Makes the active output device `id` the default for every role, as the sound settings do. False, without
    /// change, when `id` is not an active output.
    pub fn set_default(&self, id: &str) -> crate::Result<bool> {
        self.choose(eRender, id)
    }

    /// Makes the active input device `id` the default for every role. False, without change, when `id` is not an
    /// active input.
    pub fn set_default_input(&self, id: &str) -> crate::Result<bool> {
        self.choose(eCapture, id)
    }

    /// Ids of devices that are not active in `flow` are refused before reaching the undocumented interface.
    fn choose(&self, flow: EDataFlow, id: &str) -> crate::Result<bool> {
        if !self.devices(flow)?.iter().any(|device| device.id == id) {
            return Ok(false);
        }
        let policy: IPolicyConfig = unsafe { CoCreateInstance(&CLSID_POLICY_CONFIG, None, CLSCTX_ALL)? };
        let id = HSTRING::from(id);
        for role in [eConsole, eMultimedia, eCommunications] {
            unsafe { policy.SetDefaultEndpoint(PCWSTR(id.as_ptr()), role) }.ok()?;
        }
        Ok(true)
    }
}

impl Drop for AudioWatcher {
    fn drop(&mut self) {
        // Fails only when the client was never registered, which `start` rules out.
        let _ = unsafe { self.enumerator.UnregisterEndpointNotificationCallback(&self.client) };
    }
}

pub(crate) fn id(device: &IMMDevice) -> crate::Result<String> {
    let raw = unsafe { device.GetId()? };
    // SAFETY: GetId returns a NUL-terminated string that the caller owns and frees with CoTaskMemFree.
    let text = unsafe { raw.to_string() };
    unsafe { CoTaskMemFree(Some(raw.0 as *const c_void)) };
    text.map_err(|_| E_INVALIDARG.into())
}

pub(crate) fn friendly_name(device: &IMMDevice) -> crate::Result<String> {
    let store = unsafe { device.OpenPropertyStore(STGM_READ)? };
    let mut value = unsafe { store.GetValue(&PKEY_Device_FriendlyName)? };
    let name = unsafe { PropVariantToBSTR(&value) }.map(|text| text.to_string());
    // Clearing a value GetValue filled cannot fail.
    let _ = unsafe { PropVariantClear(&mut value) };
    name
}

/// Receives Windows' device notices and passes the ones that change `AudioState` on.
#[implement(IMMNotificationClient)]
struct Notifier(Box<dyn Fn() + Send + Sync>);

impl IMMNotificationClient_Impl for Notifier_Impl {
    fn OnDeviceStateChanged(&self, _device: &PCWSTR, _state: DEVICE_STATE) -> windows::core::Result<()> {
        (self.0)();
        Ok(())
    }

    fn OnDeviceAdded(&self, _device: &PCWSTR) -> windows::core::Result<()> {
        (self.0)();
        Ok(())
    }

    fn OnDeviceRemoved(&self, _device: &PCWSTR) -> windows::core::Result<()> {
        (self.0)();
        Ok(())
    }

    fn OnDefaultDeviceChanged(&self, flow: EDataFlow, role: ERole, _device: &PCWSTR) -> windows::core::Result<()> {
        if (flow == eRender || flow == eCapture) && role == eConsole {
            (self.0)();
        }
        Ok(())
    }

    fn OnPropertyValueChanged(&self, _device: &PCWSTR, key: &PROPERTYKEY) -> windows::core::Result<()> {
        // Devices change other properties (formats, volumes) often; only the name shows.
        if *key == PKEY_Device_FriendlyName {
            (self.0)();
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_devices_and_refuses_unknown_ids() {
        // Machines without the audio service (some CI runners) cannot list devices; nothing to check there.
        let Ok(watcher) = AudioWatcher::start(|| {}) else { return };
        assert!(!watcher.set_default("not a device").unwrap_or(false));
        assert!(!watcher.set_default_input("not a device").unwrap_or(false));
        let Ok(state) = watcher.state() else { return };
        for (devices, default) in [(&state.devices, &state.default), (&state.inputs, &state.default_input)] {
            assert!(devices.iter().all(|d| !d.id.is_empty() && !d.name.is_empty()));
            if let Some(default) = default {
                assert!(devices.iter().any(|d| d.id == *default));
            }
        }
        // An output's id is not an input's.
        if let Some(output) = state.devices.first() {
            assert!(!watcher.set_default_input(&output.id).unwrap_or(false));
        }
    }
}
