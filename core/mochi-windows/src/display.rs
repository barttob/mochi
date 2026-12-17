//! Screens: brightness (DDC/CI for external screens, the power plan for the built-in one), night light, dark mode and
//! projection (Win+P), read and set, and a watch on the registry values behind night light and dark mode.

use std::os::windows::io::{AsRawHandle, OwnedHandle};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{SystemTime, UNIX_EPOCH};

use mochi_core::events::{Projection, ScreenBrightness};
use windows::Win32::Devices::Display::{
    DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME, DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
    DISPLAYCONFIG_DEVICE_INFO_HEADER, DISPLAYCONFIG_MODE_INFO, DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DISPLAYPORT_EMBEDDED,
    DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INTERNAL, DISPLAYCONFIG_OUTPUT_TECHNOLOGY_UDI_EMBEDDED, DISPLAYCONFIG_PATH_INFO,
    DISPLAYCONFIG_SOURCE_DEVICE_NAME, DISPLAYCONFIG_TARGET_DEVICE_NAME, DISPLAYCONFIG_TOPOLOGY_CLONE,
    DISPLAYCONFIG_TOPOLOGY_EXTEND, DISPLAYCONFIG_TOPOLOGY_EXTERNAL, DISPLAYCONFIG_TOPOLOGY_ID,
    DISPLAYCONFIG_TOPOLOGY_INTERNAL, DestroyPhysicalMonitor, DisplayConfigGetDeviceInfo, GetDisplayConfigBufferSizes,
    GetMonitorBrightness, GetNumberOfPhysicalMonitorsFromHMONITOR, GetPhysicalMonitorsFromHMONITOR, PHYSICAL_MONITOR,
    QDC_ALL_PATHS, QDC_DATABASE_CURRENT, QDC_ONLY_ACTIVE_PATHS, QUERY_DISPLAY_CONFIG_FLAGS, QueryDisplayConfig,
    SDC_APPLY, SDC_TOPOLOGY_CLONE, SDC_TOPOLOGY_EXTEND, SDC_TOPOLOGY_EXTERNAL, SDC_TOPOLOGY_INTERNAL,
    SET_DISPLAY_CONFIG_FLAGS, SetDisplayConfig, SetMonitorBrightness,
};
use windows::Win32::Foundation::{
    E_FAIL, E_INVALIDARG, ERROR_INSUFFICIENT_BUFFER, ERROR_MORE_DATA, ERROR_SUCCESS, HANDLE, HLOCAL, LPARAM, LocalFree,
    RECT, WAIT_OBJECT_0, WIN32_ERROR, WPARAM,
};
use windows::Win32::Graphics::Gdi::{EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO, MONITORINFOEXW};
use windows::Win32::System::Power::{
    GetSystemPowerStatus, PowerGetActiveScheme, PowerSetActiveScheme, PowerWriteACValueIndex, PowerWriteDCValueIndex,
    SYSTEM_POWER_STATUS,
};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_NOTIFY, REG_BINARY, REG_NOTIFY_CHANGE_LAST_SET, REG_ROUTINE_FLAGS, RRF_RT_REG_BINARY,
    RRF_RT_REG_DWORD, RegCloseKey, RegGetValueW, RegNotifyChangeKeyValue, RegOpenKeyExW, RegSetKeyValueW,
};
use windows::Win32::System::SystemServices::{GUID_DEVICE_POWER_POLICY_VIDEO_BRIGHTNESS, GUID_VIDEO_SUBGROUP};
use windows::Win32::System::Threading::{INFINITE, ResetEvent, SetEvent, WaitForMultipleObjects};
use windows::Win32::UI::WindowsAndMessaging::{
    HWND_BROADCAST, SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_SETTINGCHANGE,
};
use windows::core::{BOOL, GUID, HSTRING, w};

use crate::pipe::event;

const NIGHT_LIGHT_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\CloudStore\Store\DefaultAccount\Current\default$windows.data.bluelightreduction.bluelightreductionstate\windows.data.bluelightreduction.bluelightreductionstate";
const THEME_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";

// ---------------------------------------------------------------------------------------------------------------
// Brightness

