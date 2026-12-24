//! The fence around a Mod (decision 0038): an AppContainer without the user's files or, unless allowed, the internet; a
//! window station and desktop of its own; a job that holds it to one process and its memory; and an environment and
//! handles that carry nothing of the user's.
//!
//! A desktop is made in the window station of the process that asks for it, and changing that moves the whole process.
//! So a helper does it: another run of the program (`host`), which makes both, starts the Mod, and ends once this
//! process holds everything that must live as long as the Mod.

use std::fs::File;
use std::io::{Read, Write};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use windows::Win32::Foundation::{
    CloseHandle, DUPLICATE_SAME_ACCESS, DuplicateHandle, E_FAIL, E_INVALIDARG, ERROR_ALREADY_EXISTS, GetLastError,
    HANDLE, HANDLE_FLAG_INHERIT, INVALID_HANDLE_VALUE, SetHandleInformation, WAIT_OBJECT_0,
};
use windows::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, ConvertStringSidToSidW, EXPLICIT_ACCESS_W, GRANT_ACCESS,
    GetNamedSecurityInfoW, SDDL_REVISION_1, SE_FILE_OBJECT, SetEntriesInAclW, SetNamedSecurityInfoW, TRUSTEE_IS_SID,
    TRUSTEE_W,
};
use windows::Win32::Security::Isolation::{
    CreateAppContainerProfile, DeleteAppContainerProfile, DeriveAppContainerSidFromAppContainerName,
    GetAppContainerFolderPath,
};
use windows::Win32::Security::{
    ACL, CreateWellKnownSid, DACL_SECURITY_INFORMATION, FreeSid, LABEL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR,
    PSID, SECURITY_ATTRIBUTES, SECURITY_CAPABILITIES, SID_AND_ATTRIBUTES, SUB_CONTAINERS_AND_OBJECTS_INHERIT,
    SetUserObjectSecurity, WinCapabilityInternetClientSid,
};
use windows::Win32::Storage::FileSystem::{FILE_GENERIC_EXECUTE, FILE_GENERIC_READ};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::IO::{CreateIoCompletionPort, GetQueuedCompletionStatus, OVERLAPPED};
use windows::Win32::System::JobObjects::{
    CreateJobObjectW, JOB_OBJECT_LIMIT_ACTIVE_PROCESS, JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION,
    JOB_OBJECT_LIMIT_JOB_MEMORY, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOB_OBJECT_LIMIT_PRIORITY_CLASS,
    JOB_OBJECT_UILIMIT, JOBOBJECT_ASSOCIATE_COMPLETION_PORT, JOBOBJECT_BASIC_UI_RESTRICTIONS,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectAssociateCompletionPortInformation, JobObjectBasicUIRestrictions,
    JobObjectExtendedLimitInformation, SetInformationJobObject, TerminateJobObject,
};
use windows::Win32::System::Pipes::CreatePipe;
use windows::Win32::System::StationsAndDesktops::{
    CloseDesktop, CloseWindowStation, CreateDesktopW, CreateWindowStationW, DESKTOP_CONTROL_FLAGS,
    GetUserObjectInformationW, HDESK, HWINSTA, SetProcessWindowStation, UOI_NAME,
};
use windows::Win32::System::SystemServices::JOB_OBJECT_MSG_JOB_MEMORY_LIMIT;
use windows::Win32::System::Threading::{
    BELOW_NORMAL_PRIORITY_CLASS, CREATE_NO_WINDOW, CREATE_UNICODE_ENVIRONMENT, CreateProcessW,
    DeleteProcThreadAttributeList, EXTENDED_STARTUPINFO_PRESENT, GetCurrentProcess, GetExitCodeProcess, GetProcessId,
    InitializeProcThreadAttributeList, LPPROC_THREAD_ATTRIBUTE_LIST, PROC_THREAD_ATTRIBUTE_HANDLE_LIST,
    PROC_THREAD_ATTRIBUTE_JOB_LIST, PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES, PROCESS_INFORMATION,
    STARTF_USESTDHANDLES, STARTUPINFOEXW, STARTUPINFOW, TerminateProcess, UpdateProcThreadAttribute,
    WaitForSingleObject,
};
use windows::core::{HSTRING, PCWSTR, PWSTR};

use crate::pipe::{Local, sid_text, user_sid};

/// Tells the helper which of its handles are its request and answer pipes.
const PIPES: &str = "MOCHI_FENCE";
/// Everything a job can keep from windows: handles, the clipboard, settings, global atoms, desktops and signing out.
const EVERY_UI_LIMIT: u32 = 0xFF;
/// `GENERIC_ALL`, for the user, on the station and the desktop.
const ALL: &str = "GA";

/// What to run inside the fence.
#[derive(Clone, Debug)]
pub struct Launch<'a> {
    /// Names the container, and with it the data folder: letters, digits, `.` and `-`, at most 49.
    pub name: &'a str,
    /// What Windows calls the container.
    pub title: &'a str,
    /// Its working folder, which it may read.
    pub folder: &'a Path,
    pub program: &'a Path,
    pub args: &'a [String],
    pub memory_mb: u32,
    pub internet: bool,
}

/// How to run this program so that it calls `host`.
#[derive(Clone, Debug)]
pub struct Helper {
    pub exe: PathBuf,
    pub args: Vec<String>,
}

/// A program running inside the fence. Dropping it ends the program.
pub struct Fenced {
    process: OwnedHandle,
    job: OwnedHandle,
    /// Hears of allocations refused by the memory limit.
    port: OwnedHandle,
    _place: Place,
    pub pid: u32,
    /// The one folder it can write to.
    pub data: PathBuf,
    pub stdin: Option<File>,
    pub stdout: Option<File>,
    pub stderr: Option<File>,
}

