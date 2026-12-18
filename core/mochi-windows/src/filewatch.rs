//! Watching one file, or a folder and everything below it, for changes on a thread of its own.

use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::Path;
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{E_FAIL, E_INVALIDARG, HANDLE, WAIT_EVENT, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OVERLAPPED, FILE_LIST_DIRECTORY, FILE_NOTIFY_CHANGE_DIR_NAME,
    FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE, FILE_NOTIFY_CHANGE_SIZE, FILE_SHARE_DELETE,
    FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING, ReadDirectoryChangesW,
};
use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows::Win32::System::Threading::{INFINITE, ResetEvent, SetEvent, WaitForMultipleObjects};
use windows::core::HSTRING;

use crate::pipe::event;

/// Editors often write a file several times in a row when saving; changes this close together count as one.
const SETTLE: Duration = Duration::from_millis(150);

/// Calls back after the file (or anything in the folder) is created, written, renamed or deleted. Dropping it stops
/// the watch and its thread.
pub struct FileWatch {
    stop: Arc<OwnedHandle>,
    thread: Option<JoinHandle<()>>,
}

impl FileWatch {
    /// Watches `path`, which need not exist yet; its folder must. `on_change` runs on the watch thread, once things
    /// have been quiet for 150 ms after a change.
    pub fn start(path: &Path, on_change: impl Fn() + Send + 'static) -> crate::Result<Self> {
        let file = path.file_name().ok_or_else(|| crate::Error::new(E_INVALIDARG, "not a file path"))?;
        let file = file.to_string_lossy().to_lowercase();
        let folder = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
        Self::begin(folder, Some(file), on_change)
    }

    /// Watches everything in `folder` and the folders below it: files and folders created, written, renamed or
    /// deleted. `on_change` runs on the watch thread, once things have been quiet for 150 ms after a change.
    pub fn folder(folder: &Path, on_change: impl Fn() + Send + 'static) -> crate::Result<Self> {
        Self::begin(folder, None, on_change)
    }

    /// Watches `folder` for changes to the file named `only` (in lower case) in it, or to anything in or below it.
    fn begin(folder: &Path, only: Option<String>, on_change: impl Fn() + Send + 'static) -> crate::Result<Self> {
        let opened = unsafe {
            CreateFileW(
                &HSTRING::from(folder),
                FILE_LIST_DIRECTORY.0,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                None,
                OPEN_EXISTING,
                FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OVERLAPPED,
                None,
            )?
        };
        // SAFETY: CreateFileW succeeded, so the handle is open and owned by nobody else.
        let folder = unsafe { OwnedHandle::from_raw_handle(opened.0) };
        let stop = Arc::new(event()?);
        let io = event()?;
        let thread_stop = stop.clone();
        let (armed_tx, armed) = std::sync::mpsc::sync_channel(1);
        let thread = std::thread::Builder::new()
            .name("mochi-filewatch".into())
            .spawn(move || watch(&folder, &io, &thread_stop, only.as_deref(), &on_change, armed_tx))
            .map_err(|e| crate::Error::new(E_FAIL, e.to_string()))?;
        // Changes are recorded only once the first read is queued; return after that, so none made after `start`
        // returns can be missed.
        let _ = armed.recv();
        Ok(Self { stop, thread: Some(thread) })
    }
}