/// External screens that answer DDC/CI, kept open between reads. Every call is slow (tens of milliseconds per
/// screen), so keep it on a service thread. Dropping it closes the screens.
pub struct ExternalScreens(Vec<Ddc>);

struct Ddc {
    id: String,
    name: String,
    handle: HANDLE,
    min: u32,
    max: u32,
    level: u8,
}

impl ExternalScreens {
    /// Finds every screen that reports its brightness over DDC/CI, skipping built-in ones, and reads each.
    pub fn open() -> Self {
        let targets = active_targets();
        let mut monitors: Vec<HMONITOR> = Vec::new();
        let _ = unsafe { EnumDisplayMonitors(None, None, Some(gather), LPARAM((&raw mut monitors) as isize)) };
        let mut found = Vec::new();
        for monitor in monitors {
            let Some(device) = device_name(monitor) else { continue };
            let names: Vec<&Target> = targets.iter().filter(|t| t.gdi == device).collect();
            if names.iter().any(|t| t.internal) {
                continue;
            }
            let mut count = 0;
            if unsafe { GetNumberOfPhysicalMonitorsFromHMONITOR(monitor, &mut count) }.is_err() || count == 0 {
                continue;
            }
            let mut physical = vec![PHYSICAL_MONITOR::default(); count as usize];
            if unsafe { GetPhysicalMonitorsFromHMONITOR(monitor, &mut physical) }.is_err() {
                continue;
            }
            // Duplicated screens share one HMONITOR; Windows lists their paths in the same order.
            for (index, screen) in physical.iter().enumerate() {
                let handle = screen.hPhysicalMonitor;
                let Some((min, current, max)) = read_ddc(handle) else {
                    let _ = unsafe { DestroyPhysicalMonitor(handle) };
                    continue;
                };
                let Some(level) = percent(min, current, max) else {
                    let _ = unsafe { DestroyPhysicalMonitor(handle) };
                    continue;
                };
                let description = screen.szPhysicalMonitorDescription;
                let name = names
                    .get(index)
                    .map(|t| t.name.clone())
                    .filter(|n| !n.is_empty())
                    .unwrap_or_else(|| wide(&description));
                let id = if index == 0 { device.clone() } else { format!("{device}#{}", index + 1) };
                found.push(Ddc { id, name, handle, min, max, level });
            }
        }
        Self(found)
    }

    /// Closes the screens and finds them again, after screens came, went or changed.
    pub fn reopen(&mut self) {
        // Close the old handles before opening new ones for the same screens.
        *self = Self(Vec::new());
        *self = Self::open();
    }

    pub fn screens(&self) -> impl Iterator<Item = ScreenBrightness> + '_ {
        self.0.iter().map(|s| ScreenBrightness {
            id: s.id.clone(),
            name: s.name.clone(),
            internal: false,
            level: s.level,
        })
    }

    pub fn contains(&self, id: &str) -> bool {
        self.0.iter().any(|s| s.id == id)
    }

    /// Reads every screen's brightness again (screens report no changes made with their own buttons). A screen that
    /// does not answer keeps its last level.
    pub fn read(&mut self) {
        for screen in &mut self.0 {
            if let Some(level) = read_ddc(screen.handle).and_then(|(min, current, max)| percent(min, current, max)) {
                screen.level = level;
            }
        }
    }

    /// Sets one screen's brightness, 0 to 100.
    pub fn set(&mut self, id: &str, level: u8) -> crate::Result<()> {
        let screen = self.0.iter_mut().find(|s| s.id == id).ok_or_else(|| crate::Error::from(E_INVALIDARG))?;
        if unsafe { SetMonitorBrightness(screen.handle, raw_level(screen.min, screen.max, level)) } == 0 {
            return Err(crate::Error::from_thread());
        }
        screen.level = level.min(100);
        Ok(())
    }
}

impl Drop for ExternalScreens {
    fn drop(&mut self) {
        for screen in &self.0 {
            let _ = unsafe { DestroyPhysicalMonitor(screen.handle) };
        }
    }
}

fn read_ddc(handle: HANDLE) -> Option<(u32, u32, u32)> {
    let (mut min, mut current, mut max) = (0, 0, 0);
    let ok = unsafe { GetMonitorBrightness(handle, &mut min, &mut current, &mut max) } != 0;
    ok.then_some((min, current, max))
}

