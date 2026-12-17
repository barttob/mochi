//! Bluetooth: the radio and paired devices (connected, kind, battery), switching the radio, connecting audio devices.
//!
//! Paired devices come from device watchers over Windows' association endpoints; battery levels from a second watcher
//! over the device nodes of the paired devices' containers. Watcher and radio callbacks run on Windows thread-pool
//! threads: they only update the shared lists and call `on_change`. Everything else runs on the owner's thread.

use std::collections::BTreeMap;
use std::ffi::c_void;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use mochi_core::events::{BluetoothDevice, BluetoothKind, BluetoothState};
use windows::Devices::Bluetooth::{BluetoothDevice as ClassicDevice, BluetoothLEDevice};
use windows::Devices::Enumeration::{DeviceInformation, DeviceInformationKind, DeviceInformationUpdate, DeviceWatcher};
use windows::Devices::Radios::{Radio, RadioAccessStatus, RadioKind, RadioState};
use windows::Foundation::{IPropertyValue, PropertyType, TypedEventHandler};
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_ContainerId;
use windows::Win32::Foundation::{E_ACCESSDENIED, E_FAIL, E_INVALIDARG, E_NOTIMPL};
use windows::Win32::Media::Audio::{
    DEVICE_STATE, DEVICE_STATEMASK_ALL, IDeviceTopology, IMMDevice, IMMDeviceEnumerator, IPart, MMDeviceEnumerator,
    eAll,
};
use windows::Win32::Media::KernelStreaming::{
    IKsControl, KSIDENTIFIER, KSIDENTIFIER_0, KSIDENTIFIER_0_0, KSPROPERTY_ONESHOT_DISCONNECT,
    KSPROPERTY_ONESHOT_RECONNECT, KSPROPERTY_TYPE_GET, KSPROPSETID_BtAudio,
};
use windows::Win32::System::Com::StructuredStorage::{PropVariantClear, PropVariantToGUID};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance, CoTaskMemFree, STGM_READ};
use windows::core::{GUID, HSTRING, Interface, Ref, h};

use crate::com::Com;

const IS_CONNECTED: &HSTRING = h!("System.Devices.Aep.IsConnected");
const ENDPOINT_CONTAINER: &HSTRING = h!("System.Devices.Aep.ContainerId");
/// The major class of a classic device's Class of Device (4 is audio/video, 5 peripheral).
const MAJOR_CLASS: &HSTRING = h!("System.Devices.Aep.Bluetooth.Cod.Major");
/// The category of a Bluetooth LE device's GAP appearance (0x0F is a human interface device).
const APPEARANCE: &HSTRING = h!("System.Devices.Aep.Bluetooth.Le.Appearance.Category");
const NODE_CONTAINER: &HSTRING = h!("System.Devices.ContainerId");
/// The battery level, in percent, that Windows' Bluetooth drivers put on one device node of a device (the hands-free
/// gateway of a headset, the device node of a Bluetooth LE device) and that Settings shows. Not documented.
const BATTERY: &HSTRING = h!("{104EA319-6EE2-4701-BD47-8DDBF425BBE5} 2");

/// How long `start` waits for the first lists, so the first state already holds the paired devices.
const ENUMERATION_WAIT: Duration = Duration::from_secs(2);

/// Follows the Bluetooth radio and paired devices. Create and use it on one thread; `on_change` runs on Windows
/// thread-pool threads whenever the radio, a paired device or a battery level changes, and must not block.
pub struct BluetoothWatcher {
    shared: Arc<Shared>,
    radio: Option<(Radio, i64)>,
    /// Device nodes of the paired devices' containers, for battery levels.
    batteries: Option<Watch>,
    /// The containers `batteries` covers, sorted.
    covered: Vec<u128>,
    /// Radios coming and going (a USB adapter, a driver turned off).
    _radios: Watch,
    _paired: [Watch; 2],
    /// Last, so COM ends only after the objects above are released.
    _com: Com,
}

