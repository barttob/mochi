//! Power state and actions: battery, power mode, keep awake, lock, sleep, hibernate, restart, shut down, sign out.

use mochi_core::events::{PowerMode, PowerState};
use windows::Win32::Foundation::{
    E_FAIL, ERROR_NOT_ALL_ASSIGNED, GetLastError, HANDLE, HLOCAL, LUID, LocalFree, WIN32_ERROR,
};
use windows::Win32::Security::{
    AdjustTokenPrivileges, LUID_AND_ATTRIBUTES, LookupPrivilegeValueW, SE_PRIVILEGE_ENABLED, SE_SHUTDOWN_NAME,
    TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES, TOKEN_QUERY,
};
use windows::Win32::System::Power::{
    EFFECTIVE_POWER_MODE, EFFECTIVE_POWER_MODE_V2, ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED,
    GetSystemPowerStatus, PowerGetActiveScheme, PowerRegisterForEffectivePowerModeNotifications,
    PowerUnregisterFromEffectivePowerModeNotifications, SYSTEM_POWER_STATUS, SetSuspendState, SetThreadExecutionState,
};
use windows::Win32::System::Shutdown::{
    EWX_LOGOFF, EWX_POWEROFF, EWX_REBOOT, EXIT_WINDOWS_FLAGS, ExitWindowsEx, LockWorkStation,
    SHTDN_REASON_FLAG_PLANNED, SHTDN_REASON_MAJOR_OTHER,
};
use windows::Win32::System::SystemServices::GUID_TYPICAL_POWER_SAVINGS;
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows::core::{GUID, Owned};

use crate::window::Waker;

// The power mode overlay calls are exported by powrprof.dll but missing from the Windows metadata.
windows_core::link!("powrprof.dll" "system" fn PowerGetActualOverlayScheme(overlay: *mut GUID) -> u32);
windows_core::link!("powrprof.dll" "system" fn PowerSetActiveOverlayScheme(overlay: GUID) -> u32);

/// The overlays Settings › System › Power picks. Balanced is no overlay at all (the zero GUID).
const BEST_EFFICIENCY: GUID = GUID::from_u128(0x961cc777_2547_4f9d_8174_7d86181b8a7a);
const BALANCED: GUID = GUID::zeroed();
const BEST_PERFORMANCE: GUID = GUID::from_u128(0xded574b5_45a0_4f42_8737_46345c09c238);
/// "High Performance Overlay": the "better performance" step of Windows 10's four-step slider.
const BETTER_PERFORMANCE: GUID = GUID::from_u128(0x3af9b8d9_7c97_431d_ad78_34a8bfea439f);

/// `BatteryFlag` values: no system battery, charging, and status unknown.
const NO_BATTERY: u8 = 128;
const CHARGING: u8 = 8;
const UNKNOWN: u8 = 255;

/// The power source, battery and battery saver right now. A failed query reads as mains power without a battery.
pub fn status() -> PowerState {
    let mut raw = SYSTEM_POWER_STATUS::default();
    match unsafe { GetSystemPowerStatus(&mut raw) } {
        Ok(()) => state_from(&raw),
        Err(_) => PowerState::default(),
    }
}

fn state_from(raw: &SYSTEM_POWER_STATUS) -> PowerState {
    let known = raw.BatteryFlag != UNKNOWN;
    let has_battery = known && raw.BatteryFlag & NO_BATTERY == 0;
    PowerState {
        on_battery: raw.ACLineStatus == 0,
        battery_percent: (has_battery && raw.BatteryLifePercent <= 100).then_some(raw.BatteryLifePercent),
        charging: has_battery && raw.BatteryFlag & CHARGING != 0,
        saver: raw.SystemStatusFlag & 1 != 0,
        ..PowerState::default()
    }
}

