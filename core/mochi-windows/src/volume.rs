//! The volume and mute of the default output or input device: reading, changing, and change notices.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use mochi_core::events::VolumeLevel;
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Media::Audio::Endpoints::{
    IAudioEndpointVolume, IAudioEndpointVolumeCallback, IAudioEndpointVolumeCallback_Impl,
};
use windows::Win32::Media::Audio::{
    AUDIO_VOLUME_NOTIFICATION_DATA, DEVICE_STATE, EDataFlow, ERole, IMMDevice, IMMDeviceEnumerator,
    IMMNotificationClient, IMMNotificationClient_Impl, MMDeviceEnumerator, eCapture, eConsole, eRender,
};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance};
use windows::core::PCWSTR;
use windows_core::implement;

use crate::audio::{friendly_name, id};
use crate::com::Com;

/// Which default device a watcher follows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flow {
    /// Speakers or headphones (the default output for games and system sounds).
    Output,
    /// The microphone (the default input device).
    Input,
}

impl Flow {
    fn data_flow(self) -> EDataFlow {
        match self {
            Flow::Output => eRender,
            Flow::Input => eCapture,
        }
    }
}

/// The default device's volume, as Windows' sound settings show it.
#[derive(Clone, Debug, PartialEq)]
pub struct Volume {
    /// From 0 to 1.
    pub level: f32,
    pub muted: bool,
    /// What Windows calls the device, e.g. `Speakers (Realtek(R) Audio)`.
    pub device: String,
}

/// Follows the volume of the default device of one flow. Create and use it on one thread. `on_change` runs on a
/// Windows audio thread whenever the level or mute changes or another device becomes the default, and must not block
/// or call back in here: post a note to the owning thread, which then calls `volume`.
pub struct VolumeWatcher {
    flow: Flow,
    enumerator: IMMDeviceEnumerator,
    client: IMMNotificationClient,
    callback: IAudioEndpointVolumeCallback,
    /// Set by `client` when the default device changed, so the next call binds the new one.
    stale: Arc<AtomicBool>,
    /// The default device the callback is registered with; None until one is found.
    bound: Option<Bound>,
    /// Last, so COM ends only after the objects above are released.
    _com: Com,
}

/// A device and its volume control, with `VolumeWatcher::callback` registered on it.
struct Bound {
    id: String,
    device: IMMDevice,
    endpoint: IAudioEndpointVolume,
}

impl VolumeWatcher {
    pub fn start(flow: Flow, on_change: impl Fn() + Send + Sync + 'static) -> crate::Result<Self> {
        let com = Com::init();
        let enumerator: IMMDeviceEnumerator = unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)? };
        let on_change: Arc<dyn Fn() + Send + Sync> = Arc::new(on_change);
        // Stale from the start: the first call binds whatever device is the default by then.
        let stale = Arc::new(AtomicBool::new(true));
        let client: IMMNotificationClient =
            DefaultNotifier { flow: flow.data_flow(), stale: stale.clone(), on_change: on_change.clone() }.into();
        let callback: IAudioEndpointVolumeCallback = VolumeNotifier(on_change).into();
        unsafe { enumerator.RegisterEndpointNotificationCallback(&client)? };
        let mut watcher = Self { flow, enumerator, client, callback, stale, bound: None, _com: com };
        // A machine without a default device yet is not an error here; `volume` reports it.
        let _ = watcher.bound();
        Ok(watcher)
    }

    /// The default device's volume now. Moves its notices to a new default device when the default changed.
    pub fn volume(&mut self) -> crate::Result<Volume> {
        let bound = self.bound()?;
        let level = unsafe { bound.endpoint.GetMasterVolumeLevelScalar()? };
        let muted = unsafe { bound.endpoint.GetMute()? }.as_bool();
        let device = friendly_name(&bound.device)?;
        Ok(Volume { level: level.clamp(0.0, 1.0), muted, device })
    }

    /// One step up or down, as the volume keys do (Windows' own step size).
    pub fn step(&mut self, up: bool) -> crate::Result<()> {
        let endpoint = &self.bound()?.endpoint;
        if up {
            unsafe { endpoint.VolumeStepUp(std::ptr::null()) }
        } else {
            unsafe { endpoint.VolumeStepDown(std::ptr::null()) }
        }
    }

    pub fn toggle_mute(&mut self) -> crate::Result<()> {
        let endpoint = &self.bound()?.endpoint;
        let muted = unsafe { endpoint.GetMute()? }.as_bool();
        unsafe { endpoint.SetMute(!muted, std::ptr::null()) }
    }

    /// The default device's level and mute, without reading its name.
    pub fn level(&mut self) -> crate::Result<VolumeLevel> {
        let endpoint = &self.bound()?.endpoint;
        let level = unsafe { endpoint.GetMasterVolumeLevelScalar()? };
        let muted = unsafe { endpoint.GetMute()? }.as_bool();
        Ok(VolumeLevel { level: level.clamp(0.0, 1.0), muted })
    }

    /// Sets the default device's level, from 0 to 1, as the sound settings' slider does.
    pub fn set_level(&mut self, level: f32) -> crate::Result<()> {
        let endpoint = &self.bound()?.endpoint;
        unsafe { endpoint.SetMasterVolumeLevelScalar(level.clamp(0.0, 1.0), std::ptr::null()) }
    }

    pub fn set_mute(&mut self, muted: bool) -> crate::Result<()> {
        let endpoint = &self.bound()?.endpoint;
        unsafe { endpoint.SetMute(muted, std::ptr::null()) }
    }

    /// The default device and its volume control, binding the callback to a new default first when it changed.
    fn bound(&mut self) -> crate::Result<&Bound> {
        let stale = self.stale.swap(false, Ordering::AcqRel);
        match self.bound.take() {
            Some(bound) if !stale => Ok(self.bound.insert(bound)),
            old => self.rebind(old),
        }
    }

    /// Binds the current default device, keeping `old` when it still is the default.
    fn rebind(&mut self, old: Option<Bound>) -> crate::Result<&Bound> {
        let default = unsafe { self.enumerator.GetDefaultAudioEndpoint(self.flow.data_flow(), eConsole) };
        let found = default.and_then(|device| Ok((id(&device)?, device)));
        let (id, device) = match (found, old) {
            (Ok((id, _)), Some(old)) if old.id == id => return Ok(self.bound.insert(old)),
            (found, old) => {
                if let Some(old) = old {
                    old.unbind(&self.callback);
                }
                found?
            }
        };
        let endpoint: IAudioEndpointVolume = unsafe { device.Activate(CLSCTX_ALL, None)? };
        unsafe { endpoint.RegisterControlChangeNotify(&self.callback)? };
        Ok(self.bound.insert(Bound { id, device, endpoint }))
    }
}

