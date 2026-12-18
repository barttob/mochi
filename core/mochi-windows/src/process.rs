//! Processes: listing and ending them, telling them apart, waiting for one to end, and the resource numbers Mochi's
//! budgets are measured in.

use windows::Win32::Foundation::{CloseHandle, FILETIME, HANDLE, STILL_ACTIVE, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::ProcessStatus::{
    GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX,
};
use windows::Win32::System::SystemInformation::GetSystemTimePreciseAsFileTime;
use windows::Win32::System::Threading::{
    GR_GDIOBJECTS, GR_USEROBJECTS, GetCurrentProcess, GetCurrentProcessId, GetExitCodeProcess, GetGuiResources,
    GetProcessTimes, INFINITE, OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
    PROCESS_TERMINATE, QueryFullProcessImageNameW, TerminateProcess, WaitForSingleObject,
};
use windows::core::PWSTR;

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

/// Waits until no process runs the executable at `path` (compared without case), at most `timeout`; true when none
/// is left.
pub fn wait_for_exit_of(path: &std::path::Path, timeout: std::time::Duration) -> bool {
    let wanted = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    let Some(name) = wanted.file_name().map(|name| name.to_string_lossy().to_lowercase()) else { return true };
    let wanted = comparable(&wanted.to_string_lossy());
    let deadline = std::time::Instant::now() + timeout;
    loop {
        let running = running_image(&name, &wanted);
        if running.is_empty() {
            return true;
        }
        for process in &running {
            let left = deadline.saturating_duration_since(std::time::Instant::now());
            let ms = u32::try_from(left.as_millis()).unwrap_or(INFINITE - 1);
            if unsafe { WaitForSingleObject(process.0, ms) } != WAIT_OBJECT_0 {
                return false;
            }
        }
        // Every one found has ended; look again for any started meanwhile.
    }
}

/// A path as `wait_for_exit_of` compares it: without the `\\?\` prefix, in lower case.
fn comparable(path: &str) -> String {
    path.strip_prefix(r"\\?\").unwrap_or(path).to_lowercase()
}

/// Other processes whose executable is at `wanted` (as `comparable` gives it, with the file name `name` in lower
/// case), opened so their end can be waited for.
fn running_image(name: &str, wanted: &str) -> Vec<Process> {
    let Ok(snapshot) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }) else { return Vec::new() };
    let snapshot = Process(snapshot);
    let me = unsafe { GetCurrentProcessId() };
    let mut entry = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
    let mut found = Vec::new();
    let mut more = unsafe { Process32FirstW(snapshot.0, &mut entry) }.is_ok();
    while more {
        let len = entry.szExeFile.iter().position(|&c| c == 0).unwrap_or(entry.szExeFile.len());
        // Processes this one may not open (another user's, protected ones) cannot be ours to wait for; one that has
        // ended but is still held open by someone is already gone.
        if entry.th32ProcessID != me
            && String::from_utf16_lossy(&entry.szExeFile[..len]).to_lowercase() == name
            && let Ok(process) = Process::open(entry.th32ProcessID)
            && unsafe { WaitForSingleObject(process.0, 0) } == WAIT_TIMEOUT
            && image_path(&process).is_some_and(|image| comparable(&image) == wanted)
        {
            found.push(process);
        }
        more = unsafe { Process32NextW(snapshot.0, &mut entry) }.is_ok();
    }
    found
}

/// The full path of a process's executable.
fn image_path(process: &Process) -> Option<String> {
    let mut path = [0u16; 1024];
    let mut len = path.len() as u32;
    unsafe { QueryFullProcessImageNameW(process.0, PROCESS_NAME_WIN32, PWSTR(path.as_mut_ptr()), &mut len) }.ok()?;
    Some(String::from_utf16_lossy(&path[..len as usize]))
}

/// A running process as Task Manager's Details list names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProcessInfo {
    pub pid: u32,
    /// The executable's file name, e.g. `notepad.exe`.
    pub name: String,
}

/// Every running process except the System Idle Process (0) and System (4).
pub fn list() -> Vec<ProcessInfo> {
    let Ok(snapshot) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }) else { return Vec::new() };
    let snapshot = Process(snapshot);
    let mut entry = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
    let mut found = Vec::new();
    let mut more = unsafe { Process32FirstW(snapshot.0, &mut entry) }.is_ok();
    while more {
        if !matches!(entry.th32ProcessID, 0 | 4) {
            let len = entry.szExeFile.iter().position(|&c| c == 0).unwrap_or(entry.szExeFile.len());
            let name = String::from_utf16_lossy(&entry.szExeFile[..len]);
            found.push(ProcessInfo { pid: entry.th32ProcessID, name });
        }
        more = unsafe { Process32NextW(snapshot.0, &mut entry) }.is_ok();
    }
    found
}

/// Ends a process at once, as Task Manager's End task does: it gets no chance to save anything.
pub fn end(pid: u32) -> crate::Result<()> {
    let process = Process(unsafe { OpenProcess(PROCESS_TERMINATE, false, pid) }?);
    unsafe { TerminateProcess(process.0, 1) }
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

#[cfg(test)]
mod tests {
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    use super::*;

    #[test]
    fn lists_and_ends_processes() {
        let me = std::process::id();
        let listed = list();
        let own = listed.iter().find(|process| process.pid == me).expect("this process is listed");
        assert!(own.name.to_lowercase().ends_with(".exe"), "{own:?}");
        assert!(listed.iter().all(|process| process.pid != 0 && process.pid != 4));

        let mut child =
            Command::new("cmd.exe").stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap();
        assert!(list().iter().any(|process| process.pid == child.id() && process.name.eq_ignore_ascii_case("cmd.exe")));
        end(child.id()).unwrap();
        let status = child.wait().unwrap();
        assert_eq!(status.code(), Some(1));
    }

    #[test]
    fn nothing_running_a_path_needs_no_wait() {
        let start = Instant::now();
        assert!(wait_for_exit_of(std::path::Path::new(r"C:\Nowhere\mochi-not-running.exe"), Duration::from_secs(5)));
        assert!(start.elapsed() < Duration::from_secs(1));
    }

    #[test]
    fn waits_for_every_process_running_a_path() {
        let folder = std::env::temp_dir().join(format!("mochi-wait-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let exe = folder.join("Mochi-Wait.exe");
        let system = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
        std::fs::copy(std::path::Path::new(&system).join(r"System32\cmd.exe"), &exe).unwrap();
        // cmd reads commands from its input until it ends.
        let mut child =
            Command::new(&exe).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap();

        let shouted = std::path::PathBuf::from(format!(r"\\?\{}", exe.display()).to_uppercase());
        assert!(!wait_for_exit_of(&shouted, Duration::from_millis(100)));
        drop(child.stdin.take());
        assert!(wait_for_exit_of(&exe, Duration::from_secs(10)));
        assert!(child.try_wait().unwrap().is_some());
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