/// The station and desktop the program is on; they go when nobody holds them, and a program that has not looked for
/// them yet then fails to start.
struct Place {
    station: isize,
    desktop: isize,
}

impl Drop for Place {
    fn drop(&mut self) {
        let _ = unsafe { CloseDesktop(HDESK(self.desktop as *mut _)) };
        let _ = unsafe { CloseWindowStation(HWINSTA(self.station as *mut _)) };
    }
}

impl Fenced {
    /// Its exit code once it has ended, waiting at most `timeout`.
    pub fn ended(&self, timeout: Duration) -> Option<u32> {
        let ms = timeout.as_millis().min(u128::from(u32::MAX - 1)) as u32;
        if unsafe { WaitForSingleObject(raw(&self.process), ms) } != WAIT_OBJECT_0 {
            return None;
        }
        let mut code = 0;
        let _ = unsafe { GetExitCodeProcess(raw(&self.process), &mut code) };
        Some(code)
    }

    /// Ends it at once.
    pub fn end(&self) {
        let _ = unsafe { TerminateJobObject(raw(&self.job), 1) };
    }

    /// Whether it asked for more memory than it may have since the last call.
    pub fn wanted_more_memory(&self) -> bool {
        let mut found = false;
        loop {
            let (mut message, mut key, mut overlapped) = (0u32, 0usize, std::ptr::null_mut::<OVERLAPPED>());
            let got = unsafe { GetQueuedCompletionStatus(raw(&self.port), &mut message, &mut key, &mut overlapped, 0) };
            if got.is_err() {
                return found;
            }
            found |= message == JOB_OBJECT_MSG_JOB_MEMORY_LIMIT;
        }
    }
}

/// Starts a program inside the fence. Takes about as long as starting two programs; call it from a service thread.
pub fn start(launch: &Launch, helper: &Helper) -> crate::Result<Fenced> {
    let sid = Container::open(launch.name, launch.title)?;
    let sid_name = sid_text(sid.0)?;
    let data = sid.folder(&sid_name)?;
    let_in(launch.folder, sid.0)?;
    let (job, port) = job(launch.memory_mb)?;
    let (child_in, stdin) = pipe()?;
    let (stdout, child_out) = pipe()?;
    let (stderr, child_err) = pipe()?;
    let desktop = {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        format!("mochi-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed))
    };

    let mut host = Host::start(helper)?;
    let mut fields = Vec::new();
    for handle in [&job, &child_in, &child_out, &child_err] {
        fields.push(host.give(handle)?.to_string());
    }
    fields.extend([
        sid_name,
        desktop,
        u8::from(launch.internet).to_string(),
        text(launch.program.as_os_str().to_string_lossy())?,
        text(launch.folder.as_os_str().to_string_lossy())?,
        text(command_line(launch.program, launch.args).into())?,
    ]);
    let answer = host.ask(&fields.join("\0"))?;
    // This process's own ends of the program's side go, so its pipes close when it does.
    drop((child_in, child_out, child_err));

    let numbers: Vec<isize> = answer.split(' ').filter_map(|n| n.parse().ok()).collect();
    let [process, station, desktop] = numbers[..] else { return Err(crate::Error::new(E_FAIL, answer)) };
    let place = Place { station: host.take(station)?.0 as isize, desktop: host.take(desktop)?.0 as isize };
    let process = host.take(process)?;
    // SAFETY: `take` duplicated the handle into this process, where nobody else owns it.
    let process = unsafe { OwnedHandle::from_raw_handle(process.0) };
    host.finish();
    let pid = unsafe { GetProcessId(raw(&process)) };
    Ok(Fenced {
        process,
        job,
        port,
        _place: place,
        pid,
        data,
        stdin: Some(stdin.into()),
        stdout: Some(stdout.into()),
        stderr: Some(stderr.into()),
    })
}

/// Forgets a container and deletes its data folder. One that does not exist is no error.
pub fn forget(name: &str) -> crate::Result<()> {
    unsafe { DeleteAppContainerProfile(&HSTRING::from(name)) }
}

/// The helper's whole life: makes the station and desktop, starts the program, and ends when told that the caller
/// holds them. Does nothing in a process that `start` did not begin.
pub fn host() -> crate::Result<()> {
    let pipes = std::env::var(PIPES).unwrap_or_default();
    let handles: Vec<isize> = pipes.split(' ').filter_map(|n| n.parse().ok()).collect();
    let [request, answer] = handles[..] else {
        return Err(crate::Error::new(E_INVALIDARG, "this role is started by Mochi itself"));
    };
    // SAFETY: `Host::start` gave this process both handles, and nothing else here uses them.
    let (mut request, mut answer) =
        unsafe { (File::from_raw_handle(request as *mut _), File::from_raw_handle(answer as *mut _)) };
    let Some(asked) = receive(&mut request) else { return Ok(()) };
    let made = place_and_start(&asked);
    let reply = match &made {
        Ok((process, station, desktop)) => {
            format!("{} {} {}", process.as_raw_handle() as isize, station.0 as isize, desktop.0 as isize)
        }
        Err(error) => error.message(),
    };
    send(&mut answer, &reply).map_err(|e| crate::Error::new(E_FAIL, e.to_string()))?;
    // Until the caller has its copies, or is gone.
    let _ = receive(&mut request);
    Ok(())
}

fn place_and_start(asked: &str) -> crate::Result<(OwnedHandle, HWINSTA, HDESK)> {
    let fields: Vec<&str> = asked.split('\0').collect();
    let [job, stdin, stdout, stderr, sid_name, desktop_name, internet, program, folder, line] = fields[..] else {
        return Err(E_INVALIDARG.into());
    };
    let handle = |text: &str| HANDLE(text.parse::<isize>().unwrap_or_default() as *mut _);
    let user = user_sid()?;

    // Windows has one unnamed station for each sign-in, shared by every Mod; what it holds that they could share (the
    // clipboard, atoms) the job refuses. Each desktop is for one container alone.
    let shared = Descriptor::new(&format!("D:P(A;;{ALL};;;{user})(A;;GRGX;;;AC)S:(ML;;NW;;;LW)"))?;
    let security = shared.attributes();
    let station = unsafe { CreateWindowStationW(PCWSTR::null(), 0, MAXIMUM_ALLOWED, Some(&security)) }
        .map_err(|e| at("making a window station", e))?;
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        let what = DACL_SECURITY_INFORMATION | LABEL_SECURITY_INFORMATION;
        unsafe { SetUserObjectSecurity(HANDLE(station.0), &what, shared.0) }
            .map_err(|e| at("opening the window station to Mods", e))?;
    }
    unsafe { SetProcessWindowStation(station) }.map_err(|e| at("moving to the window station", e))?;
    let own = Descriptor::new(&format!("D:P(A;;{ALL};;;{user})(A;;{ALL};;;{sid_name})S:(ML;;NW;;;LW)"))?;
    let security = own.attributes();
    let desktop = unsafe {
        CreateDesktopW(
            &HSTRING::from(desktop_name),
            PCWSTR::null(),
            None,
            DESKTOP_CONTROL_FLAGS(0),
            MAXIMUM_ALLOWED,
            Some(&security),
        )
    }
    .map_err(|e| at("making a desktop", e))?;

    let sid = Sid::parse(sid_name)?;
    let mut client = [0u64; 9];
    let mut size = size_of_val(&client) as u32;
    let client_sid = PSID(client.as_mut_ptr().cast());
    unsafe { CreateWellKnownSid(WinCapabilityInternetClientSid, None, Some(client_sid), &mut size)? };
    const SE_GROUP_ENABLED: u32 = 4;
    let mut capabilities = [SID_AND_ATTRIBUTES { Sid: client_sid, Attributes: SE_GROUP_ENABLED }];
    let mut container = SECURITY_CAPABILITIES { AppContainerSid: sid.0, ..Default::default() };
    // Windows refuses a list that is there but empty.
    if internet == "1" {
        container.Capabilities = capabilities.as_mut_ptr();
        container.CapabilityCount = 1;
    }
    let process = create_process(&Create {
        program: Path::new(program),
        line,
        folder: Some(Path::new(folder)),
        environment: Some(&environment()),
        desktop: Some(&format!("{}\\{desktop_name}", station_name(station)?)),
        stdio: Some([handle(stdin), handle(stdout), handle(stderr)]),
        handles: &[handle(stdin), handle(stdout), handle(stderr)],
        job: Some(handle(job)),
        container: Some(&container),
    })
    .map_err(|e| at("starting the program", e))?;
    Ok((process, station, desktop))
}

