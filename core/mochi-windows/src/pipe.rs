//! The local command pipe: `mochi run` sends a command line to the running shell.
//!
//! One request line and one reply line per connection, on a pipe named after the Windows session so each signed-in
//! user's shell has its own. Remote clients are refused, and so is every account but the one Mochi runs as; a shell
//! running as administrator also refuses programs that are not, or they could act through it. The client in turn
//! talks only to a pipe of its own account's (or an administrator's), so nobody else can pose as the shell.

use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{
    ERROR_ACCESS_DENIED, ERROR_FILE_NOT_FOUND, ERROR_IO_PENDING, ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED, GENERIC_READ,
    GENERIC_WRITE, HANDLE, HLOCAL, LocalFree, WAIT_EVENT, WAIT_OBJECT_0, WIN32_ERROR,
};
use windows::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, GetSecurityInfo, SDDL_REVISION_1,
    SE_KERNEL_OBJECT,
};
use windows::Win32::Security::{
    GetTokenInformation, OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID, SECURITY_ATTRIBUTES, TOKEN_QUERY,
    TOKEN_USER, TokenUser,
};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, FILE_SHARE_MODE, OPEN_EXISTING,
    PIPE_ACCESS_DUPLEX, ReadFile, SECURITY_IDENTIFICATION, SECURITY_SQOS_PRESENT, WriteFile,
};
use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS,
    PIPE_TYPE_BYTE, PIPE_WAIT, WaitNamedPipeW,
};
use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows::Win32::System::Threading::{
    CreateEventW, GetCurrentProcess, GetCurrentProcessId, INFINITE, OpenProcessToken, ResetEvent, SetEvent,
    WaitForMultipleObjects, WaitForSingleObject,
};
use windows::core::{HSTRING, PWSTR};

use crate::elevation::{self, Integrity};

/// The Administrators group.
const ADMINISTRATORS: &str = "S-1-5-32-544";

/// Longest request or reply line, in bytes.
const MAX_LINE: usize = 64 * 1024;
/// How long the server waits for a connected client to send its line, and to hang up after the reply.
const CLIENT_TIMEOUT_MS: u32 = 2000;

/// The pipe of this Windows session, e.g. `\\.\pipe\MochiShell-1`.
pub fn name() -> String {
    let mut session = 0;
    // Fails only for a process id that does not exist; this one does.
    let _ = unsafe { ProcessIdToSessionId(GetCurrentProcessId(), &mut session) };
    format!(r"\\.\pipe\MochiShell-{session}")
}

/// Answers clients on a thread of its own, one at a time. Dropping it stops the thread and frees the pipe name.
pub struct PipeServer {
    stop: Arc<OwnedHandle>,
    thread: Option<JoinHandle<()>>,
}

impl PipeServer {
    /// Serves this session's pipe. Fails when another shell in this session already serves it.
    pub fn start(on_line: impl Fn(String) -> String + Send + 'static) -> crate::Result<Self> {
        Self::start_at(&name(), on_line)
    }

    /// Serves the pipe `name`. `on_line` gets each request line, without its line ending, on the server thread and
    /// returns the reply line.
    pub fn start_at(name: &str, on_line: impl Fn(String) -> String + Send + 'static) -> crate::Result<Self> {
        let pipe = create_first_instance(name)?;
        let stop = Arc::new(event()?);
        let io = event()?;
        let thread_stop = stop.clone();
        let thread = std::thread::Builder::new()
            .name("mochi-pipe".into())
            .spawn(move || serve(&pipe, &io, &thread_stop, &on_line))
            .map_err(|e| crate::Error::new(windows::Win32::Foundation::E_FAIL, e.to_string()))?;
        Ok(Self { stop, thread: Some(thread) })
    }
}

