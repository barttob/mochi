//! The Clock service: the local time at start and at every minute (or second) boundary.
//!
//! Each wait is computed from the wall clock, so ticks never drift, and no wait is longer than a minute, so after
//! the PC wakes or the clock is set the time is right again by the next boundary. `ServiceCommand::Refresh`
//! (sent when Windows reports a time change) sends the time at once.

use std::time::Duration;

use mochi_core::events::{Event, ServiceCommand};
use mochi_core::time::LocalTime;
use mochi_windows::locale;

use crate::worker::{Wake, Worker};
use crate::{Service, Sink};

/// Waking a little after the boundary makes sure the new minute or second has begun.
const SLACK_MS: u64 = 2;

pub(crate) struct Clock(Worker<ServiceCommand>);

impl Service for Clock {
    fn command(&self, command: ServiceCommand) {
        self.0.post(command);
    }
}

pub(crate) fn start(seconds: bool, sink: Sink) -> Clock {
    Clock(Worker::spawn("mochi-clock", move |inbox| {
        let mut last: Option<LocalTime> = None;
        loop {
            let (now, millis) = locale::now_with_millis();
            let shown = if seconds { now } else { LocalTime { second: 0, ..now } };
            if last != Some(shown) {
                if !sink.send(Event::Time(now)) {
                    return;
                }
                last = Some(shown);
            }
            match inbox.wait(Some(Duration::from_millis(until_next(now.second, millis, seconds)))) {
                Wake::Stop => return,
                Wake::Message(ServiceCommand::Refresh) => last = None,
                Wake::Message(_) | Wake::Timeout => {}
            }
        }
    }))
}

/// Milliseconds from `second`.`millis` past the minute until just after the next second, or the next minute.
fn until_next(second: u8, millis: u16, seconds: bool) -> u64 {
    let to_next_second = 1000 - u64::from(millis.min(999));
    // A leap second (60) counts as the minute's last.
    let whole_seconds = if seconds { 0 } else { u64::from(59 - second.min(59)) };
    whole_seconds * 1000 + to_next_second + SLACK_MS
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waits_until_just_after_the_boundary() {
        assert_eq!(until_next(0, 0, false), 60_000 + SLACK_MS);
        assert_eq!(until_next(59, 500, false), 500 + SLACK_MS);
        assert_eq!(until_next(30, 250, false), 29_750 + SLACK_MS);
        assert_eq!(until_next(60, 0, false), 1000 + SLACK_MS);
        assert_eq!(until_next(30, 250, true), 750 + SLACK_MS);
        assert_eq!(until_next(59, 999, true), 1 + SLACK_MS);
        assert!((0..=60).all(|s| until_next(s, 0, false) <= 60_000 + SLACK_MS));
    }
}