/// Windows' power mode for the current power source; None when the active plan has no power modes (Windows
/// offers them only on the Balanced plan).
pub fn mode() -> Option<PowerMode> {
    let mut plan: *mut GUID = core::ptr::null_mut();
    if unsafe { PowerGetActiveScheme(None, &mut plan) }.is_err() || plan.is_null() {
        return None;
    }
    // SAFETY: PowerGetActiveScheme succeeded, so `plan` points to a GUID it allocated with LocalAlloc.
    let balanced = unsafe { *plan } == GUID_TYPICAL_POWER_SAVINGS;
    let _ = unsafe { LocalFree(Some(HLOCAL(plan.cast()))) };
    if !balanced {
        return None;
    }
    let mut overlay = GUID::zeroed();
    let error = unsafe { PowerGetActualOverlayScheme(&mut overlay) };
    if error != 0 { None } else { mode_from(overlay) }
}

/// Switches Windows' power mode for the current power source, as Settings › System › Power does.
pub fn set_mode(mode: PowerMode) -> crate::Result<()> {
    WIN32_ERROR(unsafe { PowerSetActiveOverlayScheme(overlay_for(mode)) }).ok()
}

fn mode_from(overlay: GUID) -> Option<PowerMode> {
    match overlay {
        BEST_EFFICIENCY => Some(PowerMode::BestEfficiency),
        BALANCED => Some(PowerMode::Balanced),
        BEST_PERFORMANCE | BETTER_PERFORMANCE => Some(PowerMode::BestPerformance),
        _ => None,
    }
}

fn overlay_for(mode: PowerMode) -> GUID {
    match mode {
        PowerMode::BestEfficiency => BEST_EFFICIENCY,
        PowerMode::Balanced => BALANCED,
        PowerMode::BestPerformance => BEST_PERFORMANCE,
    }
}

/// Wakes a window whenever Windows' effective power mode changes (a new power mode, battery saver, game mode),
/// and once right after it starts. Dropping it stops the notices.
pub struct ModeWatch {
    handle: *mut core::ffi::c_void,
}

impl ModeWatch {
    pub fn new(waker: Waker) -> crate::Result<Self> {
        let mut handle = core::ptr::null_mut();
        // The context is the window handle itself, not a pointer to memory: a notice that runs late, even after
        // unregistering, only posts to a window that may be gone, which fails harmlessly.
        let registered = unsafe {
            PowerRegisterForEffectivePowerModeNotifications(
                EFFECTIVE_POWER_MODE_V2,
                Some(mode_changed),
                Some(waker.raw() as *const _),
                &mut handle,
            )
        };
        registered?;
        Ok(Self { handle })
    }
}

impl Drop for ModeWatch {
    fn drop(&mut self) {
        let _ = unsafe { PowerUnregisterFromEffectivePowerModeNotifications(self.handle) };
    }
}

/// Runs on a Windows thread pool thread; it only posts a wake-up to the watching window's thread.
unsafe extern "system" fn mode_changed(_: EFFECTIVE_POWER_MODE, context: *const core::ffi::c_void) {
    Waker::from_raw(context as isize).wake();
}

/// Keeps the PC and its screens awake while it lives: Windows lists it under `powercfg /requests` for this
/// process. Execution states belong to a thread, so it must be dropped on the thread that made it.
pub struct KeepAwake(());

impl KeepAwake {
    pub fn new() -> crate::Result<Self> {
        let previous = unsafe { SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED) };
        if previous.0 == 0 { Err(crate::Error::from_thread()) } else { Ok(Self(())) }
    }
}

impl Drop for KeepAwake {
    fn drop(&mut self) {
        // Fails only for invalid flags.
        let _ = unsafe { SetThreadExecutionState(ES_CONTINUOUS) };
    }
}

pub fn lock() -> crate::Result<()> {
    unsafe { LockWorkStation() }
}

/// Starts sleep. Windows returns from the call only after waking, so it runs on a thread of its own.
pub fn sleep() -> crate::Result<()> {
    suspend(false)
}

/// Starts hibernation, on a thread of its own like `sleep`.
pub fn hibernate() -> crate::Result<()> {
    suspend(true)
}

pub fn restart() -> crate::Result<()> {
    enable_shutdown_privilege()?;
    exit_windows(EWX_REBOOT)
}

