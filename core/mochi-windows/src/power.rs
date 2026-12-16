//! Power state and actions: battery, lock, sleep, hibernate, restart, shut down, sign out.

use mochi_core::events::PowerState;
use windows::Win32::Foundation::{E_FAIL, ERROR_NOT_ALL_ASSIGNED, GetLastError, HANDLE, LUID};
use windows::Win32::Security::{
    AdjustTokenPrivileges, LUID_AND_ATTRIBUTES, LookupPrivilegeValueW, SE_PRIVILEGE_ENABLED, SE_SHUTDOWN_NAME,
    TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES, TOKEN_QUERY,
};
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS, SetSuspendState};
use windows::Win32::System::Shutdown::{
    EWX_LOGOFF, EWX_POWEROFF, EWX_REBOOT, EXIT_WINDOWS_FLAGS, ExitWindowsEx, LockWorkStation,
    SHTDN_REASON_FLAG_PLANNED, SHTDN_REASON_MAJOR_OTHER,
};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows::core::Owned;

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
        assert_eq!(desktop, PowerState { on_battery: false, battery_percent: None, charging: false, saver: false });
        let unplugged = state_from(&raw(0, 1, 64, 1));
        assert_eq!(unplugged, PowerState { on_battery: true, battery_percent: Some(64), charging: false, saver: true });
        let charging = state_from(&raw(1, CHARGING | 1, 80, 0));
        assert_eq!(charging.battery_percent, Some(80));
        assert!(charging.charging && !charging.on_battery);
        assert_eq!(state_from(&raw(255, UNKNOWN, UNKNOWN, 0)).battery_percent, None);
    }
}