impl BluetoothWatcher {
    pub fn start(on_change: impl Fn() + Send + Sync + 'static) -> crate::Result<Self> {
        let com = Com::init();
        let shared =
            Arc::new(Shared { lists: Mutex::default(), enumerated: Condvar::new(), on_change: Box::new(on_change) });
        let wanted = [IS_CONNECTED, ENDPOINT_CONTAINER, MAJOR_CLASS, APPEARANCE];
        let endpoint = DeviceInformationKind::AssociationEndpoint;
        let paired = [
            Watch::start(
                &ClassicDevice::GetDeviceSelectorFromPairingState(true)?,
                &wanted,
                endpoint,
                List::Classic,
                &shared,
            )?,
            Watch::start(
                &BluetoothLEDevice::GetDeviceSelectorFromPairingState(true)?,
                &wanted,
                endpoint,
                List::Le,
                &shared,
            )?,
        ];
        let radios = Watch::start(
            &Radio::GetDeviceSelector()?,
            &[],
            DeviceInformationKind::DeviceInterface,
            List::Radios,
            &shared,
        )?;
        shared.wait_enumerated();
        shared.lists().radios_changed = false;
        let mut watcher = Self {
            radio: find_radio(&shared),
            shared,
            batteries: None,
            covered: Vec::new(),
            _radios: radios,
            _paired: paired,
            _com: com,
        };
        // The first read starts the battery watcher; waiting for it gives the first state its battery levels.
        watcher.state();
        watcher.shared.wait_enumerated();
        Ok(watcher)
    }

    /// The radio and the paired devices, connected ones first.
    pub fn state(&mut self) -> BluetoothState {
        if std::mem::take(&mut self.shared.lists().radios_changed) {
            self.forget_radio();
            self.radio = find_radio(&self.shared);
        }
        let radio = self.radio.as_ref().map(|(radio, _)| radio.State().is_ok_and(|state| state == RadioState::On));
        let (paired, batteries) = {
            let lists = self.shared.lists();
            let paired: Vec<_> = lists.paired.iter().flat_map(BTreeMap::values).map(describe).collect();
            let mut batteries = BTreeMap::new();
            for node in lists.nodes.values() {
                if let (Some(container), Some(level)) = (guid(node, NODE_CONTAINER), battery(number(node, BATTERY))) {
                    batteries.entry(container).or_insert(level);
                }
            }
            (paired, batteries)
        };
        let mut containers: Vec<u128> = paired.iter().filter_map(|(container, _)| *container).collect();
        containers.sort_unstable();
        containers.dedup();
        self.cover(containers);
        BluetoothState { radio, devices: assemble(paired, &batteries) }
    }

    /// Turns the radio on or off, as the Bluetooth switch in Settings does.
    pub fn set_radio(&self, on: bool) -> crate::Result<()> {
        let Some((radio, _)) = &self.radio else { return Err(E_NOTIMPL.into()) };
        if Radio::RequestAccessAsync()?.join()? != RadioAccessStatus::Allowed {
            return Err(E_ACCESSDENIED.into());
        }
        let state = if on { RadioState::On } else { RadioState::Off };
        match radio.SetStateAsync(state)?.join()? {
            RadioAccessStatus::Allowed => Ok(()),
            _ => Err(E_ACCESSDENIED.into()),
        }
    }

    /// Asks the paired device `id` to connect (true) or disconnect. Windows has no public way to do this; for audio
    /// devices the Bluetooth audio driver takes a one-shot request on the device's audio filters (what ToothTray
    /// does). Other devices, and drivers that refuse, return an error.
    pub fn connect(&self, id: &str, connect: bool) -> crate::Result<()> {
        let (container, device) = {
            let lists = self.shared.lists();
            describe(lists.paired.iter().find_map(|list| list.get(id)).ok_or(E_INVALIDARG)?)
        };
        let Some(container) = container.filter(|_| device.kind == BluetoothKind::Audio) else {
            return Err(E_NOTIMPL.into());
        };
        let mut done = false;
        for filter in audio_filters(GUID::from_u128(container))? {
            done |= one_shot(&filter, connect).is_ok();
        }
        if done { Ok(()) } else { Err(E_FAIL.into()) }
    }

    /// Points the battery watcher at `containers` when they changed.
    fn cover(&mut self, containers: Vec<u128>) {
        if containers == self.covered {
            return;
        }
        // The old watcher stops before its nodes are cleared; late events from it are ignored by generation.
        self.batteries = None;
        let generation = {
            let mut lists = self.shared.lists();
            lists.generation += 1;
            lists.nodes.clear();
            lists.generation
        };
        self.covered = containers;
        if self.covered.is_empty() {
            return;
        }
        let filter = HSTRING::from(container_filter(&self.covered));
        // Without it the devices are still listed, only without battery levels.
        self.batteries = Watch::start(
            &filter,
            &[NODE_CONTAINER, BATTERY],
            DeviceInformationKind::Device,
            List::Nodes(generation),
            &self.shared,
        )
        .ok();
    }