pub fn shutdown() -> crate::Result<()> {
    enable_shutdown_privilege()?;
    exit_windows(EWX_POWEROFF)
}

pub fn sign_out() -> crate::Result<()> {
    exit_windows(EWX_LOGOFF)
}

fn exit_windows(flags: EXIT_WINDOWS_FLAGS) -> crate::Result<()> {
    unsafe { ExitWindowsEx(flags, SHTDN_REASON_FLAG_PLANNED | SHTDN_REASON_MAJOR_OTHER) }
}

fn suspend(hibernate: bool) -> crate::Result<()> {
    enable_shutdown_privilege()?;
    std::thread::Builder::new()
        .name("mochi-suspend".into())
        .spawn(move || {
            // The result only says whether the PC suspended, which is past by the time the call returns.
            let _ = unsafe { SetSuspendState(hibernate, false, false) };
        })
        .map(drop)
        .map_err(|e| crate::Error::new(E_FAIL, e.to_string()))
}

/// Sleep, hibernate, restart and shut down need SeShutdownPrivilege switched on in this process's token.
fn enable_shutdown_privilege() -> crate::Result<()> {
    let mut token = HANDLE::default();
    unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY, &mut token)? };
    // SAFETY: OpenProcessToken succeeded, so `token` is a handle this function owns.
    let token = unsafe { Owned::new(token) };
    let mut luid = LUID::default();
    unsafe { LookupPrivilegeValueW(None, SE_SHUTDOWN_NAME, &mut luid)? };
    let privileges = TOKEN_PRIVILEGES {
        PrivilegeCount: 1,
        Privileges: [LUID_AND_ATTRIBUTES { Luid: luid, Attributes: SE_PRIVILEGE_ENABLED }],
    };
    unsafe { AdjustTokenPrivileges(*token, false, Some(&privileges), 0, None, None)? };
    // AdjustTokenPrivileges also succeeds when the token does not hold the privilege at all.
    let error = unsafe { GetLastError() };
    if error == ERROR_NOT_ALL_ASSIGNED { Err(error.into()) } else { Ok(()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raw(ac: u8, flag: u8, percent: u8, saver: u8) -> SYSTEM_POWER_STATUS {
        SYSTEM_POWER_STATUS {
            ACLineStatus: ac,
            BatteryFlag: flag,
            BatteryLifePercent: percent,
            SystemStatusFlag: saver,
            ..Default::default()
        }
    }

    #[test]
    fn reads_battery_states() {
        let desktop = state_from(&raw(1, NO_BATTERY, UNKNOWN, 0));
        assert_eq!(
            desktop,
            PowerState {
                on_battery: false,
                battery_percent: None,
                charging: false,
                saver: false,
                ..PowerState::default()
            }
        );
        let unplugged = state_from(&raw(0, 1, 64, 1));
        assert_eq!(
            unplugged,
            PowerState {
                on_battery: true,
                battery_percent: Some(64),
                charging: false,
                saver: true,
                ..PowerState::default()
            }
        );
        let charging = state_from(&raw(1, CHARGING | 1, 80, 0));
        assert_eq!(charging.battery_percent, Some(80));
        assert!(charging.charging && !charging.on_battery);
        assert_eq!(state_from(&raw(255, UNKNOWN, UNKNOWN, 0)).battery_percent, None);
    }

    #[test]
    fn maps_overlays_to_modes_and_back() {
        for mode in [PowerMode::BestEfficiency, PowerMode::Balanced, PowerMode::BestPerformance] {
            assert_eq!(mode_from(overlay_for(mode)), Some(mode));
        }
        assert_eq!(mode_from(GUID::zeroed()), Some(PowerMode::Balanced));
        assert_eq!(mode_from(BETTER_PERFORMANCE), Some(PowerMode::BestPerformance));
        assert_eq!(mode_from(GUID::from_u128(0x381b4222_f694_41f0_9685_ff5bb260df2e)), None);
    }
}
