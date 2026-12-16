//! The local command pipe: `mochi run` sends a command line to the running shell.
//!
//! One request line and one reply line per connection, on a pipe named after the Windows session so each signed-in
//! user's shell has its own. Remote clients are refused.

use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{
    ERROR_ACCESS_DENIED, ERROR_FILE_NOT_FOUND, ERROR_IO_PENDING, ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED, GENERIC_READ,
    GENERIC_WRITE, HANDLE, WAIT_EVENT, WAIT_OBJECT_0, WIN32_ERROR,
};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, FILE_SHARE_MODE, OPEN_EXISTING,
    PIPE_ACCESS_DUPLEX, ReadFile, WriteFile,
};
use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS,
    PIPE_TYPE_BYTE, PIPE_WAIT, WaitNamedPipeW,
};
use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows::Win32::System::Threading::{
    CreateEventW, GetCurrentProcessId, INFINITE, ResetEvent, SetEvent, WaitForMultipleObjects, WaitForSingleObject,
};
use windows::core::HSTRING;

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

/// Sends `line` to the server of pipe `name` and returns its reply line, giving up after `timeout`.
pub fn send_to(name: &str, line: &str, timeout: Duration) -> Result<String, String> {
    let deadline = Instant::now() + timeout;
    let left = || deadline.saturating_duration_since(Instant::now()).as_millis().min(u128::from(INFINITE - 1)) as u32;
    let wide = HSTRING::from(name);
    let pipe = loop {
        let access = (GENERIC_READ | GENERIC_WRITE).0;
        let opened =
            unsafe { CreateFileW(&wide, access, FILE_SHARE_MODE(0), None, OPEN_EXISTING, FILE_FLAG_OVERLAPPED, None) };
        match opened {
            // SAFETY: CreateFileW succeeded, so the handle is open and owned by nobody else.
            Ok(handle) => break unsafe { OwnedHandle::from_raw_handle(handle.0) },
            Err(e) if e.code() == ERROR_FILE_NOT_FOUND.to_hresult() => return Err("Mochi is not running".into()),
            // Busy with another client: wait for it to finish.
            Err(e) if e.code() == ERROR_PIPE_BUSY.to_hresult() => {
                if left() == 0 || !unsafe { WaitNamedPipeW(&wide, left().max(1)) }.as_bool() {
                    return Err("Mochi did not answer in time".into());
                }
            }
            Err(e) => return Err(format!("cannot reach Mochi: {}", e.message())),
        }
    };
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

fn create_first_instance(name: &str) -> crate::Result<OwnedHandle> {
    let handle = unsafe {
        CreateNamedPipeW(
            &HSTRING::from(name),
            PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED | FILE_FLAG_FIRST_PIPE_INSTANCE,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            1,
            4096,
            4096,
            0,
            None,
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