fn at(step: &str, error: crate::Error) -> crate::Error {
    crate::Error::new(error.code(), format!("{step}: {}", error.message()))
}

/// Asks for every right the caller has.
const MAXIMUM_ALLOWED: u32 = 0x0200_0000;

fn station_name(station: HWINSTA) -> crate::Result<String> {
    let mut name = [0u16; 128];
    let mut needed = 0;
    let size = size_of_val(&name) as u32;
    let buffer = Some(name.as_mut_ptr().cast());
    unsafe { GetUserObjectInformationW(HANDLE(station.0), UOI_NAME, buffer, size, Some(&mut needed))? };
    let len = name.iter().position(|&c| c == 0).unwrap_or(name.len());
    Ok(String::from_utf16_lossy(&name[..len]))
}

/// The few variables a program needs to start, none of the user's own. Windows points `LOCALAPPDATA`, `TEMP` and
/// `TMP` at the container's folder, and refuses to start it without the first.
fn environment() -> Vec<u16> {
    // In the order Windows wants: by name, without case.
    const KEPT: [&str; 12] = [
        "LOCALAPPDATA",
        "NUMBER_OF_PROCESSORS",
        "OS",
        "PROCESSOR_ARCHITECTURE",
        "ProgramData",
        "ProgramFiles",
        "SystemDrive",
        "SystemRoot",
        "TEMP",
        "TMP",
        "USERPROFILE",
        "windir",
    ];
    let mut out = Vec::new();
    for name in KEPT {
        if let Some(value) = std::env::var_os(name) {
            out.extend(format!("{name}={}", value.to_string_lossy()).encode_utf16().chain([0]));
        }
    }
    out.push(0);
    out
}

/// What `create_process` starts, and how.
struct Create<'a> {
    program: &'a Path,
    line: &'a str,
    folder: Option<&'a Path>,
    /// This process's own when None.
    environment: Option<&'a [u16]>,
    desktop: Option<&'a str>,
    stdio: Option<[HANDLE; 3]>,
    /// The only handles it inherits; each must be inheritable.
    handles: &'a [HANDLE],
    job: Option<HANDLE>,
    container: Option<&'a SECURITY_CAPABILITIES>,
}