    fn forget_radio(&mut self) {
        if let Some((radio, token)) = self.radio.take() {
            // Fails only when the radio has gone, taking its handler with it.
            let _ = radio.RemoveStateChanged(token);
        }
    }
}

impl Drop for BluetoothWatcher {
    fn drop(&mut self) {
        self.forget_radio();
    }
}

/// Which list a watcher fills.
#[derive(Clone, Copy)]
enum List {
    Classic,
    Le,
    /// Device nodes, for the battery watcher of this generation.
    Nodes(u64),
    /// Only notes that radios came or went.
    Radios,
}

#[derive(Default)]
struct Lists {
    /// Paired classic and Bluetooth LE devices, by id.
    paired: [BTreeMap<String, DeviceInformation>; 2],
    /// Device nodes in the paired devices' containers, by id.
    nodes: BTreeMap<String, DeviceInformation>,
    /// The current battery watcher's generation; older watchers' late events are ignored.
    generation: u64,
    /// Watchers started whose first enumeration has not completed.
    enumerating: usize,
    radios_changed: bool,
}

/// What the callbacks share with the owner's thread.
struct Shared {
    lists: Mutex<Lists>,
    enumerated: Condvar,
    on_change: Box<dyn Fn() + Send + Sync>,
}

impl Shared {
    fn lists(&self) -> MutexGuard<'_, Lists> {
        self.lists.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Applies a watcher event to its list, then reports the change.
    fn change(&self, list: List, apply: impl FnOnce(&mut BTreeMap<String, DeviceInformation>)) {
        {
            let mut lists = self.lists();
            let lists = &mut *lists;
            match list {
                List::Classic => apply(&mut lists.paired[0]),
                List::Le => apply(&mut lists.paired[1]),
                List::Nodes(generation) if generation == lists.generation => apply(&mut lists.nodes),
                List::Nodes(_) => return,
                List::Radios => lists.radios_changed = true,
            }
        }
        (self.on_change)();
    }

    fn finished_enumerating(&self) {
        {
            let mut lists = self.lists();
            lists.enumerating = lists.enumerating.saturating_sub(1);
        }
        self.enumerated.notify_all();
        (self.on_change)();
    }

    /// Waits until every watcher started so far has listed what it found, at most `ENUMERATION_WAIT`.
    fn wait_enumerated(&self) {
        let lists = self.lists();
        let _ = self.enumerated.wait_timeout_while(lists, ENUMERATION_WAIT, |lists| lists.enumerating > 0);
    }
}

/// A running device watcher with its handlers; stopped and unhooked on drop.
struct Watch {
    watcher: DeviceWatcher,
    tokens: [i64; 4],
}

impl Watch {
    fn start(
        filter: &HSTRING,
        properties: &[&HSTRING],
        kind: DeviceInformationKind,
        list: List,
        shared: &Arc<Shared>,
    ) -> crate::Result<Self> {
        let properties: Vec<HSTRING> = properties.iter().map(|&key| key.clone()).collect();
        let watcher = DeviceInformation::CreateWatcherWithKindAqsFilterAndAdditionalProperties(
            filter,
            Some(&iterable(properties)),
            kind,
        )?;
        let s = shared.clone();
        let added = watcher.Added(&TypedEventHandler::new(move |_, info: Ref<DeviceInformation>| {
            if let Some(info) = info.as_ref()
                && let Ok(id) = info.Id()
            {
                s.change(list, |map| {
                    map.insert(id.to_string_lossy(), info.clone());
                });
            }
            Ok(())
        }))?;
        let s = shared.clone();
        let updated = watcher.Updated(&TypedEventHandler::new(move |_, update: Ref<DeviceInformationUpdate>| {
            if let Some(update) = update.as_ref()
                && let Ok(id) = update.Id()
            {
                s.change(list, |map| {
                    if let Some(info) = map.get(&id.to_string_lossy()) {
                        let _ = info.Update(update);
                    }
                });
            }
            Ok(())
        }))?;
        let s = shared.clone();
        let removed = watcher.Removed(&TypedEventHandler::new(move |_, update: Ref<DeviceInformationUpdate>| {
            if let Some(update) = update.as_ref()
                && let Ok(id) = update.Id()
            {
                s.change(list, |map| {
                    map.remove(&id.to_string_lossy());
                });
            }
            Ok(())
        }))?;
        let s = shared.clone();
        let completed = watcher.EnumerationCompleted(&TypedEventHandler::new(move |_, _| {
            s.finished_enumerating();
            Ok(())
        }))?;
        let watch = Self { watcher, tokens: [added, updated, removed, completed] };
        shared.lists().enumerating += 1;
        if let Err(error) = watch.watcher.Start() {
            shared.lists().enumerating -= 1;
            return Err(error);
        }
        Ok(watch)
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        let [added, updated, removed, completed] = self.tokens;
        // Stop fails only when the watcher has already stopped or aborted; the handlers go either way.
        let _ = self.watcher.Stop();
        let _ = self.watcher.RemoveAdded(added);
        let _ = self.watcher.RemoveUpdated(updated);
        let _ = self.watcher.RemoveRemoved(removed);
        let _ = self.watcher.RemoveEnumerationCompleted(completed);
    }
}

