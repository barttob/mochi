//! Wi-Fi (Native Wifi and the radio API), the cable, VPN connections (RAS), the mobile hotspot and airplane mode:
//! reading them, following their changes and switching them.

use std::ffi::c_void;
use std::sync::Arc;

use mochi_core::events::WifiNetwork;
use windows::Devices::Radios::{Radio, RadioAccessStatus, RadioKind, RadioState};
use windows::Networking::Connectivity::{
    ConnectionProfile, NetworkConnectivityLevel, NetworkInformation, NetworkStatusChangedEventHandler,
};
use windows::Networking::NetworkOperators::{
    NetworkOperatorTetheringManager, TetheringCapability, TetheringOperationStatus, TetheringOperationalState,
};
use windows::Win32::Foundation::{
    CloseHandle, E_ACCESSDENIED, E_FAIL, ERROR_ACCESS_DENIED, ERROR_SUCCESS, HANDLE, INVALID_HANDLE_VALUE, WIN32_ERROR,
};
use windows::Win32::NetworkManagement::IpHelper::{FreeMibTable, GetIfTable2, IF_TYPE_ETHERNET_CSMACD, MIB_IF_TABLE2};
use windows::Win32::NetworkManagement::Ndis::{IfOperStatusUp, MediaConnectStateConnected};
use windows::Win32::NetworkManagement::Rras::{
    ERROR_BUFFER_TOO_SMALL, HRASCONN, RASCN_Connection, RASCN_Disconnection, RASCONNSTATUSW, RASCONNW, RASCS_Connected,
    RASENTRYNAMEW, RasConnectionNotificationW, RasEnumConnectionsW, RasEnumEntriesW, RasGetConnectStatusW, RasHangUpW,
};
use windows::Win32::NetworkManagement::WiFi::{
    DOT11_SSID, L2_NOTIFICATION_DATA, WLAN_AVAILABLE_NETWORK, WLAN_AVAILABLE_NETWORK_CONNECTED,
    WLAN_AVAILABLE_NETWORK_HAS_PROFILE, WLAN_AVAILABLE_NETWORK_LIST, WLAN_CONNECTION_ATTRIBUTES,
    WLAN_CONNECTION_PARAMETERS, WLAN_INTERFACE_INFO_LIST, WLAN_NOTIFICATION_SOURCE_ACM, WLAN_NOTIFICATION_SOURCE_MSM,
    WLAN_NOTIFICATION_SOURCE_NONE, WLAN_PROFILE_INFO_LIST, WLAN_RADIO_STATE, WlanCloseHandle, WlanConnect,
    WlanDisconnect, WlanEnumInterfaces, WlanFreeMemory, WlanGetAvailableNetworkList, WlanGetProfileList,
    WlanOpenHandle, WlanQueryInterface, WlanRegisterNotification, WlanScan, dot11_BSS_type_infrastructure,
    dot11_radio_state_on, wlan_connection_mode_discovery_unsecure, wlan_connection_mode_profile,
    wlan_interface_state_connected, wlan_intf_opcode_current_connection, wlan_intf_opcode_radio_state,
};
use windows::Win32::System::Registry::{
    HKEY, HKEY_LOCAL_MACHINE, KEY_NOTIFY, KEY_QUERY_VALUE, REG_NOTIFY_CHANGE_LAST_SET, REG_NOTIFY_THREAD_AGNOSTIC,
    RRF_RT_REG_DWORD, RegCloseKey, RegGetValueW, RegNotifyChangeKeyValue, RegOpenKeyExW,
};
use windows::Win32::System::Threading::{
    CreateEventW, RegisterWaitForSingleObject, UnregisterWaitEx, WT_EXECUTEDEFAULT,
};
use windows::core::{GUID, PCWSTR, w};

use crate::com::Com;

/// Where Windows keeps airplane mode: the key's default value is 1 while it is on.
const RADIO_STATE_KEY: PCWSTR = w!(r"SYSTEM\CurrentControlSet\Control\RadioManagement\SystemRadioState");

/// The Wi-Fi adapter as `NetworkWatcher::wifi` reads it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WifiReading {
    pub on: bool,
    pub connected: Option<String>,
    /// Signal quality of that network, 0 to 100.
    pub signal: u8,
}