impl Drop for PipeServer {
    fn drop(&mut self) {
        let _ = unsafe { SetEvent(raw(&self.stop)) };
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Sends `line` to the shell of this session and returns its reply.
pub fn send(line: &str, timeout: Duration) -> Result<String, String> {
    send_to(&name(), line, timeout)
}

/// What `send` and `send_to` say when nobody serves the pipe.
pub const NOT_RUNNING: &str = "Mochi is not running";

/// Sends `line` to the server of pipe `name` and returns its reply line, giving up after `timeout`.
pub fn send_to(name: &str, line: &str, timeout: Duration) -> Result<String, String> {
    let deadline = Instant::now() + timeout;
    let left = || deadline.saturating_duration_since(Instant::now()).as_millis().min(u128::from(INFINITE - 1)) as u32;
    let wide = HSTRING::from(name);
    let pipe = loop {
        let access = (GENERIC_READ | GENERIC_WRITE).0;
        // The server may learn who asks, but never act as them.
        let flags = FILE_FLAG_OVERLAPPED | SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION;
        let opened = unsafe { CreateFileW(&wide, access, FILE_SHARE_MODE(0), None, OPEN_EXISTING, flags, None) };
        match opened {
            // SAFETY: CreateFileW succeeded, so the handle is open and owned by nobody else.
            Ok(handle) => break unsafe { OwnedHandle::from_raw_handle(handle.0) },
            Err(e) if e.code() == ERROR_FILE_NOT_FOUND.to_hresult() => return Err(NOT_RUNNING.into()),
            // Busy with another client: wait for it to finish.
            Err(e) if e.code() == ERROR_PIPE_BUSY.to_hresult() => {
                if left() == 0 || !unsafe { WaitNamedPipeW(&wide, left().max(1)) }.as_bool() {
                    return Err("Mochi did not answer in time".into());
                }
            }
            Err(e) if e.code() == ERROR_ACCESS_DENIED.to_hresult() => {
                return Err(
                    "Mochi refuses this program: it runs as another user, or Mochi runs as administrator".into()
                );
            }
            Err(e) => return Err(format!("cannot reach Mochi: {}", e.message())),
        }
    };
    let owner = owner(&pipe).map_err(|e| e.message())?;
    // An older shell running as administrator left its pipe to the Administrators group.
    if owner != ADMINISTRATORS && owner != user_sid().map_err(|e| e.message())? {
        return Err("another user's program answers in Mochi's place".into());
    }
    let io = event().map_err(|e| e.message())?;
    let mut request = clean(line).into_bytes();
    request.push(b'\n');
    let mut written = 0;
    while written < request.len() {
        let chunk = &request[written..];
        let sent =
            overlapped(&pipe, &io, None, left(), |o| unsafe { WriteFile(raw(&pipe), Some(chunk), None, Some(o)) });
        match sent {
            Io::Done(n) if n > 0 => written += n as usize,
            Io::TimedOut => return Err("Mochi did not answer in time".into()),
            _ => return Err("Mochi closed the connection".into()),
        }
    }
    match read_line(&pipe, &io, None, left) {
        Ok(Some(reply)) => Ok(reply),
        Ok(None) => Err("Mochi closed the connection without answering".into()),
        Err(Io::TimedOut) => Err("Mochi did not answer in time".into()),
        Err(_) => Err("Mochi closed the connection without answering".into()),
    }
}

/// A line without line breaks, so it travels as one line.
fn clean(line: &str) -> String {
    line.replace(['\r', '\n'], " ")
}

fn raw(handle: &OwnedHandle) -> HANDLE {
    HANDLE(handle.as_raw_handle())
}

/// A manual-reset event, not set.
pub(crate) fn event() -> crate::Result<OwnedHandle> {
    let handle = unsafe { CreateEventW(None, true, false, None)? };
    // SAFETY: CreateEventW succeeded, so the handle is open and owned by nobody else.
    Ok(unsafe { OwnedHandle::from_raw_handle(handle.0) })
}

/// The account this process runs as, as `S-1-5-21-…`.
pub(crate) fn user_sid() -> crate::Result<String> {
    let mut token = HANDLE::default();
    unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token)? };
    // SAFETY: OpenProcessToken succeeded, so the handle is open and owned by nobody else.
    let token = unsafe { OwnedHandle::from_raw_handle(token.0) };
    // A TOKEN_USER and the longest SID (68 bytes) fit.
    let mut user = [0u64; 16];
    let mut length = 0;
    let size = size_of_val(&user) as u32;
    unsafe { GetTokenInformation(raw(&token), TokenUser, Some(user.as_mut_ptr().cast()), size, &mut length)? };
    // SAFETY: TokenUser fills the buffer with a TOKEN_USER and the SID it points to.
    sid_text(unsafe { (*user.as_ptr().cast::<TOKEN_USER>()).User.Sid })
}