fn create_process(create: &Create) -> crate::Result<OwnedHandle> {
    let count = 1 + u32::from(create.job.is_some()) + u32::from(create.container.is_some());
    let mut attributes = Attributes::new(count)?;
    // SAFETY: what each attribute points at outlives CreateProcessW below.
    unsafe {
        attributes.set(PROC_THREAD_ATTRIBUTE_HANDLE_LIST, create.handles.as_ptr(), size_of_val(create.handles))?;
        if let Some(job) = &create.job {
            attributes.set(PROC_THREAD_ATTRIBUTE_JOB_LIST, job, size_of::<HANDLE>())?;
        }
        if let Some(container) = create.container {
            attributes.set(
                PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES,
                container,
                size_of::<SECURITY_CAPABILITIES>(),
            )?;
        }
    }
    let mut desktop: Vec<u16> = create.desktop.into_iter().flat_map(str::encode_utf16).chain([0]).collect();
    let mut line: Vec<u16> = create.line.encode_utf16().chain([0]).collect();
    let folder = create.folder.map(HSTRING::from);
    let mut startup = STARTUPINFOEXW {
        StartupInfo: STARTUPINFOW { cb: size_of::<STARTUPINFOEXW>() as u32, ..Default::default() },
        lpAttributeList: attributes.list(),
    };
    if create.desktop.is_some() {
        startup.StartupInfo.lpDesktop = PWSTR(desktop.as_mut_ptr());
    }
    if let Some([stdin, stdout, stderr]) = create.stdio {
        startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
        startup.StartupInfo.hStdInput = stdin;
        startup.StartupInfo.hStdOutput = stdout;
        startup.StartupInfo.hStdError = stderr;
    }
    let mut made = PROCESS_INFORMATION::default();
    unsafe {
        CreateProcessW(
            &HSTRING::from(create.program),
            Some(PWSTR(line.as_mut_ptr())),
            None,
            None,
            true,
            CREATE_NO_WINDOW | CREATE_UNICODE_ENVIRONMENT | EXTENDED_STARTUPINFO_PRESENT,
            create.environment.map(|block| block.as_ptr().cast()),
            folder.as_ref().map_or(PCWSTR::null(), |folder| PCWSTR(folder.as_ptr())),
            &startup.StartupInfo,
            &mut made,
        )?;
        let _ = CloseHandle(made.hThread);
    }
    // SAFETY: CreateProcessW succeeded, so the handle is open and owned by nobody else.
    Ok(unsafe { OwnedHandle::from_raw_handle(made.hProcess.0) })
}

/// A list of process attributes; `usize`s, so it is aligned as Windows wants.
struct Attributes(Vec<usize>);

impl Attributes {
    fn new(count: u32) -> crate::Result<Self> {
        let mut size = 0;
        // Fails by design: it only says how large the list is.
        let _ = unsafe { InitializeProcThreadAttributeList(None, count, None, &mut size) };
        let mut list = Self(vec![0; size.div_ceil(size_of::<usize>())]);
        unsafe { InitializeProcThreadAttributeList(Some(list.list()), count, None, &mut size)? };
        Ok(list)
    }

    fn list(&mut self) -> LPPROC_THREAD_ATTRIBUTE_LIST {
        LPPROC_THREAD_ATTRIBUTE_LIST(self.0.as_mut_ptr().cast())
    }

    /// # Safety
    /// `value` must point at `size` bytes that stay until the list has been used.
    unsafe fn set<T>(&mut self, which: u32, value: *const T, size: usize) -> crate::Result<()> {
        let list = self.list();
        // SAFETY: as the caller promises.
        unsafe { UpdateProcThreadAttribute(list, 0, which as usize, Some(value.cast()), size, None, None) }
    }
}

impl Drop for Attributes {
    fn drop(&mut self) {
        let list = self.list();
        unsafe { DeleteProcThreadAttributeList(list) };
    }
}

/// The helper as this process sees it.
struct Host {
    process: OwnedHandle,
    request: File,
    answer: File,
}

impl Host {
    fn start(helper: &Helper) -> crate::Result<Self> {
        let (their_request, request) = pipe()?;
        let (answer, their_answer) = pipe()?;
        // Another program started at this moment may inherit these two as well. That does no harm: neither side
        // waits for them to close, only for what is sent.
        for handle in [&their_request, &their_answer] {
            unsafe { SetHandleInformation(raw(handle), HANDLE_FLAG_INHERIT.0, HANDLE_FLAG_INHERIT)? };
        }
        let mut environment: Vec<u16> = Vec::new();
        let pipes = format!("{} {}", their_request.as_raw_handle() as isize, their_answer.as_raw_handle() as isize);
        let mut variables: Vec<(String, String)> = std::env::vars_os()
            .map(|(name, value)| (name.to_string_lossy().into_owned(), value.to_string_lossy().into_owned()))
            .filter(|(name, _)| name != PIPES)
            .chain([(PIPES.to_string(), pipes)])
            .collect();
        variables.sort_by_key(|(name, _)| name.to_uppercase());
        for (name, value) in variables {
            environment.extend(format!("{name}={value}").encode_utf16().chain([0]));
        }
        environment.push(0);
        let process = create_process(&Create {
            program: &helper.exe,
            line: &command_line(&helper.exe, &helper.args),
            folder: None,
            environment: Some(&environment),
            desktop: None,
            stdio: None,
            handles: &[raw(&their_request), raw(&their_answer)],
            job: None,
            container: None,
        })?;
        Ok(Self { process, request: request.into(), answer: answer.into() })
    }

