//! Processes: telling them apart, waiting for one to end, and the resource numbers Mochi's budgets are measured in.

use windows::Win32::Foundation::{CloseHandle, FILETIME, HANDLE, STILL_ACTIVE, WAIT_OBJECT_0};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::ProcessStatus::{
    GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX,
};
use windows::Win32::System::SystemInformation::GetSystemTimePreciseAsFileTime;
use windows::Win32::System::Threading::{
    GR_GDIOBJECTS, GR_USEROBJECTS, GetCurrentProcess, GetExitCodeProcess, GetGuiResources, GetProcessTimes, INFINITE,
    OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, WaitForSingleObject,
};

/// A process handle closed on drop.
pub(crate) struct Process(HANDLE);

impl Process {
    pub(crate) fn open(pid: u32) -> crate::Result<Self> {
        unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE, false, pid) }.map(Self)
    }

    pub(crate) fn handle(&self) -> HANDLE {
        self.0
    }

    fn times(&self) -> crate::Result<[FILETIME; 4]> {
        let mut t = [FILETIME::default(); 4];
        let [created, exited, kernel, user] = &mut t;
        unsafe { GetProcessTimes(self.0, created, exited, kernel, user)? };
        Ok(t)
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.0) };
    }
}

fn ticks(time: FILETIME) -> u64 {
    (u64::from(time.dwHighDateTime) << 32) | u64::from(time.dwLowDateTime)
}

/// When a process started, in 100 ns ticks since 1601. With the id, this names a process uniquely.
pub fn start_time(pid: u32) -> crate::Result<u64> {
    Ok(ticks(Process::open(pid)?.times()?[0]))
}

/// True while the process with this id and start time is still running.
pub fn is_running(pid: u32, started: u64) -> bool {
    let Ok(process) = Process::open(pid) else { return false };
    let mut code = 0;
    let alive = unsafe { GetExitCodeProcess(process.0, &mut code) }.is_ok() && code == STILL_ACTIVE.0 as u32;
    alive && process.times().is_ok_and(|t| ticks(t[0]) == started)
}

/// Milliseconds since this process was created.
pub fn uptime_ms() -> u64 {
    let process = Process(unsafe { GetCurrentProcess() });
    let created = process.times().map(|t| ticks(t[0])).unwrap_or_default();
    std::mem::forget(process); // the pseudo handle must not be closed
    let now = ticks(unsafe { GetSystemTimePreciseAsFileTime() });
    now.saturating_sub(created) / 10_000
}

/// A handle on another process, held so its end can be waited for even if it ends before the wait starts.
pub struct Watch(Process);

impl Watch {
    pub fn open(pid: u32) -> crate::Result<Self> {
        Process::open(pid).map(Self)
    }

    /// Blocks until the process ends.
    pub fn wait(&self) {
        let result = unsafe { WaitForSingleObject(self.0.0, INFINITE) };
        debug_assert_eq!(result, WAIT_OBJECT_0);
    }
}

/// Resource use of one process.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Usage {
    /// Committed memory only this process uses.
    pub private_bytes: u64,
    /// Physical memory in use, shared pages included.
    pub working_set: u64,
    /// Processor time, user and kernel, in milliseconds.
    pub cpu_ms: u64,
    pub gdi_objects: u32,
    pub user_objects: u32,
}

pub fn usage() -> Usage {
    let process = Process(unsafe { GetCurrentProcess() });
    let usage = usage_of(&process).unwrap_or_default();
    std::mem::forget(process); // the pseudo handle must not be closed
    usage
}

/// Usage of another process; fails when Windows does not let this one look.
pub fn usage_of_pid(pid: u32) -> crate::Result<Usage> {
    usage_of(&Process::open(pid)?)
}

fn usage_of(process: &Process) -> crate::Result<Usage> {
    let mut memory = PROCESS_MEMORY_COUNTERS_EX::default();
    let size = size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
    unsafe { GetProcessMemoryInfo(process.0, (&raw mut memory).cast::<PROCESS_MEMORY_COUNTERS>(), size)? };
    let [_, _, kernel, user] = process.times()?;
    Ok(Usage {
        private_bytes: memory.PrivateUsage as u64,
        working_set: memory.WorkingSetSize as u64,
        cpu_ms: (ticks(kernel) + ticks(user)) / 10_000,
        gdi_objects: unsafe { GetGuiResources(process.0, GR_GDIOBJECTS) },
        user_objects: unsafe { GetGuiResources(process.0, GR_USEROBJECTS) },
    })
}

/// Ids of running processes whose executable has this file name, compared without case.
pub fn find_by_name(exe: &str) -> Vec<u32> {
    let Ok(snapshot) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }) else { return Vec::new() };
    let snapshot = Process(snapshot);
    let mut entry = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
    let mut found = Vec::new();
    let mut more = unsafe { Process32FirstW(snapshot.0, &mut entry) }.is_ok();
    while more {
        let len = entry.szExeFile.iter().position(|&c| c == 0).unwrap_or(entry.szExeFile.len());
        if String::from_utf16_lossy(&entry.szExeFile[..len]).eq_ignore_ascii_case(exe) {
            found.push(entry.th32ProcessID);
        }
        more = unsafe { Process32NextW(snapshot.0, &mut entry) }.is_ok();
    }
    found
}