/// The networks in range as Windows lists them: one entry per network and profile, unsorted, so a network with a
/// saved profile can come twice.
pub enum Listing {
    Networks(Vec<WifiNetwork>),
    /// Windows refused the list: location access is off for desktop apps.
    Denied,
}

/// What `NetworkWatcher::connect` did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Joining {
    /// Windows is connecting; the outcome arrives as a change.
    Started,
    /// A secured network without a saved profile: only Windows' own sign-in can ask for its password.
    NeedsSignIn,
}

/// A VPN connection from a phonebook (Settings › Network › VPN, or rasphone).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VpnEntry {
    pub name: String,
    /// The phonebook file that holds it (the user's or all users').
    pub phonebook: String,
    pub connected: bool,
}

type Callback = Box<dyn Fn() + Send + Sync>;

/// Follows Wi-Fi, the cable, the internet connection, VPNs and airplane mode. Create and use it on one thread;
/// `on_change` runs on Windows' threads whenever one of them may have changed and must not block or call back in
/// here. Each part this PC lacks (no Wi-Fi adapter, RAS stopped) is simply left out.
pub struct NetworkWatcher {
    wlan: Option<Wlan>,
    _ras: Option<Signal>,
    _airplane: Option<Signal>,
    status: Option<i64>,
    /// Last, so COM ends only after the objects above are released.
    _com: Com,
}

impl NetworkWatcher {
    pub fn start(on_change: impl Fn() + Send + Sync + 'static) -> Self {
        let com = Com::init();
        let on_change: Arc<dyn Fn() + Send + Sync> = Arc::new(on_change);
        let wlan = Wlan::open(callback(&on_change));
        let ras = watch_ras(callback(&on_change));
        let airplane = watch_airplane(callback(&on_change));
        let notify = on_change.clone();
        let handler = NetworkStatusChangedEventHandler::new(move |_| {
            notify();
            Ok(())
        });
        let status = NetworkInformation::NetworkStatusChanged(&handler).ok();
        Self { wlan, _ras: ras, _airplane: airplane, status, _com: com }
    }

    /// The first Wi-Fi adapter; None when this PC has none.
    pub fn wifi(&self) -> Option<WifiReading> {
        let wlan = self.wlan.as_ref()?;
        let (interface, connected) = wlan.interface()?;
        let on = wlan.radio_on(&interface);
        let (connected, signal) = match connected.then(|| wlan.connection(&interface)).flatten() {
            Some((ssid, signal)) => (Some(ssid), signal),
            None => (None, 0),
        };
        Some(WifiReading { on, connected, signal })
    }

    /// Asks the Wi-Fi adapter to look for networks; the end of the scan arrives as a change. False when Windows
    /// refuses (location access is off for desktop apps); a scan that cannot start (radio off) is not a refusal.
    pub fn scan(&self) -> bool {
        let Some(wlan) = &self.wlan else { return true };
        let Some((interface, _)) = wlan.interface() else { return true };
        let result = unsafe { WlanScan(wlan.handle, &interface, None, None, None) };
        result != ERROR_ACCESS_DENIED.0
    }

    /// The networks in range, from Windows' last scan.
    pub fn networks(&self) -> crate::Result<Listing> {
        let wlan = self.wlan.as_ref().ok_or_else(|| crate::Error::from_hresult(E_FAIL))?;
        let (interface, _) = wlan.interface().ok_or_else(|| crate::Error::from_hresult(E_FAIL))?;
        match wlan.available(&interface) {
            Ok(list) => Ok(Listing::Networks(list.iter().filter_map(network).collect())),
            Err(code) if code == ERROR_ACCESS_DENIED.0 => Ok(Listing::Denied),
            Err(code) => Err(win32(code)),
        }
    }