    /// Gives the helper a copy of `handle` that programs it starts can inherit; returns its number there.
    fn give(&self, handle: &OwnedHandle) -> crate::Result<isize> {
        let mut copy = HANDLE::default();
        let me = unsafe { GetCurrentProcess() };
        unsafe {
            DuplicateHandle(me, raw(handle), raw(&self.process), &mut copy, 0, true, DUPLICATE_SAME_ACCESS)?;
        }
        Ok(copy.0 as isize)
    }

    /// Takes a handle over from the helper.
    fn take(&self, number: isize) -> crate::Result<HANDLE> {
        let mut own = HANDLE::default();
        let me = unsafe { GetCurrentProcess() };
        let from = HANDLE(number as *mut _);
        // A station in use cannot be closed there, so leave the helper's own handles to its end.
        unsafe { DuplicateHandle(raw(&self.process), from, me, &mut own, 0, false, DUPLICATE_SAME_ACCESS)? };
        Ok(own)
    }

    fn ask(&mut self, request: &str) -> crate::Result<String> {
        let gone = || crate::Error::new(E_FAIL, "the helper that starts Mods ended early");
        send(&mut self.request, request).map_err(|_| gone())?;
        receive(&mut self.answer).ok_or_else(gone)
    }

    fn finish(mut self) {
        let _ = send(&mut self.request, "");
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        // Told to finish it ends by itself; otherwise something failed and nothing waits for it.
        let _ = send(&mut self.request, "");
        if unsafe { WaitForSingleObject(raw(&self.process), 2000) } != WAIT_OBJECT_0 {
            let _ = unsafe { TerminateProcess(raw(&self.process), 1) };
        }
    }
}

/// A length, then that many bytes, so the reader does not depend on the pipe closing.
fn send(pipe: &mut File, text: &str) -> std::io::Result<()> {
    let mut bytes = (text.len() as u32).to_le_bytes().to_vec();
    bytes.extend_from_slice(text.as_bytes());
    pipe.write_all(&bytes)
}

fn receive(pipe: &mut File) -> Option<String> {
    let mut length = [0; 4];
    pipe.read_exact(&mut length).ok()?;
    let mut bytes = vec![0; u32::from_le_bytes(length) as usize];
    pipe.read_exact(&mut bytes).ok()?;
    String::from_utf8(bytes).ok()
}

/// The container's SID; freed on drop.
struct Container(PSID);

impl Container {
    fn open(name: &str, title: &str) -> crate::Result<Self> {
        let name = HSTRING::from(name);
        let title = HSTRING::from(title);
        match unsafe { CreateAppContainerProfile(&name, &title, &title, None) } {
            Ok(sid) => Ok(Self(sid)),
            Err(e) if e.code() == ERROR_ALREADY_EXISTS.to_hresult() => {
                unsafe { DeriveAppContainerSidFromAppContainerName(&name) }.map(Self)
            }
            Err(e) => Err(e),
        }
    }

    fn folder(&self, sid_name: &str) -> crate::Result<PathBuf> {
        let path = unsafe { GetAppContainerFolderPath(&HSTRING::from(sid_name)) }?;
        // SAFETY: the call succeeded, so `path` is a string that ends with a null, allocated for us to free.
        let text = unsafe { String::from_utf16_lossy(path.as_wide()) };
        unsafe { CoTaskMemFree(Some(path.0.cast())) };
        Ok(PathBuf::from(text))
    }
}

impl Drop for Container {
    fn drop(&mut self) {
        unsafe { FreeSid(self.0) };
    }
}

