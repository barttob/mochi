//! Processor, memory, network, graphics card and drive use, sampled on request.

use std::time::Instant;

use mochi_core::events::{GpuStats, SystemDetail, SystemStats};
use windows::Win32::Foundation::{FILETIME, NO_ERROR};
use windows::Win32::NetworkManagement::IpHelper::{FreeMibTable, GetIfTable2, MIB_IF_ROW2, MIB_IF_TABLE2};
use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::Win32::System::Threading::GetSystemTimes;

use crate::drives::Drives;
use crate::gpu::Gpus;

/// Bits of `MIB_IF_ROW2::InterfaceAndOperStatusFlags`.
const HARDWARE_INTERFACE: u8 = 1 << 0;
const FILTER_INTERFACE: u8 = 1 << 1;

/// Turns successive readings into rates. The first sample has no earlier one to compare with, so its processor
/// use and its network and drive rates are 0. Readings not asked for stay as they last were.
#[derive(Default)]
pub struct Sampler {
    last: Option<Reading>,
    network: Option<Traffic>,
    gpus: Gpus,
    drives: Drives,
    net_down: u64,
    net_up: u64,
    cards: Vec<GpuStats>,
}

/// What the network adapters had carried when they were last asked.
#[derive(Clone, Copy)]
struct Traffic {
    at: Instant,
    received: u64,
    sent: u64,
}

impl Traffic {
    fn now() -> Self {
        let (received, sent) = network_octets();
        Self { at: Instant::now(), received, sent }
    }
}

#[derive(Clone, Copy)]
struct Reading {
    at: Instant,
    /// Idle and busy-plus-idle processor time, in 100 ns ticks over all processors.
    idle: u64,
    total: u64,
    read: u64,
    written: u64,
}

impl Sampler {
    pub fn new() -> Self {
        Self::default()
    }

    /// Counts the rates in `detail` from now on, after a time in which they were not asked for.
    pub fn restart(&mut self, detail: SystemDetail) {
        if detail.network {
            self.network = Some(Traffic::now());
        }
        if detail.gpus {
            self.gpus.restart();
        }
    }

    pub fn sample(&mut self, detail: SystemDetail) -> SystemStats {
        let (idle, total) = cpu_times();
        let (drives, (read, written)) = self.drives.sample();
        let now = Reading { at: Instant::now(), idle, total, read, written };
        let (memory_used, memory_total) = memory();
        if detail.network {
            let now = Traffic::now();
            if let Some(last) = self.network.replace(now) {
                let seconds = now.at.duration_since(last.at).as_secs_f64();
                self.net_down = rate(now.received.saturating_sub(last.received), seconds);
                self.net_up = rate(now.sent.saturating_sub(last.sent), seconds);
            }
        }
        if detail.gpus {
            self.cards = self.gpus.sample();
        }
        let mut stats = SystemStats {
            memory_used,
            memory_total,
            net_down: self.net_down,
            net_up: self.net_up,
            gpus: self.cards.clone(),
            drives,
            ..Default::default()
        };
        if let Some(last) = self.last {
            stats.cpu_percent = cpu_percent(now.idle.saturating_sub(last.idle), now.total.saturating_sub(last.total));
            let seconds = now.at.duration_since(last.at).as_secs_f64();
            stats.disk_read = rate(now.read.saturating_sub(last.read), seconds);
            stats.disk_written = rate(now.written.saturating_sub(last.written), seconds);
        }
        self.last = Some(now);
        stats
    }
}

/// Share of processor time not spent idle, 0 to 100.
fn cpu_percent(idle: u64, total: u64) -> f32 {
    if total == 0 { 0.0 } else { (100.0 * (1.0 - idle as f64 / total as f64)).clamp(0.0, 100.0) as f32 }
}

fn rate(bytes: u64, seconds: f64) -> u64 {
    if seconds <= 0.0 { 0 } else { (bytes as f64 / seconds).round() as u64 }
}

fn ticks(time: FILETIME) -> u64 {
    (u64::from(time.dwHighDateTime) << 32) | u64::from(time.dwLowDateTime)
}

/// Idle time and total time; Windows counts idle time inside kernel time.
fn cpu_times() -> (u64, u64) {
    let (mut idle, mut kernel, mut user) = (FILETIME::default(), FILETIME::default(), FILETIME::default());
    if unsafe { GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)) }.is_err() {
        return (0, 0);
    }
    (ticks(idle), ticks(kernel) + ticks(user))
}

/// Physical memory in use and in total, in bytes.
fn memory() -> (u64, u64) {
    let mut status = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    if unsafe { GlobalMemoryStatusEx(&mut status) }.is_err() {
        return (0, 0);
    }
    (status.ullTotalPhys.saturating_sub(status.ullAvailPhys), status.ullTotalPhys)
}

/// Bytes received and sent so far by network adapters that are up. Only hardware adapters count, and not their
/// filter layers: virtual switches, VPNs and loopback carry traffic a hardware adapter also counts.
fn network_octets() -> (u64, u64) {
    let mut table: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
    if unsafe { GetIfTable2(&mut table) } != NO_ERROR || table.is_null() {
        return (0, 0);
    }
    // SAFETY: GetIfTable2 succeeded, so `table` points to a table of `NumEntries` rows until FreeMibTable.
    let rows: &[MIB_IF_ROW2] =
        unsafe { std::slice::from_raw_parts((&raw const (*table).Table).cast(), (*table).NumEntries as usize) };
    let (mut received, mut sent) = (0u64, 0u64);
    for row in rows {
        let flags = row.InterfaceAndOperStatusFlags._bitfield;
        if row.OperStatus == IfOperStatusUp && flags & HARDWARE_INTERFACE != 0 && flags & FILTER_INTERFACE == 0 {
            received = received.wrapping_add(row.InOctets);
            sent = sent.wrapping_add(row.OutOctets);
        }
    }
    unsafe { FreeMibTable(table.cast()) };
    (received, sent)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn computes_busy_share() {
        assert_eq!(cpu_percent(0, 0), 0.0);
        assert_eq!(cpu_percent(75, 100), 25.0);
        assert_eq!(cpu_percent(100, 100), 0.0);
        assert_eq!(rate(1000, 0.5), 2000);
        assert_eq!(rate(1000, 0.0), 0);
    }

    #[test]
    fn samples_the_machine() {
        let mut sampler = Sampler::new();
        let first = sampler.sample(SystemDetail::ALL);
        assert_eq!((first.cpu_percent, first.net_down, first.net_up), (0.0, 0, 0));
        std::thread::sleep(std::time::Duration::from_millis(50));
        let second = sampler.sample(SystemDetail::ALL);
        assert!((0.0..=100.0).contains(&second.cpu_percent));
        assert!(second.memory_total > 0 && second.memory_used <= second.memory_total);
        let third = sampler.sample(SystemDetail::default());
        assert_eq!((third.net_down, third.net_up, third.gpus), (second.net_down, second.net_up, second.gpus));
    }
}