    /// Connects to `ssid` with its saved profile, or directly when it is open.
    pub fn connect(&self, ssid: &str) -> crate::Result<Joining> {
        let wlan = self.wlan.as_ref().ok_or_else(|| crate::Error::from_hresult(E_FAIL))?;
        let (interface, _) = wlan.interface().ok_or_else(|| crate::Error::from_hresult(E_FAIL))?;
        let mut profile: Option<Vec<u16>> = None;
        let mut open: Option<DOT11_SSID> = None;
        match wlan.available(&interface) {
            Ok(list) => {
                for entry in list.iter().filter(|e| e.dot11BssType == dot11_BSS_type_infrastructure) {
                    if ssid_text(&entry.dot11Ssid) != ssid {
                        continue;
                    }
                    if entry.dwFlags & WLAN_AVAILABLE_NETWORK_HAS_PROFILE != 0 {
                        profile = Some(entry.strProfileName.to_vec());
                    } else if !entry.bSecurityEnabled.as_bool() {
                        open = Some(entry.dot11Ssid);
                    }
                }
            }
            // Without the list, a profile named after the network is the one Windows saved for it.
            Err(_) => profile = wlan.profile_named(&interface, ssid),
        }
        let mut params =
            WLAN_CONNECTION_PARAMETERS { dot11BssType: dot11_BSS_type_infrastructure, ..Default::default() };
        if let Some(name) = &profile {
            params.wlanConnectionMode = wlan_connection_mode_profile;
            params.strProfile = PCWSTR(name.as_ptr());
        } else if let Some(ssid) = &mut open {
            params.wlanConnectionMode = wlan_connection_mode_discovery_unsecure;
            params.pDot11Ssid = ssid;
        } else {
            return Ok(Joining::NeedsSignIn);
        }
        // `params` points into `profile` or `open`, both alive for this call.
        check(unsafe { WlanConnect(wlan.handle, &interface, &params, None) })?;
        Ok(Joining::Started)
    }

    pub fn disconnect(&self) -> crate::Result<()> {
        let wlan = self.wlan.as_ref().ok_or_else(|| crate::Error::from_hresult(E_FAIL))?;
        let (interface, _) = wlan.interface().ok_or_else(|| crate::Error::from_hresult(E_FAIL))?;
        check(unsafe { WlanDisconnect(wlan.handle, &interface, None) })
    }
}

impl Drop for NetworkWatcher {
    fn drop(&mut self) {
        if let Some(token) = self.status {
            let _ = NetworkInformation::RemoveNetworkStatusChanged(token);
        }
    }
}

fn callback(on_change: &Arc<dyn Fn() + Send + Sync>) -> Callback {
    let on_change = on_change.clone();
    Box::new(move || on_change())
}

fn win32(code: u32) -> crate::Error {
    crate::Error::from_hresult(WIN32_ERROR(code).to_hresult())
}

fn check(code: u32) -> crate::Result<()> {
    if code == ERROR_SUCCESS.0 { Ok(()) } else { Err(win32(code)) }
}

/// Turns the Wi-Fi radio on or off. Fails when Windows refuses (no access, airplane mode, no radio).
pub fn set_wifi_power(on: bool) -> crate::Result<()> {
    if Radio::RequestAccessAsync()?.join()? != RadioAccessStatus::Allowed {
        return Err(crate::Error::from_hresult(E_ACCESSDENIED));
    }
    let radios = Radio::GetRadiosAsync()?.join()?;
    let state = if on { RadioState::On } else { RadioState::Off };
    let mut found = false;
    for index in 0..radios.Size()? {
        let radio = radios.GetAt(index)?;
        if radio.Kind()? == RadioKind::WiFi {
            found = true;
            if radio.SetStateAsync(state)?.join()? != RadioAccessStatus::Allowed {
                return Err(crate::Error::from_hresult(E_ACCESSDENIED));
            }
        }
    }
    if found { Ok(()) } else { Err(crate::Error::from_hresult(E_FAIL)) }
}

/// A cable is plugged into a physical network adapter and connected.
pub fn wired() -> bool {
    let mut table: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
    if unsafe { GetIfTable2(&mut table) } != ERROR_SUCCESS || table.is_null() {
        return false;
    }
    // SAFETY: GetIfTable2 succeeded, so `table` holds `NumEntries` rows until FreeMibTable.
    let rows = unsafe {
        std::slice::from_raw_parts(
            std::ptr::addr_of!((*table).Table).cast::<windows::Win32::NetworkManagement::IpHelper::MIB_IF_ROW2>(),
            (*table).NumEntries as usize,
        )
    };
    let wired = rows.iter().any(|row| {
        // Bit 0: a hardware interface; bit 1: a filter driver's view of another interface.
        let flags = row.InterfaceAndOperStatusFlags._bitfield;
        row.Type == IF_TYPE_ETHERNET_CSMACD
            && flags & 1 != 0
            && flags & 2 == 0
            && row.OperStatus == IfOperStatusUp
            && row.MediaConnectState == MediaConnectStateConnected
    });
    unsafe { FreeMibTable(table as *const c_void) };
    wired
}