/// A WinRT iterable of `items`. `IIterable` lives in a crate Mochi does not name; the caller's parameter type picks it.
fn iterable<T: From<Vec<HSTRING>>>(items: Vec<HSTRING>) -> T {
    T::from(items)
}

/// The Bluetooth radio, followed for state changes; None when this PC has none.
fn find_radio(shared: &Arc<Shared>) -> Option<(Radio, i64)> {
    let radios = Radio::GetRadiosAsync().ok()?.join().ok()?;
    let radio = radios.into_iter().find(|radio| radio.Kind().is_ok_and(|kind| kind == RadioKind::Bluetooth))?;
    let s = shared.clone();
    let token = radio
        .StateChanged(&TypedEventHandler::new(move |_, _| {
            (s.on_change)();
            Ok(())
        }))
        .ok()?;
    Some((radio, token))
}

/// A paired device as listed, with its container (which groups a device's classic and LE entries and nodes).
fn describe(info: &DeviceInformation) -> (Option<u128>, BluetoothDevice) {
    let device = BluetoothDevice {
        id: info.Id().map(|id| id.to_string_lossy()).unwrap_or_default(),
        name: info.Name().map(|name| name.to_string_lossy()).unwrap_or_default(),
        kind: kind(number(info, MAJOR_CLASS), number(info, APPEARANCE)),
        connected: value(info, IS_CONNECTED).and_then(|value| value.GetBoolean().ok()).unwrap_or(false),
        battery: None,
    };
    (guid(info, ENDPOINT_CONTAINER), device)
}

fn value(info: &DeviceInformation, key: &HSTRING) -> Option<IPropertyValue> {
    info.Properties().ok()?.Lookup(key).ok()?.cast().ok()
}

fn number(info: &DeviceInformation, key: &HSTRING) -> Option<u32> {
    let value = value(info, key)?;
    match value.Type().ok()? {
        PropertyType::UInt8 => value.GetUInt8().ok().map(u32::from),
        PropertyType::UInt16 => value.GetUInt16().ok().map(u32::from),
        PropertyType::UInt32 => value.GetUInt32().ok(),
        PropertyType::Int32 => value.GetInt32().ok().and_then(|n| u32::try_from(n).ok()),
        _ => None,
    }
}

fn guid(info: &DeviceInformation, key: &HSTRING) -> Option<u128> {
    value(info, key)?.GetGuid().ok().map(|guid| guid.to_u128())
}

/// What a device is, from a classic device's major class or a Bluetooth LE device's appearance category.
fn kind(major_class: Option<u32>, appearance: Option<u32>) -> BluetoothKind {
    match (major_class, appearance) {
        // Classic: phone; audio/video; peripheral (keyboards, mice, game controllers).
        (Some(2), _) => BluetoothKind::Phone,
        (Some(4), _) => BluetoothKind::Audio,
        (Some(5), _) => BluetoothKind::Input,
        // LE: phone; human interface device and gaming; audio sink, audio source, wearable audio, hearing aid.
        (_, Some(0x01)) => BluetoothKind::Phone,
        (_, Some(0x0F | 0x2A)) => BluetoothKind::Input,
        (_, Some(0x21 | 0x22 | 0x25 | 0x29)) => BluetoothKind::Audio,
        _ => BluetoothKind::Other,
    }
}

/// A battery level as a percentage; anything above 100 is not one.
fn battery(raw: Option<u32>) -> Option<u8> {
    raw.filter(|&level| level <= 100).and_then(|level| u8::try_from(level).ok())
}

/// An AQS filter for the device nodes in `containers`.
fn container_filter(containers: &[u128]) -> String {
    let terms: Vec<String> = containers
        .iter()
        .map(|&container| format!("System.Devices.ContainerId:=\"{{{:?}}}\"", GUID::from_u128(container)))
        .collect();
    terms.join(" OR ")
}