unsafe extern "system" fn gather(monitor: HMONITOR, _: HDC, _: *mut RECT, found: LPARAM) -> BOOL {
    // SAFETY: `ExternalScreens::open` passes a pointer to its Vec, which outlives EnumDisplayMonitors.
    unsafe { (*(found.0 as *mut Vec<HMONITOR>)).push(monitor) };
    BOOL(1)
}

fn device_name(monitor: HMONITOR) -> Option<String> {
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    unsafe { GetMonitorInfoW(monitor, (&raw mut info).cast::<MONITORINFO>()) }.as_bool().then(|| wide(&info.szDevice))
}

/// The built-in screen while it is on: its device name (`\\.\DISPLAY1`) and what Windows calls it.
pub fn built_in() -> Option<(String, String)> {
    let target = active_targets().into_iter().find(|t| t.internal)?;
    let name = if target.name.is_empty() { "Built-in screen".to_owned() } else { target.name };
    Some((target.gdi, name))
}

/// Sets the built-in screen's brightness, 0 to 100, through the active power plan for the current power source,
/// as Windows' own slider does. Its new level arrives as `WindowEvent::Brightness`.
pub fn set_built_in_brightness(level: u8) -> crate::Result<()> {
    let mut plan: *mut GUID = core::ptr::null_mut();
    unsafe { PowerGetActiveScheme(None, &mut plan) }.ok()?;
    if plan.is_null() {
        return Err(E_FAIL.into());
    }
    // SAFETY: PowerGetActiveScheme succeeded, so `plan` points to a GUID it allocated with LocalAlloc.
    let scheme = unsafe { *plan };
    let _ = unsafe { LocalFree(Some(HLOCAL(plan.cast()))) };
    let mut status = SYSTEM_POWER_STATUS::default();
    let on_battery = unsafe { GetSystemPowerStatus(&mut status) }.is_ok() && status.ACLineStatus == 0;
    let group: Option<*const GUID> = Some(&GUID_VIDEO_SUBGROUP);
    let setting: Option<*const GUID> = Some(&GUID_DEVICE_POWER_POLICY_VIDEO_BRIGHTNESS);
    let level = level.min(100);
    if on_battery {
        WIN32_ERROR(unsafe { PowerWriteDCValueIndex(None, &scheme, group, setting, level.into()) }).ok()?;
    } else {
        unsafe { PowerWriteACValueIndex(None, &scheme, group, setting, level.into()) }.ok()?;
    }
    unsafe { PowerSetActiveScheme(None, Some(&scheme)) }.ok()
}

/// A brightness between `min` and `max` (what DDC/CI reports) as 0 to 100; None when the range is empty.
fn percent(min: u32, current: u32, max: u32) -> Option<u8> {
    if max <= min {
        return None;
    }
    let level = (current.clamp(min, max) - min) as f64 * 100.0 / (max - min) as f64;
    Some(level.round() as u8)
}

/// 0 to 100 as a brightness between `min` and `max`.
fn raw_level(min: u32, max: u32, percent: u8) -> u32 {
    min + ((max.saturating_sub(min)) as f64 * f64::from(percent.min(100)) / 100.0).round() as u32
}

// ---------------------------------------------------------------------------------------------------------------
// Screens and projection

struct Target {
    /// The source's device name, e.g. `\\.\DISPLAY1`.
    gdi: String,
    /// The monitor's own name, e.g. `DELL U2720Q`; empty for many built-in panels.
    name: String,
    internal: bool,
}