fn internet_profile() -> Option<ConnectionProfile> {
    NetworkInformation::GetInternetConnectionProfile().ok()
}

/// Windows reports a connection to the internet (not just a local network or a sign-in page).
pub fn internet() -> bool {
    internet_profile()
        .and_then(|p| p.GetNetworkConnectivityLevel().ok())
        .is_some_and(|level| level == NetworkConnectivityLevel::InternetAccess)
}

fn tethering() -> Option<NetworkOperatorTetheringManager> {
    let profile = internet_profile()?;
    let capability = NetworkOperatorTetheringManager::GetTetheringCapabilityFromConnectionProfile(&profile).ok()?;
    if capability != TetheringCapability::Enabled {
        return None;
    }
    NetworkOperatorTetheringManager::CreateFromConnectionProfile(&profile).ok()
}

/// The mobile hotspot: on or off; None when the internet connection cannot be shared.
pub fn hotspot() -> Option<bool> {
    let state = tethering()?.TetheringOperationalState().ok()?;
    Some(state == TetheringOperationalState::On)
}

/// Starts or stops the mobile hotspot, waiting until Windows has done it.
pub fn set_hotspot(on: bool) -> crate::Result<()> {
    let manager = tethering().ok_or_else(|| crate::Error::from_hresult(E_FAIL))?;
    let operation = if on { manager.StartTetheringAsync()? } else { manager.StopTetheringAsync()? };
    let status = operation.join()?.Status()?;
    if status == TetheringOperationStatus::Success { Ok(()) } else { Err(crate::Error::from_hresult(E_FAIL)) }
}

/// Airplane mode; None when Windows keeps no such state.
pub fn airplane() -> Option<bool> {
    let mut value = 0u32;
    let mut size = size_of::<u32>() as u32;
    let result = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            RADIO_STATE_KEY,
            PCWSTR::null(),
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut value).cast()),
            Some(&mut size),
        )
    };
    (result == ERROR_SUCCESS).then_some(value != 0)
}

/// The VPN connections in every phonebook, and whether each is connected. Empty when RAS is not running.
pub fn vpns() -> Vec<VpnEntry> {
    let connected = connections();
    let entries = ras_list::<RASENTRYNAMEW>(|buffer, bytes, count| unsafe {
        RasEnumEntriesW(PCWSTR::null(), PCWSTR::null(), Some(buffer), bytes, count)
    });
    entries
        .iter()
        .map(|entry| {
            let name = text(&entry.szEntryName);
            let connected = connected.iter().any(|(n, _, up)| *up && *n == name);
            VpnEntry { name, phonebook: text(&entry.szPhonebookPath), connected }
        })
        .collect()
}

/// Hangs up every connection of the VPN called `name`; the end arrives as a change.
pub fn vpn_hang_up(name: &str) -> crate::Result<()> {
    let mut found = false;
    for (_, handle, _) in connections().into_iter().filter(|(n, _, _)| n == name) {
        found = true;
        check(unsafe { RasHangUpW(handle) })?;
    }
    if found { Ok(()) } else { Err(crate::Error::from_hresult(E_FAIL)) }
}

/// The active RAS connections: entry name, handle, and whether it has finished connecting.
fn connections() -> Vec<(String, HRASCONN, bool)> {
    let list = ras_list::<RASCONNW>(|buffer, bytes, count| unsafe { RasEnumConnectionsW(Some(buffer), bytes, count) });
    list.iter()
        .map(|c| {
            let mut status = RASCONNSTATUSW { dwSize: size_of::<RASCONNSTATUSW>() as u32, ..Default::default() };
            let up = unsafe { RasGetConnectStatusW(c.hrasconn, &mut status) } == ERROR_SUCCESS.0
                && status.rasconnstate == RASCS_Connected;
            (text(&c.szEntryName), c.hrasconn, up)
        })
        .collect()
}