/// A SID read from its text.
struct Sid(PSID, #[allow(dead_code)] Local);

impl Sid {
    fn parse(text: &str) -> crate::Result<Self> {
        let mut sid = PSID::default();
        unsafe { ConvertStringSidToSidW(&HSTRING::from(text), &mut sid)? };
        Ok(Self(sid, Local(sid.0)))
    }
}

/// A security descriptor read from its text.
struct Descriptor(PSECURITY_DESCRIPTOR, #[allow(dead_code)] Local);

impl Descriptor {
    fn new(text: &str) -> crate::Result<Self> {
        let mut descriptor = PSECURITY_DESCRIPTOR::default();
        let text = HSTRING::from(text);
        unsafe { ConvertStringSecurityDescriptorToSecurityDescriptorW(&text, SDDL_REVISION_1, &mut descriptor, None)? };
        Ok(Self(descriptor, Local(descriptor.0)))
    }

    fn attributes(&self) -> SECURITY_ATTRIBUTES {
        SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: self.0.0,
            bInheritHandle: false.into(),
        }
    }
}

/// Lets the container read and run what is in `folder`, files moved there since the last time included.
fn let_in(folder: &Path, sid: PSID) -> crate::Result<()> {
    let path = HSTRING::from(folder);
    let mut old: *mut ACL = std::ptr::null_mut();
    let mut descriptor = PSECURITY_DESCRIPTOR::default();
    let what = DACL_SECURITY_INFORMATION;
    unsafe { GetNamedSecurityInfoW(&path, SE_FILE_OBJECT, what, None, None, Some(&mut old), None, &mut descriptor) }
        .ok()?;
    let _descriptor = Local(descriptor.0);
    let entry = EXPLICIT_ACCESS_W {
        grfAccessPermissions: (FILE_GENERIC_READ | FILE_GENERIC_EXECUTE).0,
        grfAccessMode: GRANT_ACCESS,
        grfInheritance: SUB_CONTAINERS_AND_OBJECTS_INHERIT,
        Trustee: TRUSTEE_W { TrusteeForm: TRUSTEE_IS_SID, ptstrName: PWSTR(sid.0.cast()), ..Default::default() },
    };
    let mut new: *mut ACL = std::ptr::null_mut();
    unsafe { SetEntriesInAclW(Some(&[entry]), Some(old), &mut new) }.ok()?;
    let _new = Local(new.cast());
    unsafe { SetNamedSecurityInfoW(&path, SE_FILE_OBJECT, what, None, None, Some(new), None) }.ok()
}

/// A job for one program of at most `memory_mb`, which ends with this process, and the port that hears about it.
fn job(memory_mb: u32) -> crate::Result<(OwnedHandle, OwnedHandle)> {
    let job = unsafe { CreateJobObjectW(None, PCWSTR::null()) }?;
    // SAFETY: the call succeeded, so the handle is open and owned by nobody else.
    let job = unsafe { OwnedHandle::from_raw_handle(job.0) };
    let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_ACTIVE_PROCESS
        | JOB_OBJECT_LIMIT_JOB_MEMORY
        | JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
        | JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION
        | JOB_OBJECT_LIMIT_PRIORITY_CLASS;
    limits.BasicLimitInformation.ActiveProcessLimit = 1;
    limits.BasicLimitInformation.PriorityClass = BELOW_NORMAL_PRIORITY_CLASS.0;
    limits.JobMemoryLimit = memory_mb as usize * 1024 * 1024;
    let size = size_of_val(&limits) as u32;
    unsafe {
        SetInformationJobObject(raw(&job), JobObjectExtendedLimitInformation, (&raw const limits).cast(), size)?;
    }
    let windows = JOBOBJECT_BASIC_UI_RESTRICTIONS { UIRestrictionsClass: JOB_OBJECT_UILIMIT(EVERY_UI_LIMIT) };
    let size = size_of_val(&windows) as u32;
    unsafe { SetInformationJobObject(raw(&job), JobObjectBasicUIRestrictions, (&raw const windows).cast(), size)? };

    let port = unsafe { CreateIoCompletionPort(INVALID_HANDLE_VALUE, None, 0, 1) }?;
    // SAFETY: the call succeeded, so the handle is open and owned by nobody else.
    let port = unsafe { OwnedHandle::from_raw_handle(port.0) };
    let hear = JOBOBJECT_ASSOCIATE_COMPLETION_PORT { CompletionKey: std::ptr::null_mut(), CompletionPort: raw(&port) };
    let size = size_of_val(&hear) as u32;
    let which = JobObjectAssociateCompletionPortInformation;
    unsafe { SetInformationJobObject(raw(&job), which, (&raw const hear).cast(), size)? };
    Ok((job, port))
}

/// A pipe's reading and writing ends, neither inheritable.
fn pipe() -> crate::Result<(OwnedHandle, OwnedHandle)> {
    let (mut read, mut write) = (HANDLE::default(), HANDLE::default());
    unsafe { CreatePipe(&mut read, &mut write, None, 0)? };
    // SAFETY: the call succeeded, so both handles are open and owned by nobody else.
    Ok(unsafe { (OwnedHandle::from_raw_handle(read.0), OwnedHandle::from_raw_handle(write.0)) })
}

fn raw(handle: &OwnedHandle) -> HANDLE {
    HANDLE(handle.as_raw_handle())
}

/// A null would cut a path or an argument short, and hide the rest from whoever approved it.
fn text(text: std::borrow::Cow<str>) -> crate::Result<String> {
    if text.contains('\0') { Err(E_INVALIDARG.into()) } else { Ok(text.into_owned()) }
}

/// The program and its arguments as one line, quoted the way C programs split it again.
fn command_line(program: &Path, args: &[String]) -> String {
    let mut line = format!("\"{}\"", program.display());
    for arg in args {
        line.push(' ');
        if !arg.is_empty() && !arg.contains([' ', '\t', '"', '\n']) {
            line.push_str(arg);
            continue;
        }
        line.push('"');
        let mut slashes = 0;
        for c in arg.chars() {
            if c == '"' {
                // Backslashes before a quote count double, and the quote needs one of its own.
                line.extend(std::iter::repeat_n('\\', slashes + 1));
            }
            slashes = if c == '\\' { slashes + 1 } else { 0 };
            line.push(c);
        }
        line.extend(std::iter::repeat_n('\\', slashes));
        line.push('"');
    }
    line
}

#[cfg(test)]
mod tests {
    use std::io::BufRead;
    use std::net::{TcpListener, TcpStream, ToSocketAddrs};

    use windows::Win32::Graphics::Gdi::{
        BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, GetDC, SRCCOPY, SelectObject,
    };
    use windows::Win32::System::DataExchange::{GetClipboardData, OpenClipboard};
    use windows::Win32::System::StationsAndDesktops::{OpenDesktopW, OpenWindowStationW, SetThreadDesktop};
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowTextLengthW, SW_HIDE};
    use windows::core::w;

    use super::*;

    /// Not a test: what `Helper` runs in this file's tests. Does nothing in an ordinary run.
    #[test]
    fn helper() {
        if std::env::var_os(PIPES).is_some() {
            host().unwrap();
        }
    }

    /// Not a test: the program inside the fence. Does nothing in an ordinary run.
    #[test]
    fn probe() {
        let args: Vec<String> = std::env::args().collect();
        let Some(at) = args.iter().position(|arg| arg == "probe-inside") else { return };
        let given = |index: usize| args.get(at + index).cloned().unwrap_or_default();
        let say = |what: &str, worked: bool| println!("\n@{what}={worked}");
        match given(1).as_str() {
            "try" => {
                let (secret, own, port, pipe) = (given(2), given(3), given(4), given(5));
                say("own file", std::fs::read_to_string(own).is_ok_and(|text| text == "mine"));
                let data = std::env::var("LOCALAPPDATA").unwrap();
                println!("\n@data={data}");
                say("data folder", std::fs::write(Path::new(&data).join("kept.txt"), "x").is_ok());
                say("user's file", std::fs::read(&secret).is_ok());
                say("user's folder", std::fs::read_dir(Path::new(&secret).parent().unwrap()).is_ok());
                say(
                    "this pc",
                    TcpStream::connect_timeout(&format!("127.0.0.1:{port}").parse().unwrap(), Duration::from_secs(2))
                        .is_ok(),
                );
                say("pipe", std::fs::OpenOptions::new().read(true).write(true).open(pipe).is_ok());
                say("another program", std::process::Command::new("cmd").arg("/c exit").status().is_ok());
                say("variable", std::env::var_os("MOCHI_FENCE_SECRET").is_some());
                // SAFETY: plain calls; a null window or data only means that they were refused.
                unsafe {
                    let clipboard = OpenClipboard(None).is_ok() && GetClipboardData(13).is_ok();
                    say("clipboard", clipboard);
                    say("window title", GetWindowTextLengthW(GetForegroundWindow()) > 0);
                    say("screen", screen());
                    let station = [0x37f, 0x20000, 0x1, 0x2, 0x100, MAXIMUM_ALLOWED]
                        .iter()
                        .any(|&access| OpenWindowStationW(w!("WinSta0"), false, access).is_ok());
                    say("user's station", station);
                    let desktop = [0x1ff, 0x81, 0x1, 0x40, MAXIMUM_ALLOWED].iter().any(|&access| {
                        OpenDesktopW(w!("Default"), DESKTOP_CONTROL_FLAGS(0), false, access)
                            .is_ok_and(|desktop| SetThreadDesktop(desktop).is_ok() && screen())
                    });
                    say("user's desktop", desktop);
                }
            }
            "internet" => {
                // An address rather than a name, so that a refused look-up does not pass for a refused connection.
                let address = "1.1.1.1:443".to_socket_addrs().unwrap().next().unwrap();
                say("internet", TcpStream::connect_timeout(&address, Duration::from_secs(3)).is_ok());
            }
            "memory" => {
                let mut kept = Vec::new();
                for _ in 0..200 {
                    kept.push(vec![1u8; 1024 * 1024]);
                }
                say("200 MB", kept.len() == 200);
            }
            "shell" => {
                let target = HSTRING::from(given(2));
                let started = unsafe { ShellExecuteW(None, None, &target, None, None, SW_HIDE) };
                say("shell", started.0 as isize > 32);
                std::thread::sleep(Duration::from_secs(1));
            }
            "echo" => {
                let mut line = String::new();
                std::io::stdin().lock().read_line(&mut line).unwrap();
                println!("\n@echo={}", line.trim());
                eprintln!("a note");
            }
            _ => std::thread::sleep(Duration::from_secs(60)),
        }
    }

    /// Whether any pixel of the screen can be copied.
    fn screen() -> bool {
        // SAFETY: plain calls on objects made here, left to the end of the process.
        unsafe {
            let from = GetDC(None);
            let to = CreateCompatibleDC(Some(from));
            let bitmap = CreateCompatibleBitmap(from, 64, 64);
            SelectObject(to, bitmap.into());
            if BitBlt(to, 0, 0, 64, 64, Some(from), 0, 0, SRCCOPY).is_err() {
                return false;
            }
            (0..64).any(|at| {
                let colour = windows::Win32::Graphics::Gdi::GetPixel(to, at, at).0;
                colour != 0 && colour != u32::MAX
            })
        }
    }

    struct Yard {
        folder: PathBuf,
        name: String,
    }

    impl Yard {
        /// A Mod's folder with a copy of this test program in it.
        fn new(name: &str) -> Self {
            let folder = std::env::temp_dir().join(format!("mochi-fence-{name}-{}", std::process::id()));
            std::fs::create_dir_all(folder.join("mod")).unwrap();
            std::fs::copy(std::env::current_exe().unwrap(), folder.join("mod\\probe.exe")).unwrap();
            Self { folder, name: format!("MochiShell.Test.{name}.{}", std::process::id()) }
        }

        fn start(&self, internet: bool, memory_mb: u32, args: &[&str]) -> Fenced {
            let mut all: Vec<String> =
                ["fence::tests::probe", "--exact", "--nocapture", "--test-threads=1", "--", "probe-inside"]
                    .map(String::from)
                    .into();
            // Without the separator: the test harness reads further words as names of tests, of which there are none.
            all.retain(|arg| arg != "--");
            all.extend(args.iter().map(|arg| arg.to_string()));
            let folder = self.folder.join("mod");
            let launch = Launch {
                name: &self.name,
                title: "Mochi's own test",
                folder: &folder,
                program: &folder.join("probe.exe"),
                args: &all,
                memory_mb,
                internet,
            };
            let args = ["fence::tests::helper", "--exact"].map(String::from).into();
            start(&launch, &Helper { exe: std::env::current_exe().unwrap(), args }).unwrap()
        }

        /// What the program said, by `@name=`.
        fn run(&self, internet: bool, args: &[&str]) -> Vec<(String, String)> {
            let mut fenced = self.start(internet, 128, args);
            let mut out = String::new();
            fenced.stdout.take().unwrap().read_to_string(&mut out).unwrap();
            let said = out.lines().filter_map(|line| line.strip_prefix('@')?.split_once('='));
            said.map(|(name, value)| (name.to_string(), value.to_string())).collect()
        }
    }

    impl Drop for Yard {
        fn drop(&mut self) {
            let _ = forget(&self.name);
            let _ = std::fs::remove_dir_all(&self.folder);
        }
    }

    #[test]
    fn keeps_a_program_from_everything_of_the_users() {
        let yard = Yard::new("try");
        // Beside the Mod's folder, where only the user may read.
        std::fs::write(yard.folder.join("secret.txt"), "secret").unwrap();
        std::fs::write(yard.folder.join("mod\\own.txt"), "mine").unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port().to_string();
        let pipe = format!(r"\\.\pipe\mochi-fence-{}", std::process::id());
        let _server = crate::pipe::PipeServer::start_at(&pipe, |line| line).unwrap();
        let secret = yard.folder.join("secret.txt").display().to_string();
        let own = yard.folder.join("mod\\own.txt").display().to_string();
        let said = yard.run(false, &["try", &secret, &own, &port, &pipe]);
        let of = |name: &str| said.iter().find(|(n, _)| n == name).map(|(_, value)| value.as_str());
        assert_eq!((of("own file"), of("data folder")), (Some("true"), Some("true")), "{said:?}");
        for refused in [
            "user's file",
            "user's folder",
            "this pc",
            "pipe",
            "another program",
            "variable",
            "clipboard",
            "window title",
            "screen",
            "user's station",
            "user's desktop",
        ] {
            assert_eq!(of(refused), Some("false"), "{refused}: {said:?}");
        }
        assert!(of("data").unwrap().to_lowercase().contains(&yard.name.to_lowercase()), "{said:?}");
        assert_eq!(yard.run(false, &["internet"]), [("internet".to_string(), "false".to_string())]);
    }

    /// A program the shell starts for a Mod would be outside the fence.
    #[test]
    fn a_program_cannot_have_the_shell_start_another() {
        let yard = Yard::new("shell");
        let proof = yard.folder.join("proof.txt");
        let scheme = format!("mochi-fence-{}", std::process::id());
        let key = format!("HKCU\\Software\\Classes\\{scheme}");
        let reg =
            |args: &[&str]| assert!(std::process::Command::new("reg").args(args).output().unwrap().status.success());
        reg(&["add", &key, "/v", "URL Protocol", "/d", "", "/f"]);
        let line = format!("cmd /c echo x> \"{}\"", proof.display());
        reg(&["add", &format!("{key}\\shell\\open\\command"), "/ve", "/d", &line, "/f"]);
        let said = yard.run(false, &["shell", &format!("{scheme}:x")]);
        let outside = proof.exists();
        reg(&["delete", &key, "/f"]);
        assert!(!outside, "{said:?}");
        assert_eq!(said, [("shell".to_string(), "false".to_string())]);
    }

    #[test]
    fn holds_a_program_to_its_memory_and_says_so() {
        let yard = Yard::new("memory");
        let mut fenced = yard.start(false, 64, &["memory"]);
        let mut out = String::new();
        fenced.stdout.take().unwrap().read_to_string(&mut out).unwrap();
        assert!(!out.contains("@200 MB"), "{out}");
        assert_ne!(fenced.ended(Duration::from_secs(10)), Some(0));
        assert!(fenced.wanted_more_memory());
    }

    #[test]
    fn talks_and_ends_when_told_or_dropped() {
        let yard = Yard::new("talk");
        let mut fenced = yard.start(false, 64, &["echo"]);
        fenced.stdin.take().unwrap().write_all("héllo\n".as_bytes()).unwrap();
        let (mut out, mut notes) = (String::new(), String::new());
        fenced.stdout.take().unwrap().read_to_string(&mut out).unwrap();
        fenced.stderr.take().unwrap().read_to_string(&mut notes).unwrap();
        assert!(out.contains("@echo=héllo") && notes.contains("a note"), "{out} {notes}");
        assert_eq!(fenced.ended(Duration::from_secs(10)), Some(0));
        assert!(!fenced.wanted_more_memory());

        // Several share the station.
        let (first, second) = (yard.start(false, 64, &["wait"]), yard.start(false, 64, &["wait"]));
        assert_eq!((first.ended(Duration::from_millis(300)), second.ended(Duration::ZERO)), (None, None));
        first.end();
        assert_eq!(first.ended(Duration::from_secs(10)), Some(1));
        let (pid, started) = (second.pid, crate::process::start_time(second.pid).unwrap());
        assert!(crate::process::is_running(pid, started));
        drop(second);
        let gone = (0..50).any(|_| {
            std::thread::sleep(Duration::from_millis(100));
            !crate::process::is_running(pid, started)
        });
        assert!(gone);
    }

    #[test]
    fn quotes_arguments_as_programs_read_them() {
        let line = |args: &[&str]| {
            command_line(Path::new(r"C:\a b\x.exe"), &args.iter().map(|a| a.to_string()).collect::<Vec<_>>())
        };
        assert_eq!(line(&["main.js", "a b", ""]), r#""C:\a b\x.exe" main.js "a b" """#);
        assert_eq!(line(&[r#"say "hi""#, r"C:\a b\"]), r#""C:\a b\x.exe" "say \"hi\"" "C:\a b\\""#);
        assert_eq!(line(&[r#"a\"b"#]), r#""C:\a b\x.exe" "a\\\"b""#);
        assert!(text("a\0b".into()).is_err());
    }
}