impl Drop for FileWatch {
    fn drop(&mut self) {
        let _ = unsafe { SetEvent(raw(&self.stop)) };
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn raw(handle: &OwnedHandle) -> HANDLE {
    HANDLE(handle.as_raw_handle())
}

/// Reads the folder's changes until `stop` is set; a read stays queued while a change settles. With `only`, changes
/// to that file count; without, any change in the folder or below it does.
fn watch(
    folder: &OwnedHandle,
    io: &OwnedHandle,
    stop: &OwnedHandle,
    only: Option<&str>,
    on_change: &dyn Fn(),
    armed: std::sync::mpsc::SyncSender<()>,
) {
    // FILE_NOTIFY_INFORMATION records need 4-byte alignment.
    let mut buffer = vec![0u32; 4096];
    let size = (buffer.len() * 4) as u32;
    let mut filter = FILE_NOTIFY_CHANGE_LAST_WRITE | FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_SIZE;
    if only.is_none() {
        filter |= FILE_NOTIFY_CHANGE_DIR_NAME;
    }
    let mut settle_at: Option<Instant> = None;
    loop {
        let mut o = OVERLAPPED { hEvent: raw(io), ..Default::default() };
        let _ = unsafe { ResetEvent(raw(io)) };
        let queued = unsafe {
            ReadDirectoryChangesW(
                raw(folder),
                buffer.as_mut_ptr().cast(),
                size,
                only.is_none(),
                filter,
                None,
                Some(&mut o),
                None,
            )
        };
        if queued.is_err() {
            // The folder is gone or cannot be read any more; nothing further will arrive.
            return;
        }
        let _ = armed.try_send(());
        loop {
            let timeout = settle_at.map_or(INFINITE, |at| {
                at.saturating_duration_since(Instant::now()).as_millis().min(u128::from(INFINITE - 1)) as u32
            });
            let woke = unsafe { WaitForMultipleObjects(&[raw(io), raw(stop)], false, timeout) };
            if woke == WAIT_OBJECT_0 {
                let mut bytes = 0;
                if unsafe { GetOverlappedResult(raw(folder), &o, &mut bytes, false) }.is_err() {
                    return;
                }
                // SAFETY: the read has finished, so Windows has stopped writing to the buffer.
                let records = unsafe { std::slice::from_raw_parts(buffer.as_ptr().cast::<u8>(), bytes as usize) };
                // No records means more changes than the buffer holds; any of them may be the file.
                if only.is_none_or(|file| bytes == 0 || names(records).any(|name| name.to_lowercase() == file)) {
                    settle_at = Some(Instant::now() + SETTLE);
                }
                break;
            } else if woke == WAIT_TIMEOUT {
                settle_at = None;
                on_change();
            } else {
                // Stopped, or the wait failed: cancel the queued read and wait until Windows lets go of the buffer.
                let _ = unsafe { CancelIoEx(raw(folder), Some(&o)) };
                let mut bytes = 0;
                let _ = unsafe { GetOverlappedResult(raw(folder), &o, &mut bytes, true) };
                debug_assert!(woke == WAIT_EVENT(WAIT_OBJECT_0.0 + 1));
                return;
            }
        }
    }
}

/// The file names in a buffer of FILE_NOTIFY_INFORMATION records.
fn names(records: &[u8]) -> impl Iterator<Item = String> + '_ {
    let word = |at: usize| records.get(at..at + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize);
    let mut at = Some(0);
    std::iter::from_fn(move || {
        let start = at?;
        let next = word(start)?;
        let length = word(start + 8)?;
        let name = records.get(start + 12..start + 12 + length)?;
        at = (next != 0).then_some(start + next);
        let units: Vec<u16> = name.as_chunks::<2>().0.iter().map(|&pair| u16::from_le_bytes(pair)).collect();
        Some(String::from_utf16_lossy(&units))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    fn record(name: &str, last: bool) -> Vec<u8> {
        let units: Vec<u16> = name.encode_utf16().collect();
        let length = units.len() * 2;
        let size = (12 + length).next_multiple_of(4);
        let mut bytes = Vec::with_capacity(size);
        bytes.extend_from_slice(&(if last { 0 } else { size as u32 }).to_le_bytes());
        bytes.extend_from_slice(&3u32.to_le_bytes());
        bytes.extend_from_slice(&(length as u32).to_le_bytes());
        bytes.extend(units.iter().flat_map(|u| u.to_le_bytes()));
        bytes.resize(size, 0);
        bytes
    }

    #[test]
    fn reads_change_records() {
        let mut records = record("mochi.toml", false);
        records.extend(record("Ünïcode.txt", true));
        assert_eq!(names(&records).collect::<Vec<_>>(), ["mochi.toml", "Ünïcode.txt"]);
        assert_eq!(names(&[]).count(), 0);
    }

    #[test]
    fn sees_writes_to_its_file_only() {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let folder = std::env::temp_dir().join(format!("mochi-filewatch-{}-{nanos}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let (tx, rx) = mpsc::channel();
        let watch = FileWatch::start(&folder.join("Watched.toml"), move || tx.send(()).unwrap()).unwrap();
        std::fs::write(folder.join("other.txt"), "x").unwrap();
        assert!(rx.recv_timeout(Duration::from_millis(500)).is_err(), "another file must not count");
        std::fs::write(folder.join("watched.TOML"), "a = 1").unwrap();
        std::fs::write(folder.join("watched.toml"), "a = 2").unwrap();
        assert!(rx.recv_timeout(Duration::from_secs(5)).is_ok(), "the write must be seen");
        assert!(rx.recv_timeout(Duration::from_millis(400)).is_err(), "writes close together count once");
        drop(watch);
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn sees_changes_anywhere_below_a_folder() {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let folder = std::env::temp_dir().join(format!("mochi-folderwatch-{}-{nanos}", std::process::id()));
        std::fs::create_dir_all(folder.join(r"Deep\Deeper")).unwrap();
        let (tx, rx) = mpsc::channel();
        let watch = FileWatch::folder(&folder, move || tx.send(()).unwrap()).unwrap();
        std::fs::write(folder.join(r"Deep\Deeper\App.lnk"), "x").unwrap();
        assert!(rx.recv_timeout(Duration::from_secs(5)).is_ok(), "a new file deep down must be seen");
        assert!(rx.recv_timeout(Duration::from_millis(400)).is_err(), "one change counts once");
        std::fs::remove_dir_all(folder.join("Deep")).unwrap();
        assert!(rx.recv_timeout(Duration::from_secs(5)).is_ok(), "a removed folder must be seen");
        drop(watch);
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