/// Runs a RAS enumeration whose structs start with `dwSize`, growing the buffer once when Windows asks.
fn ras_list<T: Default + Clone + RasSized>(enumerate: impl Fn(*mut T, *mut u32, *mut u32) -> u32) -> Vec<T> {
    let mut buffer = vec![T::sized(); 1];
    for _ in 0..3 {
        let mut bytes = (buffer.len() * size_of::<T>()) as u32;
        let mut count = 0u32;
        match enumerate(buffer.as_mut_ptr(), &mut bytes, &mut count) {
            code if code == ERROR_SUCCESS.0 => {
                buffer.truncate(count as usize);
                return buffer;
            }
            ERROR_BUFFER_TOO_SMALL => buffer = vec![T::sized(); (bytes as usize).div_ceil(size_of::<T>()).max(1)],
            _ => return Vec::new(),
        }
    }
    Vec::new()
}

/// RAS structs that must carry their own size before Windows fills them.
trait RasSized: Sized + Default {
    fn sized() -> Self;
}

impl RasSized for RASENTRYNAMEW {
    fn sized() -> Self {
        Self { dwSize: size_of::<Self>() as u32, ..Default::default() }
    }
}

impl RasSized for RASCONNW {
    fn sized() -> Self {
        Self { dwSize: size_of::<Self>() as u32, ..Default::default() }
    }
}

/// A null-terminated UTF-16 buffer as text.
fn text(buffer: &[u16]) -> String {
    let end = buffer.iter().position(|&c| c == 0).unwrap_or(buffer.len());
    String::from_utf16_lossy(&buffer[..end])
}

fn ssid_text(ssid: &DOT11_SSID) -> String {
    let length = (ssid.uSSIDLength as usize).min(ssid.ucSSID.len());
    String::from_utf8_lossy(&ssid.ucSSID[..length]).into_owned()
}

/// A listed network as the Panel shows it; None for hidden and ad hoc networks.
fn network(entry: &WLAN_AVAILABLE_NETWORK) -> Option<WifiNetwork> {
    if entry.dot11BssType != dot11_BSS_type_infrastructure || entry.dot11Ssid.uSSIDLength == 0 {
        return None;
    }
    Some(WifiNetwork {
        ssid: ssid_text(&entry.dot11Ssid),
        signal: entry.wlanSignalQuality.min(100) as u8,
        secured: entry.bSecurityEnabled.as_bool(),
        known: entry.dwFlags & WLAN_AVAILABLE_NETWORK_HAS_PROFILE != 0,
        connected: entry.dwFlags & WLAN_AVAILABLE_NETWORK_CONNECTED != 0,
    })
}

/// Memory Native Wifi allocated, freed on drop.
struct WlanMemory<T>(*mut T);

impl<T> Drop for WlanMemory<T> {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { WlanFreeMemory(self.0 as *const c_void) };
        }
    }
}

/// A list Native Wifi returned: a count followed by that many items.
struct WlanList<L, T> {
    _memory: WlanMemory<L>,
    items: *const T,
    count: usize,
}

impl<L, T> WlanList<L, T> {
    fn iter(&self) -> std::slice::Iter<'_, T> {
        if self.count == 0 {
            return [].iter();
        }
        // SAFETY: `items` points at `count` items inside `memory`, which lives as long as `self`.
        unsafe { std::slice::from_raw_parts(self.items, self.count) }.iter()
    }
}

/// A Native Wifi client handle with notifications going to a callback.
struct Wlan {
    handle: HANDLE,
    /// Boxed so its address stays fixed while Native Wifi holds it.
    _callback: Box<Callback>,
}

impl Wlan {
    fn open(callback: Callback) -> Option<Self> {
        let mut version = 0u32;
        let mut handle = HANDLE::default();
        if unsafe { WlanOpenHandle(2, None, &mut version, &mut handle) } != ERROR_SUCCESS.0 {
            return None;
        }
        let callback = Box::new(callback);
        let context: *const Callback = &*callback;
        // A failed registration only costs the change notices; the state can still be read.
        let _ = unsafe {
            WlanRegisterNotification(
                handle,
                WLAN_NOTIFICATION_SOURCE_ACM | WLAN_NOTIFICATION_SOURCE_MSM,
                true,
                Some(wlan_notice),
                Some(context.cast()),
                None,
                None,
            )
        };
        Some(Self { handle, _callback: callback })
    }

