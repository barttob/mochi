//! The Zones service: how far time zones are from UTC, and when their clocks change in the year to come.
//!
//! It answers once and then sleeps; `ServiceCommand::Refresh` (sent when Windows reports a time change) asks again.

use mochi_core::events::{Event, ServiceCommand};
use mochi_core::time::ZoneOffsets;
use mochi_windows::locale;

use crate::worker::{Wake, Worker};
use crate::{Service, Sink};

pub(crate) struct Zones(Worker<ServiceCommand>);

impl Service for Zones {
    fn command(&self, command: ServiceCommand) {
        self.0.post(command);
    }
}

pub(crate) fn start(zones: Vec<String>, sink: Sink) -> Zones {
    Zones(Worker::spawn("mochi-zones", move |inbox| {
        loop {
            let now = locale::utc_now_seconds();
            let read = |zone: &String| ZoneOffsets::read(zone, now, |utc| locale::zone_offset_minutes(zone, utc));
            if !sink.send(Event::Zones(zones.iter().filter_map(read).collect())) {
                return;
            }
            loop {
                match inbox.wait(None) {
                    Wake::Stop => return,
                    Wake::Message(ServiceCommand::Refresh) => break,
                    Wake::Message(_) | Wake::Timeout => {}
                }
            }
        }
    }))
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;
    use std::time::Duration;

    use super::*;

    #[test]
    fn answers_for_the_zones_windows_knows() {
        let (tx, rx) = mpsc::channel();
        let zones = ["GMT Standard Time", "Nowhere", "Tokyo Standard Time"].map(String::from).to_vec();
        let service = start(zones, Sink::detached(tx));
        let next = || match rx.recv_timeout(Duration::from_secs(10)).expect("an answer") {
            Event::Zones(zones) => zones,
            other => panic!("unexpected {other:?}"),
        };
        let zones = next();
        assert_eq!(zones.len(), 2);
        assert!(zones[0].offsets.len() >= 3, "London changes its clocks twice a year: {zones:?}");
        assert_eq!(zones[1].offsets.len(), 1, "Tokyo never does");
        assert_eq!(zones[1].at(0), 540);
        service.command(ServiceCommand::Refresh);
        assert_eq!(next().len(), 2);
    }
}
