//! The system Bit: CPU, memory and network use, sampled every few seconds.

mod config;
mod logic;
mod view;

use mochi_core::events::{Event, Need, SystemStats};
use mochi_ui::Node;

use crate::bit::{Bit, BitContext, Kind};
use crate::options::{OptionError, Options};
use config::{Config, Item};
use logic::Shown;

pub const KIND: Kind = Kind {
    name: "system",
    summary: "CPU, memory and network use, with details and Task Manager when open",
    create,
    sample: || {
        const GB: u64 = 1024 * 1024 * 1024;
        vec![Event::System(SystemStats {
            cpu_percent: 12.0,
            memory_used: 15 * GB / 2,
            memory_total: 16 * GB,
            net_down: 1_258_291,
            net_up: 48_000,
        })]
    },
};

fn create(options: &Options, _ctx: &BitContext) -> Result<Box<dyn Bit>, OptionError> {
    Ok(Box::new(System { config: Config::read(options)?, shown: None }))
}

struct System {
    config: Config,
    shown: Option<Shown>,
}

impl Bit for System {
    fn title(&self) -> String {
        "System".into()
    }

    fn needs(&self) -> Vec<Need> {
        vec![Need::System { every_ms: self.config.every_ms }]
    }

    fn update(&mut self, event: &Event) -> bool {
        let Event::System(stats) = event else { return false };
        let shown = Shown::from(stats);
        if self.shown.as_ref() == Some(&shown) {
            return false;
        }
        self.shown = Some(shown);
        true
    }

    fn closed(&self) -> Node {
        view::closed(self.shown.as_ref(), &self.config.show)
    }

    fn open(&self) -> Option<Node> {
        self.shown.as_ref().map(view::open)
    }

    fn tooltip(&self) -> Option<String> {
        let s = self.shown.as_ref()?;
        let mut lines = Vec::new();
        for item in &self.config.show {
            lines.push(match item {
                Item::Cpu => format!("CPU {}%", s.cpu),
                Item::Memory => format!("Memory {}% ({} of {} GB)", s.memory, s.memory_used, s.memory_total),
                Item::Network => format!("Network ↓{} ↑{}", s.down, s.up),
            });
        }
        Some(lines.join("\n"))
    }
}

#[cfg(test)]
mod tests {
    use mochi_core::command::Action;

    use super::*;

    fn bit(options: &str) -> Box<dyn Bit> {
        let locale = mochi_core::time::LocaleNames::english();
        create(&toml::from_str(options).unwrap(), &BitContext { id: "system", locale: &locale }).unwrap()
    }

    #[test]
    fn high_usage_warns_on_the_same_meter_in_both_looks() {
        use mochi_ui::Tone;
        let mut bit = bit("");
        for (cpu, memory, expected) in
            [(89.0, 90, [Tone::Accent, Tone::Warning]), (90.0, 89, [Tone::Warning, Tone::Accent])]
        {
            bit.update(&Event::System(SystemStats {
                cpu_percent: cpu,
                memory_used: memory,
                memory_total: 100,
                ..Default::default()
            }));
            for look in [bit.closed(), bit.open().unwrap()] {
                let mut tones = Vec::new();
                look.visit(&mut |node| {
                    if let Node::Progress { tone, .. } = node {
                        tones.push(*tone);
                    }
                });
                assert_eq!(tones, expected);
            }
        }
    }

    #[test]
    fn shows_chosen_items_and_redraws_on_shown_changes_only() {
        let mut bit = bit("show = [\"cpu\", \"memory\", \"network\"]");
        assert_eq!(bit.needs(), [Need::System { every_ms: 2000 }]);
        let sample = (KIND.sample)();
        assert!(bit.update(&sample[0]));
        assert_eq!(bit.closed().texts(), ["12%", "47%", "1.2 MB/s"]);
        let open = bit.open().unwrap();
        assert!(open.texts().contains(&"7.5 / 16.0 GB"));
        assert!(open.texts().ends_with(&["Download", "1.2 MB/s", "Upload", "46.9 KB/s"]));
        let Event::System(stats) = sample[0] else { unreachable!() };
        assert!(!bit.update(&Event::System(SystemStats { cpu_percent: 12.3, ..stats })));
        assert!(bit.update(&Event::System(SystemStats { cpu_percent: 13.0, ..stats })));
        assert!(bit.open().unwrap().actions().contains(&Action::Open("taskmgr.exe".into())));
    }
}
