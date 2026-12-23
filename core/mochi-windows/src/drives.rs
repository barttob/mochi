//! The PC's own drives: how full they are, and how much is read and written.

use std::time::{Duration, Instant};

use mochi_core::events::DriveStats;
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE, GetDiskFreeSpaceExW, GetDriveTypeW,
    GetLogicalDrives, OPEN_EXISTING,
};
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::System::Ioctl::{DISK_PERFORMANCE, IOCTL_DISK_PERFORMANCE};
use windows::Win32::System::WindowsProgramming::DRIVE_FIXED;
use windows::core::HSTRING;

/// How often the drives and their free space are looked at; what is read and written, at every sample.
const LOOK_AGAIN: Duration = Duration::from_secs(20);

#[derive(Default)]
pub(crate) struct Drives {
    looked: Option<Instant>,
    /// The one with Windows on it first.
    drives: Vec<DriveStats>,
}

impl Drives {
    /// Every built-in drive, and the bytes read and written on all of them since they were connected.
    pub(crate) fn sample(&mut self) -> (Vec<DriveStats>, (u64, u64)) {
        if self.looked.is_none_or(|at| at.elapsed() >= LOOK_AGAIN) {
            self.looked = Some(Instant::now());
            self.drives = find();
        }
        let mut transferred = (0u64, 0u64);
        for drive in &self.drives {
            if let Some((read, written)) = transfers(&drive.name) {
                transferred.0 = transferred.0.wrapping_add(read);
                transferred.1 = transferred.1.wrapping_add(written);
            }
        }
        (self.drives.clone(), transferred)
    }
}

fn find() -> Vec<DriveStats> {
    let letters = unsafe { GetLogicalDrives() };
    let mut drives: Vec<DriveStats> = (0..26u8)
        .filter(|letter| letters & (1 << letter) != 0)
        .filter_map(|letter| {
            let name = format!("{}:", char::from(b'A' + letter));
            let root = HSTRING::from(format!("{name}\\"));
            if unsafe { GetDriveTypeW(&root) } != DRIVE_FIXED {
                return None;
            }
            let (mut total, mut free) = (0u64, 0u64);
            unsafe { GetDiskFreeSpaceExW(&root, None, Some(&mut total), Some(&mut free)) }.ok()?;
            (total > 0).then(|| DriveStats { name, used: total.saturating_sub(free), total })
        })
        .collect();
    let windows = std::env::var("SystemDrive").unwrap_or_default();
    drives.sort_by_key(|drive| !drive.name.eq_ignore_ascii_case(&windows));
    drives
}

/// The bytes read and written on a drive so far. Asking wakes no sleeping disk and needs no access to its files.
fn transfers(name: &str) -> Option<(u64, u64)> {
    let path = HSTRING::from(format!("\\\\.\\{name}"));
    let share = FILE_SHARE_READ | FILE_SHARE_WRITE;
    let drive: HANDLE =
        unsafe { CreateFileW(&path, 0, share, None, OPEN_EXISTING, FILE_FLAGS_AND_ATTRIBUTES(0), None) }.ok()?;
    let mut data = DISK_PERFORMANCE::default();
    let mut written = 0;
    let answer = unsafe {
        DeviceIoControl(
            drive,
            IOCTL_DISK_PERFORMANCE,
            None,
            0,
            Some((&raw mut data).cast()),
            size_of::<DISK_PERFORMANCE>() as u32,
            Some(&mut written),
            None,
        )
    };
    let _ = unsafe { CloseHandle(drive) };
    answer.ok()?;
    Some((data.BytesRead as u64, data.BytesWritten as u64))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_drive_with_windows_first() {
        let (drives, _) = Drives::default().sample();
        assert_eq!(drives[0].name, std::env::var("SystemDrive").unwrap());
        for drive in &drives {
            assert!(drive.used > 0 && drive.used <= drive.total, "{drive:?}");
        }
    }

    #[test]
    fn notices_what_is_written() {
        use std::io::Write;
        let path = std::env::temp_dir().join(format!("mochi-drives-{}.bin", std::process::id()));
        let drive = path.to_string_lossy()[..2].to_string();
        // Windows may keep the counters off (`diskperf`); then there is nothing to notice.
        let Some((_, before)) = transfers(&drive) else { return };
        let mut file = std::fs::File::create_new(&path).unwrap();
        file.write_all(&vec![7u8; 4 << 20]).unwrap();
        file.sync_all().unwrap();
        drop(file);
        let after = transfers(&drive).unwrap().1;
        std::fs::remove_file(&path).unwrap();
        assert!(after - before >= 4 << 20, "{} bytes noticed", after - before);
    }
}