/// The screens in use, with their device names and monitor names.
fn active_targets() -> Vec<Target> {
    let Some((paths, _, _)) = query(QDC_ONLY_ACTIVE_PATHS) else { return Vec::new() };
    paths
        .iter()
        .filter_map(|path| {
            let mut source = DISPLAYCONFIG_SOURCE_DEVICE_NAME::default();
            source.header = header(
                DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
                size_of_val(&source),
                path.sourceInfo.adapterId,
                path.sourceInfo.id,
            );
            if unsafe { DisplayConfigGetDeviceInfo(&mut source.header) } != 0 {
                return None;
            }
            let mut target = DISPLAYCONFIG_TARGET_DEVICE_NAME::default();
            target.header = header(
                DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
                size_of_val(&target),
                path.targetInfo.adapterId,
                path.targetInfo.id,
            );
            let named = unsafe { DisplayConfigGetDeviceInfo(&mut target.header) } == 0;
            let technology = path.targetInfo.outputTechnology;
            Some(Target {
                gdi: wide(&source.viewGdiDeviceName),
                name: if named { wide(&target.monitorFriendlyDeviceName) } else { String::new() },
                internal: technology == DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INTERNAL
                    || technology == DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DISPLAYPORT_EMBEDDED
                    || technology == DISPLAYCONFIG_OUTPUT_TECHNOLOGY_UDI_EMBEDDED,
            })
        })
        .collect()
}

fn header(
    kind: windows::Win32::Devices::Display::DISPLAYCONFIG_DEVICE_INFO_TYPE,
    size: usize,
    adapter: windows::Win32::Foundation::LUID,
    id: u32,
) -> DISPLAYCONFIG_DEVICE_INFO_HEADER {
    DISPLAYCONFIG_DEVICE_INFO_HEADER { r#type: kind, size: size as u32, adapterId: adapter, id }
}

type Config = (Vec<DISPLAYCONFIG_PATH_INFO>, Vec<DISPLAYCONFIG_MODE_INFO>, DISPLAYCONFIG_TOPOLOGY_ID);

fn query(flags: QUERY_DISPLAY_CONFIG_FLAGS) -> Option<Config> {
    loop {
        let (mut path_count, mut mode_count) = (0, 0);
        if unsafe { GetDisplayConfigBufferSizes(flags, &mut path_count, &mut mode_count) } != ERROR_SUCCESS {
            return None;
        }
        let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); path_count as usize];
        let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); mode_count as usize];
        let mut topology = DISPLAYCONFIG_TOPOLOGY_ID::default();
        // Only the database query reports (and accepts) a topology.
        let topology_out = (flags == QDC_DATABASE_CURRENT).then_some(&raw mut topology);
        let result = unsafe {
            QueryDisplayConfig(
                flags,
                &mut path_count,
                paths.as_mut_ptr(),
                &mut mode_count,
                modes.as_mut_ptr(),
                topology_out,
            )
        };
        match result {
            ERROR_SUCCESS => {
                paths.truncate(path_count as usize);
                modes.truncate(mode_count as usize);
                return Some((paths, modes, topology));
            }
            // A screen came or went between the two calls; ask again.
            ERROR_INSUFFICIENT_BUFFER => {}
            _ => return None,
        }
    }
}

/// How Windows uses the screens (Win+P), or None with fewer than two screens connected.
pub fn projection() -> Option<Projection> {
    let (paths, _, _) = query(QDC_ALL_PATHS)?;
    let mut connected: Vec<(u32, i32, u32)> = paths
        .iter()
        .filter(|p| p.targetInfo.targetAvailable.as_bool())
        .map(|p| (p.targetInfo.adapterId.LowPart, p.targetInfo.adapterId.HighPart, p.targetInfo.id))
        .collect();
    connected.sort_unstable();
    connected.dedup();
    if connected.len() < 2 {
        return None;
    }
    let (_, _, topology) = query(QDC_DATABASE_CURRENT)?;
    projection_from(topology)
}

/// Uses the screens as Win+P does.
pub fn set_projection(mode: Projection) -> crate::Result<()> {
    let result = unsafe { SetDisplayConfig(None, None, SDC_APPLY | topology_flag(mode)) };
    WIN32_ERROR(result as u32).ok()
}

fn projection_from(topology: DISPLAYCONFIG_TOPOLOGY_ID) -> Option<Projection> {
    Some(match topology {
        DISPLAYCONFIG_TOPOLOGY_INTERNAL => Projection::PcOnly,
        DISPLAYCONFIG_TOPOLOGY_CLONE => Projection::Duplicate,
        DISPLAYCONFIG_TOPOLOGY_EXTEND => Projection::Extend,
        DISPLAYCONFIG_TOPOLOGY_EXTERNAL => Projection::SecondOnly,
        _ => return None,
    })
}