/// The account that owns the pipe behind `handle`.
fn owner(handle: &OwnedHandle) -> crate::Result<String> {
    let mut sid = PSID::default();
    let mut descriptor = PSECURITY_DESCRIPTOR::default();
    let what = OWNER_SECURITY_INFORMATION;
    unsafe {
        GetSecurityInfo(raw(handle), SE_KERNEL_OBJECT, what, Some(&mut sid), None, None, None, Some(&mut descriptor))
    }
    .ok()?;
    let _descriptor = Local(descriptor.0);
    sid_text(sid)
}

pub(crate) fn sid_text(sid: PSID) -> crate::Result<String> {
    let mut text = PWSTR::null();
    unsafe { ConvertSidToStringSidW(sid, &mut text)? };
    let _text = Local(text.0.cast());
    // SAFETY: ConvertSidToStringSidW succeeded, so `text` is a string that ends with a null.
    Ok(String::from_utf16_lossy(unsafe { text.as_wide() }))
}

/// Memory Windows allocated with LocalAlloc, freed on drop.
pub(crate) struct Local(pub(crate) *mut std::ffi::c_void);

impl Drop for Local {
    fn drop(&mut self) {
        let _ = unsafe { LocalFree(Some(HLOCAL(self.0))) };
    }
}

/// Who may use the pipe, in Windows' notation: only `user`, who also owns it. A pipe of a more trusted process than
/// usual also carries its integrity label, which keeps out the same user's less trusted programs.
fn access(user: &str, integrity: Integrity) -> String {
    let label = match integrity {
        i if i >= Integrity::SYSTEM => "S:(ML;;NRNWNX;;;SI)",
        i if i >= Integrity::HIGH => "S:(ML;;NRNWNX;;;HI)",
        _ => "",
    };
    format!("O:{user}D:P(A;;GA;;;{user}){label}")
}

fn create_first_instance(name: &str) -> crate::Result<OwnedHandle> {
    let mut descriptor = PSECURITY_DESCRIPTOR::default();
    let allowed = HSTRING::from(access(&user_sid()?, elevation::current()?.integrity));
    unsafe { ConvertStringSecurityDescriptorToSecurityDescriptorW(&allowed, SDDL_REVISION_1, &mut descriptor, None)? };
    let _descriptor = Local(descriptor.0);
    let security = SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: descriptor.0,
        bInheritHandle: false.into(),
    };
    let handle = unsafe {
        CreateNamedPipeW(
            &HSTRING::from(name),
            PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED | FILE_FLAG_FIRST_PIPE_INSTANCE,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            1,
            4096,
            4096,
            0,
            Some(&security),
        )
    };
    if handle.is_invalid() {
        let error = crate::Error::from_thread();
        let taken = [ERROR_ACCESS_DENIED, ERROR_PIPE_BUSY].iter().any(|e| e.to_hresult() == error.code());
        return Err(if taken {
            crate::Error::new(error.code(), format!("another Mochi is already running in this session ({name})"))
        } else {
            error
        });
    }
    // SAFETY: CreateNamedPipeW succeeded, so the handle is open and owned by nobody else.
    Ok(unsafe { OwnedHandle::from_raw_handle(handle.0) })
}

