//! System readings rounded the way they are shown, so the Bit redraws only when a shown value changes.

use mochi_core::events::{DriveStats, GpuStats, SystemStats};

use crate::format;

/// Every value either look shows, already rounded and formatted.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Shown {
    pub cpu: u8,
    pub memory: u8,
    /// Used and total memory in GB with one decimal.
    pub memory_used: String,
    pub memory_total: String,
    pub down: String,
    pub up: String,
    /// The one with the most memory first.
    pub cards: Vec<Card>,
    /// The one with Windows on it first.
    pub drives: Vec<Drive>,
    pub read: String,
    pub written: String,
}

/// A graphics card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Card {
    pub name: String,
    pub percent: u8,
    /// `2.1 / 12.0 GB`; empty for one that shares the PC's memory.
    pub memory: String,
    pub temperature: Option<i32>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Drive {
    pub name: String,
    pub percent: u8,
    /// `559 GB free`.
    pub free: String,
}

/// Graphics built into a processor has at most this much memory of its own; the rest is the PC's.
const SHARED: u64 = 512 * 1024 * 1024;

fn share(used: u64, total: u64) -> u8 {
    if total == 0 { 0 } else { format::round_percent((used as f64 / total as f64 * 100.0) as f32) }
}

impl Card {
    fn from(card: &GpuStats) -> Self {
        let memory = match card.memory_total {
            0..=SHARED => String::new(),
            total => format!("{} / {} GB", format::gigabytes(card.memory_used), format::gigabytes(total)),
        };
        Self {
            name: card.name.replace("(R)", "").replace("(TM)", ""),
            percent: format::round_percent(card.percent),
            memory,
            temperature: card.temperature.map(|degrees| degrees.round() as i32),
        }
    }
}

impl Drive {
    fn from(drive: &DriveStats) -> Self {
        Self {
            name: drive.name.clone(),
            percent: share(drive.used, drive.total),
            free: format!("{} free", format::bytes(drive.total.saturating_sub(drive.used))),
        }
    }
}

impl Shown {
    pub fn from(stats: &SystemStats) -> Self {
        Self {
            cpu: format::round_percent(stats.cpu_percent),
            memory: share(stats.memory_used, stats.memory_total),
            memory_used: format::gigabytes(stats.memory_used),
            memory_total: format::gigabytes(stats.memory_total),
            down: format::rate(stats.net_down),
            up: format::rate(stats.net_up),
            cards: stats.gpus.iter().map(Card::from).collect(),
            drives: stats.drives.iter().map(Drive::from).collect(),
            read: format::rate(stats.disk_read),
            written: format::rate(stats.disk_written),
        }
    }

    /// The use of the busiest graphics card.
    pub fn gpu(&self) -> Option<u8> {
        self.cards.iter().map(|card| card.percent).max()
    }

    /// Of the first graphics card that says.
    pub fn temperature(&self) -> Option<i32> {
        self.cards.iter().find_map(|card| card.temperature)
    }

    /// How full the drive with Windows on it is.
    pub fn disk(&self) -> Option<u8> {
        self.drives.first().map(|drive| drive.percent)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GB: u64 = 1024 * 1024 * 1024;

    #[test]
    fn rounds_what_is_shown() {
        let stats = SystemStats {
            cpu_percent: 12.4,
            memory_used: 6 * GB,
            memory_total: 16 * GB,
            net_down: 1_258_291,
            ..Default::default()
        };
        let shown = Shown::from(&stats);
        assert_eq!((shown.cpu, shown.memory), (12, 38));
        assert_eq!((shown.memory_used.as_str(), shown.memory_total.as_str()), ("6.0", "16.0"));
        assert_eq!((shown.down.as_str(), shown.up.as_str()), ("1.2 MB/s", "0 B/s"));
        assert_eq!(Shown::from(&SystemStats { cpu_percent: 12.2, ..stats.clone() }), shown);
        assert_ne!(Shown::from(&SystemStats { cpu_percent: 12.6, ..stats }), shown);
        assert_eq!(Shown::from(&SystemStats::default()).memory, 0);
    }

    #[test]
    fn the_bar_takes_the_busiest_card_and_the_first_temperature() {
        let card = |name: &str, percent, temperature, memory_total| GpuStats {
            name: name.into(),
            percent,
            temperature,
            memory_used: GB,
            memory_total,
        };
        let gpus = vec![card("Big", 0.0, None, 12 * GB), card("Intel(R) UHD Graphics", 41.6, Some(48.4), 128 << 20)];
        let shown = Shown::from(&SystemStats { gpus, ..Default::default() });
        assert_eq!((shown.gpu(), shown.temperature()), (Some(42), Some(48)));
        assert_eq!(shown.cards[0].memory, "1.0 / 12.0 GB");
        assert_eq!((shown.cards[1].name.as_str(), shown.cards[1].memory.as_str()), ("Intel UHD Graphics", ""));
        let nothing = Shown::from(&SystemStats::default());
        assert_eq!((nothing.gpu(), nothing.temperature(), nothing.disk()), (None, None, None));
    }
}
