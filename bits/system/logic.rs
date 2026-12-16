//! System readings rounded the way they are shown, so the Bit redraws only when a shown value changes.

use mochi_core::events::SystemStats;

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
}

impl Shown {
    pub fn from(stats: &SystemStats) -> Self {
        let memory =
            if stats.memory_total == 0 { 0.0 } else { stats.memory_used as f32 / stats.memory_total as f32 * 100.0 };
        Self {
            cpu: format::round_percent(stats.cpu_percent),
            memory: format::round_percent(memory),
            memory_used: format::gigabytes(stats.memory_used),
            memory_total: format::gigabytes(stats.memory_total),
            down: format::rate(stats.net_down),
            up: format::rate(stats.net_up),
        }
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
            net_up: 0,
        };
        let shown = Shown::from(&stats);
        assert_eq!((shown.cpu, shown.memory), (12, 38));
        assert_eq!((shown.memory_used.as_str(), shown.memory_total.as_str()), ("6.0", "16.0"));
        assert_eq!((shown.down.as_str(), shown.up.as_str()), ("1.2 MB/s", "0 B/s"));
        assert_eq!(Shown::from(&SystemStats { cpu_percent: 12.2, ..stats }), shown);
        assert_ne!(Shown::from(&SystemStats { cpu_percent: 12.6, ..stats }), shown);
        assert_eq!(Shown::from(&SystemStats::default()).memory, 0);
    }
}