impl Bound {
    fn unbind(self, callback: &IAudioEndpointVolumeCallback) {
        // Fails only for a device that is gone, which keeps no callbacks anyway.
        let _ = unsafe { self.endpoint.UnregisterControlChangeNotify(callback) };
    }
}

impl Drop for VolumeWatcher {
    fn drop(&mut self) {
        if let Some(bound) = self.bound.take() {
            bound.unbind(&self.callback);
        }
        // Fails only when the client was never registered, which `start` rules out.
        let _ = unsafe { self.enumerator.UnregisterEndpointNotificationCallback(&self.client) };
    }
}

/// Passes on level and mute changes of the bound device.
#[implement(IAudioEndpointVolumeCallback)]
struct VolumeNotifier(Arc<dyn Fn() + Send + Sync>);

impl IAudioEndpointVolumeCallback_Impl for VolumeNotifier_Impl {
    fn OnNotify(&self, _data: *mut AUDIO_VOLUME_NOTIFICATION_DATA) -> windows::core::Result<()> {
        (self.0)();
        Ok(())
    }
}

/// Marks the binding stale and passes the change on when another device becomes the default of its flow.
#[implement(IMMNotificationClient)]
struct DefaultNotifier {
    flow: EDataFlow,
    stale: Arc<AtomicBool>,
    on_change: Arc<dyn Fn() + Send + Sync>,
}

impl IMMNotificationClient_Impl for DefaultNotifier_Impl {
    fn OnDeviceStateChanged(&self, _device: &PCWSTR, _state: DEVICE_STATE) -> windows::core::Result<()> {
        Ok(())
    }

    fn OnDeviceAdded(&self, _device: &PCWSTR) -> windows::core::Result<()> {
        Ok(())
    }

    fn OnDeviceRemoved(&self, _device: &PCWSTR) -> windows::core::Result<()> {
        Ok(())
    }

    fn OnDefaultDeviceChanged(&self, flow: EDataFlow, role: ERole, _device: &PCWSTR) -> windows::core::Result<()> {
        if flow == self.flow && role == eConsole {
            self.stale.store(true, Ordering::Release);
            (self.on_change)();
        }
        Ok(())
    }

    fn OnPropertyValueChanged(&self, _device: &PCWSTR, _key: &PROPERTYKEY) -> windows::core::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::*;

    #[test]
    fn reads_each_flow_without_changing_it() {
        for flow in [Flow::Output, Flow::Input] {
            // Machines without the audio service (some CI runners) cannot watch at all.
            let Ok(mut watcher) = VolumeWatcher::start(flow, || {}) else { return };
            // No default device of this flow: nothing to read.
            if let Ok(volume) = watcher.volume() {
                assert!((0.0..=1.0).contains(&volume.level), "{flow:?}: {volume:?}");
                assert!(!volume.device.is_empty(), "{flow:?}: {volume:?}");
                // A second read keeps the binding and agrees.
                assert_eq!(watcher.volume().ok().map(|again| again.device), Some(volume.device));
            }
            let started = Instant::now();
            drop(watcher);
            assert!(started.elapsed() < Duration::from_secs(2), "{flow:?} took {:?} to stop", started.elapsed());
        }
    }
}