fn topology_flag(mode: Projection) -> SET_DISPLAY_CONFIG_FLAGS {
    match mode {
        Projection::PcOnly => SDC_TOPOLOGY_INTERNAL,
        Projection::Duplicate => SDC_TOPOLOGY_CLONE,
        Projection::Extend => SDC_TOPOLOGY_EXTEND,
        Projection::SecondOnly => SDC_TOPOLOGY_EXTERNAL,
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Dark mode

/// True when apps use the dark theme (Settings › Personalisation › Colours); a missing value means light.
pub fn dark() -> bool {
    read_dword(THEME_KEY, "AppsUseLightTheme") == Some(0)
}

/// Switches apps and Windows to the dark (true) or light theme and tells every window, as Settings does.
pub fn set_dark(dark: bool) -> crate::Result<()> {
    let light = u32::from(!dark);
    crate::registry::set_dword(THEME_KEY, "AppsUseLightTheme", light)?;
    crate::registry::set_dword(THEME_KEY, "SystemUsesLightTheme", light)?;
    let area = w!("ImmersiveColorSet");
    // Windows that do not answer within a second are skipped, not waited for.
    let _ = unsafe {
        SendMessageTimeoutW(
            HWND_BROADCAST,
            WM_SETTINGCHANGE,
            WPARAM(0),
            LPARAM(area.as_ptr() as isize),
            SMTO_ABORTIFHUNG,
            1000,
            None,
        )
    };
    Ok(())
}

fn read_dword(key: &str, name: &str) -> Option<u32> {
    let mut value = 0u32;
    let mut size = size_of::<u32>() as u32;
    let result = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            &HSTRING::from(key),
            &HSTRING::from(name),
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut value).cast()),
            Some(&mut size),
        )
    };
    (result == ERROR_SUCCESS).then_some(value)
}

fn read_binary(key: &str, name: &str) -> Option<Vec<u8>> {
    let (key, name) = (HSTRING::from(key), HSTRING::from(name));
    let mut buffer = vec![0u8; 128];
    loop {
        let mut size = buffer.len() as u32;
        let flags: REG_ROUTINE_FLAGS = RRF_RT_REG_BINARY;
        let data = buffer.as_mut_ptr().cast();
        let result = unsafe { RegGetValueW(HKEY_CURRENT_USER, &key, &name, flags, None, Some(data), Some(&mut size)) };
        match result {
            ERROR_SUCCESS => {
                buffer.truncate(size as usize);
                return Some(buffer);
            }
            // The value may have grown between asking its size and reading it, so ask again.
            ERROR_MORE_DATA => buffer.resize(size as usize, 0),
            _ => return None,
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Night light

/// Whether night light is on now (by schedule or by hand); None when Windows has no night light state for this
/// user or keeps it in a form Mochi does not know.
pub fn night_light() -> Option<bool> {
    read_binary(NIGHT_LIGHT_KEY, "Data").and_then(|data| NightLight::parse(&data)).map(|state| state.active)
}

/// Turns night light on or off by hand, as its quick setting does. Windows applies the change within a moment;
/// read `night_light` again a little later to see whether it took.
pub fn set_night_light(on: bool) -> crate::Result<()> {
    let data = read_binary(NIGHT_LIGHT_KEY, "Data").ok_or_else(|| crate::Error::from(E_FAIL))?;
    // Never overwrite a value whose form is unknown.
    let current = NightLight::parse(&data).ok_or_else(|| crate::Error::from(E_FAIL))?;
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    // Windows undoes a write whose stamp is older than the one stored, and stores stamps up to seconds ahead.
    let stamp = now.as_secs().max(current.stamp + 1);
    let filetime = now.as_nanos() as u64 / 100 + FILETIME_UNIX_EPOCH;
    let blob = night_light_blob(on, stamp, filetime);
    let result = unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            &HSTRING::from(NIGHT_LIGHT_KEY),
            &HSTRING::from("Data"),
            REG_BINARY.0,
            Some(blob.as_ptr().cast()),
            blob.len() as u32,
        )
    };
    result.ok()
}

/// 1970-01-01 in FILETIME units (100 ns since 1601-01-01).
const FILETIME_UNIX_EPOCH: u64 = 116_444_736_000_000_000;

/// The cloud store prologue every night light state value starts with, up to its stamp.
const PROLOGUE: [u8; 9] = [0x43, 0x42, 0x01, 0x00, 0x0a, 0x02, 0x01, 0x00, 0x2a];
/// The header of the nested record.
const RECORD: [u8; 4] = [0x43, 0x42, 0x01, 0x00];
/// Night light is on: the first field of the record.
const ACTIVE: [u8; 2] = [0x10, 0x00];
/// The last change was made by hand, not by the schedule.
const BY_HAND: [u8; 3] = [0xd0, 0x0a, 0x02];
/// The precise time of the change follows, as a FILETIME.
const CHANGED_AT: [u8; 2] = [0xc6, 0x14];

/// The parts of the night light state value Mochi reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct NightLight {
    active: bool,
    /// Unix seconds of the last change, 0 when never changed.
    stamp: u64,
}