/// The server loop: wait for a client, answer it, hang up, until `stop` is set.
fn serve(pipe: &OwnedHandle, io: &OwnedHandle, stop: &OwnedHandle, on_line: &dyn Fn(String) -> String) {
    loop {
        match overlapped(pipe, io, Some(stop), INFINITE, |o| unsafe { ConnectNamedPipe(raw(pipe), Some(o)) }) {
            Io::Done(_) => answer(pipe, io, stop, on_line),
            Io::Failed(e) if e == ERROR_PIPE_CONNECTED => answer(pipe, io, stop, on_line),
            Io::Stopped => return,
            // The client gave up between connecting and being accepted; clear the instance and listen again.
            Io::Failed(_) | Io::TimedOut => {}
        }
        let _ = unsafe { DisconnectNamedPipe(raw(pipe)) };
        if unsafe { WaitForSingleObject(raw(stop), 0) } == WAIT_OBJECT_0 {
            return;
        }
    }
}

fn answer(pipe: &OwnedHandle, io: &OwnedHandle, stop: &OwnedHandle, on_line: &dyn Fn(String) -> String) {
    let Ok(Some(line)) = read_line(pipe, io, Some(stop), || CLIENT_TIMEOUT_MS) else { return };
    let mut reply = clean(&on_line(line)).into_bytes();
    reply.truncate(MAX_LINE - 1);
    reply.push(b'\n');
    let mut written = 0;
    while written < reply.len() {
        let chunk = &reply[written..];
        let sent = overlapped(pipe, io, Some(stop), CLIENT_TIMEOUT_MS, |o| unsafe {
            WriteFile(raw(pipe), Some(chunk), None, Some(o))
        });
        match sent {
            Io::Done(n) if n > 0 => written += n as usize,
            _ => return,
        }
    }
    // Disconnecting throws away whatever the client has not read yet, so wait for it to hang up first.
    let mut rest = [0u8; 64];
    while let Io::Done(n) = overlapped(pipe, io, Some(stop), CLIENT_TIMEOUT_MS, |o| unsafe {
        ReadFile(raw(pipe), Some(&mut rest), None, Some(o))
    }) && n > 0
    {}
}

/// Reads up to the first line break; None when the other side hangs up before sending anything.
fn read_line(
    pipe: &OwnedHandle,
    io: &OwnedHandle,
    stop: Option<&OwnedHandle>,
    timeout_ms: impl Fn() -> u32,
) -> Result<Option<String>, Io> {
    let mut line = Vec::new();
    let mut chunk = [0u8; 512];
    loop {
        let read = overlapped(pipe, io, stop, timeout_ms(), |o| unsafe {
            ReadFile(raw(pipe), Some(&mut chunk), None, Some(o))
        });
        match read {
            Io::Done(n) if n > 0 => {
                let chunk = &chunk[..n as usize];
                if let Some(end) = chunk.iter().position(|&b| b == b'\n') {
                    line.extend_from_slice(&chunk[..end]);
                    break;
                }
                line.extend_from_slice(chunk);
                if line.len() >= MAX_LINE {
                    break;
                }
            }
            // A hang-up ends the line too.
            Io::Done(_) | Io::Failed(_) if !line.is_empty() => break,
            Io::Done(_) | Io::Failed(_) => return Ok(None),
            other => return Err(other),
        }
    }
    if line.last() == Some(&b'\r') {
        line.pop();
    }
    Ok(Some(String::from_utf8_lossy(&line).into_owned()))
}

/// How one overlapped operation ended.
#[derive(Debug)]
enum Io {
    Done(u32),
    Failed(WIN32_ERROR),
    Stopped,
    TimedOut,
}