/// The devices to show: one per container (classic entries come first and win, a device that is connected either
/// way is connected), each connected one with its container's battery level, connected ones first, then by name.
fn assemble(paired: Vec<(Option<u128>, BluetoothDevice)>, batteries: &BTreeMap<u128, u8>) -> Vec<BluetoothDevice> {
    let mut devices: Vec<(Option<u128>, BluetoothDevice)> = Vec::with_capacity(paired.len());
    for (container, device) in paired {
        match devices.iter_mut().find(|(seen, _)| container.is_some() && *seen == container) {
            Some((_, first)) => {
                first.connected |= device.connected;
                if first.kind == BluetoothKind::Other {
                    first.kind = device.kind;
                }
            }
            None => devices.push((container, device)),
        }
    }
    let mut devices: Vec<BluetoothDevice> = devices
        .into_iter()
        .map(|(container, mut device)| {
            // Drivers keep the last level of a device that went away; Settings shows it only while connected.
            device.battery = container.filter(|_| device.connected).and_then(|c| batteries.get(&c).copied());
            device
        })
        .collect();
    devices.sort_by_cached_key(|device| (!device.connected, device.name.to_lowercase(), device.id.clone()));
    devices
}

/// The kernel-streaming filters behind the audio endpoints (outputs and inputs, connected or not) in `container`.
fn audio_filters(container: GUID) -> crate::Result<Vec<IKsControl>> {
    let enumerator: IMMDeviceEnumerator = unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)? };
    let endpoints = unsafe { enumerator.EnumAudioEndpoints(eAll, DEVICE_STATE(DEVICE_STATEMASK_ALL))? };
    let mut seen = Vec::new();
    let mut filters = Vec::new();
    for index in 0..unsafe { endpoints.GetCount()? } {
        let Ok(endpoint) = (unsafe { endpoints.Item(index) }) else { continue };
        if endpoint_container(&endpoint).ok() != Some(container) {
            continue;
        }
        let Ok(id) = filter_id(&endpoint) else { continue };
        if seen.contains(&id) {
            continue;
        }
        let Ok(filter) = (unsafe { enumerator.GetDevice(&HSTRING::from(&id)) }) else { continue };
        if let Ok(control) = unsafe { filter.Activate::<IKsControl>(CLSCTX_ALL, None) } {
            filters.push(control);
        }
        seen.push(id);
    }
    Ok(filters)
}

fn endpoint_container(endpoint: &IMMDevice) -> crate::Result<GUID> {
    let store = unsafe { endpoint.OpenPropertyStore(STGM_READ)? };
    let mut value = unsafe { store.GetValue(&PKEY_Device_ContainerId)? };
    let container = unsafe { PropVariantToGUID(&value) };
    // Clearing a value GetValue filled cannot fail.
    let _ = unsafe { PropVariantClear(&mut value) };
    container
}

/// The id of the filter (device) that an endpoint's first connector leads to.
fn filter_id(endpoint: &IMMDevice) -> crate::Result<String> {
    let topology: IDeviceTopology = unsafe { endpoint.Activate(CLSCTX_ALL, None)? };
    let connector = unsafe { topology.GetConnector(0)? };
    let part: IPart = unsafe { connector.GetConnectedTo()? }.cast()?;
    let filter = unsafe { part.GetTopologyObject()? };
    let raw = unsafe { filter.GetDeviceId()? };
    // SAFETY: GetDeviceId returns a NUL-terminated string that the caller owns and frees with CoTaskMemFree.
    let text = unsafe { raw.to_string() };
    unsafe { CoTaskMemFree(Some(raw.0 as *const c_void)) };
    text.map_err(|_| E_INVALIDARG.into())
}