impl NightLight {
    /// Reads Windows' state value: `PROLOGUE`, `06` and the stamp (when it was ever set), `2a`, then either nothing
    /// or `2b 0e`, the record's length and the record (`RECORD`, then `ACTIVE` when on). None for any other form.
    fn parse(data: &[u8]) -> Option<Self> {
        let mut rest = data.strip_prefix(&PROLOGUE)?;
        let mut stamp = 0;
        if let Some(after) = rest.strip_prefix(&[0x06]) {
            (stamp, rest) = read_vlq(after)?;
            rest = rest.strip_prefix(&[0x2a])?;
        } else {
            rest = rest.strip_prefix(&[0x2a])?;
        }
        let Some(after) = rest.strip_prefix(&[0x2b, 0x0e]) else {
            // Never used: no record at all, so off.
            return (rest.first() == Some(&0)).then_some(Self { active: false, stamp });
        };
        let (length, after) = read_vlq(after)?;
        let record = after.get(..usize::try_from(length).ok()?)?;
        let fields = record.strip_prefix(&RECORD)?;
        Some(Self { active: fields.starts_with(&ACTIVE), stamp })
    }
}

/// The state value for night light turned on or off by hand at `stamp` (Unix seconds) and `filetime`.
fn night_light_blob(active: bool, stamp: u64, filetime: u64) -> Vec<u8> {
    let mut record = RECORD.to_vec();
    if active {
        record.extend(ACTIVE);
    }
    record.extend(BY_HAND);
    record.extend(CHANGED_AT);
    write_vlq(&mut record, filetime);
    record.push(0);
    let mut blob = PROLOGUE.to_vec();
    blob.push(0x06);
    write_vlq(&mut blob, stamp);
    blob.extend([0x2a, 0x2b, 0x0e]);
    write_vlq(&mut blob, record.len() as u64);
    blob.extend(record);
    blob.extend([0, 0, 0]);
    blob
}

/// A variable-length number: seven bits per byte, lowest first, the top bit set on every byte but the last.
fn read_vlq(data: &[u8]) -> Option<(u64, &[u8])> {
    let mut value = 0u64;
    for (index, &byte) in data.iter().enumerate().take(10) {
        value |= u64::from(byte & 0x7f) << (7 * index);
        if byte & 0x80 == 0 {
            return Some((value, &data[index + 1..]));
        }
    }
    None
}

fn write_vlq(out: &mut Vec<u8>, mut value: u64) {
    while value >= 0x80 {
        out.push((value as u8 & 0x7f) | 0x80);
        value >>= 7;
    }
    out.push(value as u8);
}

// ---------------------------------------------------------------------------------------------------------------
// Watching

/// Calls back when the night light state or the theme changes in the registry. Dropping it stops its thread.
pub struct SettingsWatch {
    stop: Arc<OwnedHandle>,
    thread: Option<JoinHandle<()>>,
}