/// Starts an overlapped operation on `handle` with `start` and waits for it to finish, for `timeout_ms` or until
/// `stop` is set; an unfinished operation is cancelled and waited for, so its buffers are free again on return.
fn overlapped(
    handle: &OwnedHandle,
    io: &OwnedHandle,
    stop: Option<&OwnedHandle>,
    timeout_ms: u32,
    start: impl FnOnce(*mut OVERLAPPED) -> crate::Result<()>,
) -> Io {
    let mut o = OVERLAPPED { hEvent: raw(io), ..Default::default() };
    let _ = unsafe { ResetEvent(raw(io)) };
    if let Err(e) = start(&mut o)
        && e.code() != ERROR_IO_PENDING.to_hresult()
    {
        return Io::Failed(WIN32_ERROR::from_error(&e).unwrap_or(WIN32_ERROR(u32::MAX)));
    }
    let all = [raw(io), stop.map_or(raw(io), raw)];
    let handles = if stop.is_some() { &all[..] } else { &all[..1] };
    let woke = unsafe { WaitForMultipleObjects(handles, false, timeout_ms) };
    let mut bytes = 0;
    if woke == WAIT_OBJECT_0 {
        return match unsafe { GetOverlappedResult(raw(handle), &o, &mut bytes, false) } {
            Ok(()) => Io::Done(bytes),
            Err(e) => Io::Failed(WIN32_ERROR::from_error(&e).unwrap_or(WIN32_ERROR(u32::MAX))),
        };
    }
    let _ = unsafe { CancelIoEx(raw(handle), Some(&o)) };
    let _ = unsafe { GetOverlappedResult(raw(handle), &o, &mut bytes, true) };
    if woke == WAIT_EVENT(WAIT_OBJECT_0.0 + 1) { Io::Stopped } else { Io::TimedOut }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unique_name(tag: &str) -> String {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        format!(r"\\.\pipe\MochiTest-{tag}-{}-{nanos}", std::process::id())
    }

    /// The pipe's owner, access list and label as Windows holds them.
    fn held(pipe: &OwnedHandle) -> String {
        use windows::Win32::Security::Authorization::ConvertSecurityDescriptorToStringSecurityDescriptorW;
        use windows::Win32::Security::{DACL_SECURITY_INFORMATION, LABEL_SECURITY_INFORMATION};
        let what = OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION | LABEL_SECURITY_INFORMATION;
        let mut descriptor = PSECURITY_DESCRIPTOR::default();
        unsafe {
            GetSecurityInfo(raw(pipe), SE_KERNEL_OBJECT, what, None, None, None, None, Some(&mut descriptor))
                .ok()
                .unwrap();
        }
        let _descriptor = Local(descriptor.0);
        let mut text = PWSTR::null();
        unsafe {
            ConvertSecurityDescriptorToStringSecurityDescriptorW(descriptor, SDDL_REVISION_1, what, &mut text, None)
                .unwrap();
        }
        let _text = Local(text.0.cast());
        // SAFETY: the conversion succeeded, so `text` is a string that ends with a null.
        String::from_utf16_lossy(unsafe { text.as_wide() })
    }

    #[test]
    fn only_this_user_may_use_the_pipe() {
        let pipe = create_first_instance(&unique_name("access")).unwrap();
        let user = user_sid().unwrap();
        assert_eq!(owner(&pipe).unwrap(), user);
        let held = held(&pipe);
        // One entry in the list, and it is the user's. FA is what GA becomes on a pipe.
        assert_eq!(held.matches("(A;").count(), 1, "{held}");
        assert!(held.contains("D:P(A;;FA;;;"), "{held}");
        let elevated = elevation::current().unwrap().integrity >= Integrity::HIGH;
        assert_eq!(held.contains("(ML;"), elevated, "{held}");
        assert!(access(&user, Integrity::HIGH).ends_with("S:(ML;;NRNWNX;;;HI)"));
    }

    #[test]
    fn names_the_session_pipe() {
        assert!(name().starts_with(r"\\.\pipe\MochiShell-"));
    }

    #[test]
    fn round_trips_lines() {
        let name = unique_name("echo");
        let server = PipeServer::start_at(&name, |line| format!("got {line}")).unwrap();
        let timeout = Duration::from_secs(5);
        assert_eq!(send_to(&name, "run power.lock", timeout).unwrap(), "got run power.lock");
        assert_eq!(send_to(&name, "two\nlines", timeout).unwrap(), "got two lines");
        assert!(PipeServer::start_at(&name, |line| line).is_err(), "a second server must not start");
        drop(server);
        assert_eq!(send_to(&name, "anyone?", timeout).unwrap_err(), "Mochi is not running");
    }
}