/// Sends the Bluetooth audio driver's one-shot reconnect or disconnect request to a filter.
fn one_shot(filter: &IKsControl, connect: bool) -> crate::Result<()> {
    let id = if connect { KSPROPERTY_ONESHOT_RECONNECT } else { KSPROPERTY_ONESHOT_DISCONNECT };
    let property = KSIDENTIFIER {
        Anonymous: KSIDENTIFIER_0 {
            Anonymous: KSIDENTIFIER_0_0 { Set: KSPROPSETID_BtAudio, Id: id.0 as u32, Flags: KSPROPERTY_TYPE_GET },
        },
    };
    let mut returned = 0;
    unsafe { filter.KsProperty(&property, size_of::<KSIDENTIFIER>() as u32, std::ptr::null_mut(), 0, &mut returned) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn device(id: &str, name: &str, kind: BluetoothKind, connected: bool) -> BluetoothDevice {
        BluetoothDevice { id: id.into(), name: name.into(), kind, connected, battery: None }
    }

    #[test]
    fn kind_follows_the_device_class() {
        assert_eq!(kind(Some(4), None), BluetoothKind::Audio);
        assert_eq!(kind(Some(5), None), BluetoothKind::Input);
        assert_eq!(kind(Some(2), None), BluetoothKind::Phone);
        assert_eq!(kind(Some(1), None), BluetoothKind::Other);
        // MX Master: appearance 962 is category 0x0F (HID), subcategory mouse.
        assert_eq!(kind(None, Some(962 >> 6)), BluetoothKind::Input);
        assert_eq!(kind(None, Some(0x25)), BluetoothKind::Audio);
        assert_eq!(kind(None, Some(0x01)), BluetoothKind::Phone);
        assert_eq!(kind(None, Some(0x03)), BluetoothKind::Other);
        assert_eq!(kind(None, None), BluetoothKind::Other);
    }

    #[test]
    fn battery_is_a_percentage() {
        assert_eq!(battery(Some(0)), Some(0));
        assert_eq!(battery(Some(25)), Some(25));
        assert_eq!(battery(Some(100)), Some(100));
        assert_eq!(battery(Some(255)), None);
        assert_eq!(battery(Some(70_000)), None);
        assert_eq!(battery(None), None);
    }

    #[test]
    fn assembles_one_device_per_container_connected_first() {
        let paired = vec![
            (Some(1), device("classic-buds", "Buds", BluetoothKind::Audio, false)),
            (Some(2), device("keyboard", "keyboard", BluetoothKind::Input, false)),
            (Some(3), device("mouse", "Mouse", BluetoothKind::Other, true)),
            (None, device("odd", "Odd", BluetoothKind::Other, false)),
            (Some(1), device("le-buds", "Buds", BluetoothKind::Audio, true)),
            (Some(3), device("mouse-le", "Mouse", BluetoothKind::Input, false)),
        ];
        let batteries = BTreeMap::from([(1, 80), (2, 40), (3, 25)]);
        let devices = assemble(paired, &batteries);
        let ids: Vec<&str> = devices.iter().map(|d| d.id.as_str()).collect();
        assert_eq!(ids, ["classic-buds", "mouse", "keyboard", "odd"]);
        assert!(devices[0].connected && devices[1].connected);
        assert_eq!(devices[0].battery, Some(80));
        assert_eq!(devices[1].kind, BluetoothKind::Input);
        assert_eq!(devices[1].battery, Some(25));
        // A disconnected device's last level is stale.
        assert_eq!(devices[2].battery, None);
    }

    #[test]
    fn filters_nodes_by_container() {
        let filter = container_filter(&[0x4c7d3a91_336e_5007_925d_0a36008dac68, 1]);
        assert_eq!(
            filter,
            "System.Devices.ContainerId:=\"{4C7D3A91-336E-5007-925D-0A36008DAC68}\" OR \
             System.Devices.ContainerId:=\"{00000000-0000-0000-0000-000000000001}\""
        );
    }

    #[test]
    fn reads_the_radio_and_paired_devices() {
        // Read-only: prints this PC's state (`--nocapture`) and checks what must hold anywhere.
        let Ok(mut watcher) = BluetoothWatcher::start(|| {}) else { return };
        let state = watcher.state();
        println!("{state:#?}");
        assert!(state.devices.iter().all(|d| !d.id.is_empty() && d.battery.is_none_or(|level| level <= 100)));
        assert!(state.devices.windows(2).all(|pair| pair[0].connected >= pair[1].connected));
        assert!(watcher.connect("not a device", true).is_err());
        // Finding an audio device's filters is read-only; nothing is sent to them here.
        let paired: Vec<_> = watcher.shared.lists().paired.iter().flat_map(BTreeMap::values).map(describe).collect();
        for (container, device) in paired.iter().filter(|(_, d)| d.kind == BluetoothKind::Audio) {
            let Some(container) = container else { continue };
            let filters = audio_filters(GUID::from_u128(*container)).map(|filters| filters.len());
            println!("{}: {filters:?} audio filters", device.name);
            assert!(filters.is_ok());
        }
    }
}