    /// The first adapter and whether it is connected.
    fn interface(&self) -> Option<(GUID, bool)> {
        let mut list: *mut WLAN_INTERFACE_INFO_LIST = std::ptr::null_mut();
        if unsafe { WlanEnumInterfaces(self.handle, None, &mut list) } != ERROR_SUCCESS.0 {
            return None;
        }
        let list = WlanMemory(list);
        // SAFETY: WlanEnumInterfaces succeeded, so the list holds `dwNumberOfItems` interfaces.
        let (count, first) = unsafe { ((*list.0).dwNumberOfItems, (*list.0).InterfaceInfo[0]) };
        (count > 0).then(|| (first.InterfaceGuid, first.isState == wlan_interface_state_connected))
    }

    fn radio_on(&self, interface: &GUID) -> bool {
        let mut size = 0u32;
        let mut data: *mut c_void = std::ptr::null_mut();
        let result = unsafe {
            WlanQueryInterface(self.handle, interface, wlan_intf_opcode_radio_state, None, &mut size, &mut data, None)
        };
        let data = WlanMemory(data.cast::<WLAN_RADIO_STATE>());
        if result != ERROR_SUCCESS.0 || data.0.is_null() {
            return false;
        }
        // SAFETY: the query succeeded, so `data` is a WLAN_RADIO_STATE.
        let state = unsafe { &*data.0 };
        let phys = &state.PhyRadioState[..(state.dwNumberOfPhys as usize).min(state.PhyRadioState.len())];
        phys.iter().any(|phy| {
            phy.dot11SoftwareRadioState == dot11_radio_state_on && phy.dot11HardwareRadioState == dot11_radio_state_on
        })
    }

    /// The connected network's name and signal quality.
    fn connection(&self, interface: &GUID) -> Option<(String, u8)> {
        let mut size = 0u32;
        let mut data: *mut c_void = std::ptr::null_mut();
        let result = unsafe {
            WlanQueryInterface(
                self.handle,
                interface,
                wlan_intf_opcode_current_connection,
                None,
                &mut size,
                &mut data,
                None,
            )
        };
        let data = WlanMemory(data.cast::<WLAN_CONNECTION_ATTRIBUTES>());
        if result != ERROR_SUCCESS.0 || data.0.is_null() {
            return None;
        }
        // SAFETY: the query succeeded, so `data` is a WLAN_CONNECTION_ATTRIBUTES.
        let attributes = unsafe { &(*data.0).wlanAssociationAttributes };
        Some((ssid_text(&attributes.dot11Ssid), attributes.wlanSignalQuality.min(100) as u8))
    }

    fn available(
        &self,
        interface: &GUID,
    ) -> Result<WlanList<WLAN_AVAILABLE_NETWORK_LIST, WLAN_AVAILABLE_NETWORK>, u32> {
        let mut list: *mut WLAN_AVAILABLE_NETWORK_LIST = std::ptr::null_mut();
        let result = unsafe { WlanGetAvailableNetworkList(self.handle, interface, 0, None, &mut list) };
        let memory = WlanMemory(list);
        if result != ERROR_SUCCESS.0 || list.is_null() {
            return Err(result);
        }
        // SAFETY: the call succeeded, so the list holds `dwNumberOfItems` networks after its header.
        let (items, count) = unsafe { (std::ptr::addr_of!((*list).Network).cast(), (*list).dwNumberOfItems as usize) };
        Ok(WlanList { _memory: memory, items, count })
    }

    /// The saved profile called `name`, null-terminated.
    fn profile_named(&self, interface: &GUID, name: &str) -> Option<Vec<u16>> {
        let mut list: *mut WLAN_PROFILE_INFO_LIST = std::ptr::null_mut();
        if unsafe { WlanGetProfileList(self.handle, interface, None, &mut list) } != ERROR_SUCCESS.0 || list.is_null() {
            return None;
        }
        let memory = WlanMemory(list);
        // SAFETY: the call succeeded, so the list holds `dwNumberOfItems` profiles after its header.
        let profiles = unsafe {
            std::slice::from_raw_parts(
                std::ptr::addr_of!((*memory.0).ProfileInfo)
                    .cast::<windows::Win32::NetworkManagement::WiFi::WLAN_PROFILE_INFO>(),
                (*memory.0).dwNumberOfItems as usize,
            )
        };
        profiles.iter().find(|p| text(&p.strProfileName) == name).map(|p| p.strProfileName.to_vec())
    }
}