impl SettingsWatch {
    /// Watches the night light state (when Windows has one for this user) and the theme. `on_change` runs on the
    /// watch thread; changes made after `start` returns are never missed.
    pub fn start(on_change: impl Fn() + Send + 'static) -> crate::Result<Self> {
        let stop = Arc::new(event()?);
        let thread_stop = stop.clone();
        let (armed_tx, armed) = std::sync::mpsc::sync_channel(1);
        let thread = std::thread::Builder::new()
            .name("mochi-display-watch".into())
            .spawn(move || watch(&thread_stop, &on_change, armed_tx))
            .map_err(|e| crate::Error::new(E_FAIL, e.to_string()))?;
        let _ = armed.recv();
        Ok(Self { stop, thread: Some(thread) })
    }
}

impl Drop for SettingsWatch {
    fn drop(&mut self) {
        let _ = unsafe { SetEvent(HANDLE(self.stop.as_raw_handle())) };
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// An open registry key and the event its change notice sets.
struct Watched {
    key: HKEY,
    event: OwnedHandle,
}

impl Watched {
    fn open(path: &str) -> Option<Self> {
        let mut key = HKEY::default();
        let opened = unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, &HSTRING::from(path), None, KEY_NOTIFY, &mut key) };
        if opened != ERROR_SUCCESS {
            return None;
        }
        let Ok(event) = event() else {
            let _ = unsafe { RegCloseKey(key) };
            return None;
        };
        let watched = Self { key, event };
        watched.arm().then_some(watched)
    }

    fn arm(&self) -> bool {
        let event = HANDLE(self.event.as_raw_handle());
        let _ = unsafe { ResetEvent(event) };
        let armed = unsafe { RegNotifyChangeKeyValue(self.key, false, REG_NOTIFY_CHANGE_LAST_SET, Some(event), true) };
        armed == ERROR_SUCCESS
    }
}

impl Drop for Watched {
    fn drop(&mut self) {
        let _ = unsafe { RegCloseKey(self.key) };
    }
}

fn watch(stop: &OwnedHandle, on_change: &dyn Fn(), armed: std::sync::mpsc::SyncSender<()>) {
    // Notices are tied to the thread that asks for them, so this thread opens and arms the keys itself.
    let mut keys: Vec<Watched> = [NIGHT_LIGHT_KEY, THEME_KEY].into_iter().filter_map(Watched::open).collect();
    let _ = armed.send(());
    loop {
        let handles: Vec<HANDLE> = std::iter::once(HANDLE(stop.as_raw_handle()))
            .chain(keys.iter().map(|k| HANDLE(k.event.as_raw_handle())))
            .collect();
        let woke = unsafe { WaitForMultipleObjects(&handles, false, INFINITE) };
        let index = woke.0.wrapping_sub(WAIT_OBJECT_0.0) as usize;
        if index == 0 || index >= handles.len() {
            return;
        }
        // A key that can no longer be watched (deleted) is dropped; the others carry on.
        if !keys[index - 1].arm() {
            keys.remove(index - 1);
        }
        on_change();
    }
}

