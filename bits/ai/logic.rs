//! Subscription readings at the precision shown by the Bit.

use mochi_core::events::{AiConnection, ClaudeStatusLine, Subscription, UsageWindow};

use super::config::Period;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Reading {
    pub percent: u8,
    minutes: u64,
}

impl Reading {
    pub fn reset(self) -> String {
        let m = self.minutes;
        if m >= 1440 {
            format!("{}d {}h", m / 1440, m / 60 % 24)
        } else if m >= 60 {
            format!("{}h {}m", m / 60, m % 60)
        } else {
            format!("{m}m")
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Shown {
    pub connection: AiConnection,
    pub online: bool,
    pub status_line: ClaudeStatusLine,
    pub short: Option<Reading>,
    pub week: Option<Reading>,
}

impl Shown {
    pub fn new(sub: Subscription, connection: AiConnection, now: i64) -> Self {
        let reading = |w: UsageWindow| Reading { percent: w.percent, minutes: w.resets_at.abs_diff(now).div_ceil(60) };
        Self { connection, short: sub.five_hour.map(reading), week: sub.weekly.map(reading), ..Default::default() }
    }

    pub fn value(self, period: Period) -> String {
        let reading = match period {
            Period::FiveHour => self.short,
            Period::Weekly => self.week,
        };
        reading.map_or_else(|| "—".into(), |r| format!("{}%", r.percent))
    }
}