impl Drop for Wlan {
    fn drop(&mut self) {
        // Unregistering waits for a running callback, so the callback box outlives every call into it.
        unsafe {
            let _ = WlanRegisterNotification(self.handle, WLAN_NOTIFICATION_SOURCE_NONE, false, None, None, None, None);
        }
        unsafe { WlanCloseHandle(self.handle, None) };
    }
}

unsafe extern "system" fn wlan_notice(_data: *mut L2_NOTIFICATION_DATA, context: *mut c_void) {
    // SAFETY: `context` is the callback box `Wlan` keeps until notifications are unregistered.
    let callback = unsafe { &*(context as *const Callback) };
    callback();
}

/// An event Windows sets on a change, watched by the thread pool, with an optional registry key it belongs to.
struct Signal {
    wait: HANDLE,
    event: HANDLE,
    key: Option<HKEY>,
    _callback: Box<Callback>,
}

impl Signal {
    /// Calls `callback` on a pool thread each time `event` (auto-reset) is set; takes the event (and key).
    fn watch(event: HANDLE, key: Option<HKEY>, callback: Callback) -> Option<Self> {
        let callback = Box::new(callback);
        let context: *const Callback = &*callback;
        let mut wait = HANDLE::default();
        let registered = unsafe {
            RegisterWaitForSingleObject(
                &mut wait,
                event,
                Some(signalled),
                Some(context.cast()),
                u32::MAX,
                WT_EXECUTEDEFAULT,
            )
        };
        let signal = Self { wait, event, key, _callback: callback };
        registered.is_ok().then_some(signal)
    }
}

impl Drop for Signal {
    fn drop(&mut self) {
        // INVALID_HANDLE_VALUE: wait until a running callback returns, so the callback box outlives it.
        if !self.wait.is_invalid() {
            let _ = unsafe { UnregisterWaitEx(self.wait, Some(INVALID_HANDLE_VALUE)) };
        }
        let _ = unsafe { CloseHandle(self.event) };
        if let Some(key) = self.key {
            let _ = unsafe { RegCloseKey(key) };
        }
    }
}

unsafe extern "system" fn signalled(context: *mut c_void, _timed_out: bool) {
    // SAFETY: `context` is the callback box `Signal` keeps until the wait is unregistered.
    let callback = unsafe { &*(context as *const Callback) };
    callback();
}

/// RAS sets an event whenever any connection starts or ends.
fn watch_ras(callback: Callback) -> Option<Signal> {
    let event = unsafe { CreateEventW(None, false, false, PCWSTR::null()) }.ok()?;
    let any = HRASCONN(INVALID_HANDLE_VALUE.0);
    if unsafe { RasConnectionNotificationW(any, event, RASCN_Connection | RASCN_Disconnection) } != ERROR_SUCCESS.0 {
        let _ = unsafe { CloseHandle(event) };
        return None;
    }
    Signal::watch(event, None, callback)
}

/// Asks for one notice when the airplane mode value changes; Windows needs a new request after each.
fn arm(key: HKEY, event: HANDLE) -> bool {
    let filter = REG_NOTIFY_CHANGE_LAST_SET | REG_NOTIFY_THREAD_AGNOSTIC;
    let result = unsafe { RegNotifyChangeKeyValue(key, false, filter, Some(event), true) };
    result == ERROR_SUCCESS
}

/// Watches the airplane mode value, asking again after each change before calling `callback`.
fn watch_airplane(callback: Callback) -> Option<Signal> {
    let mut key = HKEY::default();
    let rights = KEY_NOTIFY | KEY_QUERY_VALUE;
    if unsafe { RegOpenKeyExW(HKEY_LOCAL_MACHINE, RADIO_STATE_KEY, None, rights, &mut key) } != ERROR_SUCCESS {
        return None;
    }
    let Ok(event) = (unsafe { CreateEventW(None, false, false, PCWSTR::null()) }) else {
        let _ = unsafe { RegCloseKey(key) };
        return None;
    };
    if !arm(key, event) {
        let _ = unsafe { CloseHandle(event) };
        let _ = unsafe { RegCloseKey(key) };
        return None;
    }
    // Handles are plain numbers to the pool thread; `Signal` closes them only after the last callback.
    let (raw_key, raw_event) = (key.0 as usize, event.0 as usize);
    let rearm = Box::new(move || {
        arm(HKEY(raw_key as *mut c_void), HANDLE(raw_event as *mut c_void));
        callback();
    });
    Signal::watch(event, Some(key), rearm)
}