fn wide(units: &[u16]) -> String {
    let len = units.iter().position(|&c| c == 0).unwrap_or(units.len());
    String::from_utf16_lossy(&units[..len])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(text: &str) -> Vec<u8> {
        text.split_whitespace().map(|b| u8::from_str_radix(b, 16).unwrap()).collect()
    }

    #[test]
    fn reads_night_light_states_windows_writes() {
        let on = hex(
            "43 42 01 00 0a 02 01 00 2a 06 95 c1 b2 ed 05 2a 2b 0e 15 43 42 01 00 10 00 d0 0a 02 c6 14 f7 c7 9f e5 80 \
             ee e1 ea 01 00 00 00 00",
        );
        let parsed = NightLight::parse(&on).unwrap();
        assert!(parsed.active);
        assert_eq!(parsed.stamp, 0x05 << 28 | 0x6d << 21 | 0x32 << 14 | 0x41 << 7 | 0x15);
        let by_hand_off = hex(
            "43 42 01 00 0a 02 01 00 2a 06 97 c1 b2 ed 05 2a 2b 0e 13 43 42 01 00 d0 0a 02 c6 14 b3 bf e5 e8 80 ee e1 \
             ea 01 00 00 00 00",
        );
        assert!(!NightLight::parse(&by_hand_off).unwrap().active);
        let scheduled_off = hex(
            "43 42 01 00 0a 02 01 00 2a 06 8b ff 96 eb 05 2a 2b 0e 10 43 42 01 00 c6 14 94 99 a5 8a 8e a6 d7 ea 01 00 \
             00 00 00",
        );
        assert!(!NightLight::parse(&scheduled_off).unwrap().active);
        let scheduled_on = hex(
            "43 42 01 00 0a 02 01 00 2a 06 ea fe 96 eb 05 2a 2b 0e 12 43 42 01 00 10 00 c6 14 8b ba bb ed 8c a6 d7 ea \
             01 00 00 00 00",
        );
        assert!(NightLight::parse(&scheduled_on).unwrap().active);
        // A user who never touched night light has an empty value.
        let never = hex("43 42 01 00 0a 02 01 00 2a 2a 00 00 00");
        assert_eq!(NightLight::parse(&never), Some(NightLight { active: false, stamp: 0 }));
    }

    #[test]
    fn refuses_unknown_night_light_values() {
        assert_eq!(NightLight::parse(&[]), None);
        assert_eq!(NightLight::parse(&hex("43 42 01 00 0a 02 01 00 2a 06 95")), None);
        // A record shorter than its length.
        assert_eq!(NightLight::parse(&hex("43 42 01 00 0a 02 01 00 2a 06 01 2a 2b 0e 15 43 42 01 00")), None);
        assert_eq!(NightLight::parse(&hex("43 42 02 00 0a 02 01 00 2a 2a 00 00 00")), None);
    }

    #[test]
    fn writes_the_form_windows_writes() {
        // Windows' own value for night light turned on by hand (see `reads_night_light_states_windows_writes`).
        let windows = hex(
            "43 42 01 00 0a 02 01 00 2a 06 95 c1 b2 ed 05 2a 2b 0e 15 43 42 01 00 10 00 d0 0a 02 c6 14 f7 c7 9f e5 80 \
             ee e1 ea 01 00 00 00 00",
        );
        let (stamp, _) = read_vlq(&windows[10..]).unwrap();
        let (filetime, _) = read_vlq(&windows[30..]).unwrap();
        assert_eq!(night_light_blob(true, stamp, filetime), windows);
        let off = night_light_blob(false, stamp + 2, filetime + 1);
        assert_eq!(NightLight::parse(&off), Some(NightLight { active: false, stamp: stamp + 2 }));
        assert_eq!(off.len(), windows.len() - 2);
    }

    #[test]
    fn variable_length_numbers_round_trip() {
        for value in [0, 1, 0x7f, 0x80, 1_797_652_000, u64::MAX] {
            let mut out = Vec::new();
            write_vlq(&mut out, value);
            assert_eq!(read_vlq(&out), Some((value, &[][..])));
        }
        assert_eq!(read_vlq(&[0x80, 0x80]), None);
    }

    #[test]
    fn scales_brightness_between_the_screen_limits() {
        assert_eq!(percent(0, 50, 100), Some(50));
        assert_eq!(percent(10, 10, 110), Some(0));
        assert_eq!(percent(0, 1, 3), Some(33));
        assert_eq!(percent(0, 200, 100), Some(100));
        assert_eq!(percent(5, 5, 5), None);
        assert_eq!(raw_level(0, 100, 42), 42);
        assert_eq!(raw_level(10, 110, 100), 110);
        assert_eq!(raw_level(0, 3, 33), 1);
        assert_eq!(raw_level(0, 100, 250), 100);
        for level in 0..=100 {
            assert_eq!(percent(20, raw_level(20, 220, level), 220), Some(level));
        }
    }

    #[test]
    fn maps_projection_both_ways() {
        for mode in [Projection::PcOnly, Projection::Duplicate, Projection::Extend, Projection::SecondOnly] {
            let topology = DISPLAYCONFIG_TOPOLOGY_ID(topology_flag(mode).0 as i32);
            assert_eq!(projection_from(topology), Some(mode));
        }
        assert_eq!(projection_from(DISPLAYCONFIG_TOPOLOGY_ID(0)), None);
    }
}
