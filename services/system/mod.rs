//! The System service: processor, memory, network, graphics card and drive use every `every_ms`.
//!
//! Rates need two samples, so the first report comes after a short warm-up (500 ms, or `every_ms` when shorter)
//! instead of reporting a meaningless 0% at once. Reports keep a fixed rhythm; after the PC wakes they restart from
//! the moment it woke. `ServiceCommand::Refresh` reports at once without changing the rhythm. The network and the
//! graphics cards, which take most of the time, are read once at start and then only while they show
//! (`ServiceCommand::SystemDetail`); when they come to show, a report follows after another warm-up.

use std::time::{Duration, Instant};

use mochi_core::events::{Event, ServiceCommand, SystemDetail};
use mochi_windows::sysinfo::Sampler;

use crate::worker::{Wake, Worker};
use crate::{Service, Sink};

const WARM_UP: Duration = Duration::from_millis(500);
/// Sampling more often than this costs more than it shows.
const MIN_EVERY_MS: u32 = 250;

pub(crate) struct System(Worker<ServiceCommand>);

impl Service for System {
    fn command(&self, command: ServiceCommand) {
        self.0.post(command);
    }
}

pub(crate) fn start(every_ms: u32, sink: Sink) -> System {
    System(Worker::spawn("mochi-system", move |inbox| {
        let every = Duration::from_millis(u64::from(every_ms.max(MIN_EVERY_MS)));
        let mut sampler = Sampler::new();
        sampler.sample(SystemDetail::ALL);
        let mut next = Instant::now() + WARM_UP.min(every);
        let mut shown = SystemDetail::default();
        // The first report has everything, so a panel opened later has its full size at once.
        let mut first = true;
        loop {
            match inbox.wait_until(next) {
                Wake::Stop => return,
                Wake::Message(ServiceCommand::Refresh) => {}
                Wake::Message(ServiceCommand::SystemDetail(now)) => {
                    if !first && now.or(shown) != shown {
                        sampler.restart(now);
                        next = next.min(Instant::now() + WARM_UP);
                    }
                    shown = now;
                    continue;
                }
                Wake::Message(_) => continue,
                Wake::Timeout => {
                    next += every;
                    let now = Instant::now();
                    if next <= now {
                        next = now + every;
                    }
                }
            }
            let detail = if std::mem::take(&mut first) { SystemDetail::ALL } else { shown };
            if !sink.send(Event::System(sampler.sample(detail))) {
                return;
            }
        }
    }))
}
