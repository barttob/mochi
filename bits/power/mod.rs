//! The power Bit: battery level when there is one, and a menu to lock, sleep, restart or shut down.

mod config;
mod logic;
mod view;

pub(crate) use logic::{battery, mode_name};

use mochi_core::command::Action;
use mochi_core::events::{Event, Need, PowerState};
use mochi_ui::Node;

use crate::bit::{Bit, BitContext, Click, Kind, Response};
use crate::options::{OptionError, Options};

pub const KIND: Kind = Kind {
    name: "power",
    summary: "Battery level, and a menu to lock, sleep, hibernate, restart, shut down or sign out",
    create,
    sample: || {
        vec![Event::Power(PowerState {
            on_battery: true,
            battery_percent: Some(76),
            charging: false,
            saver: false,
            ..PowerState::default()
        })]
    },
};

fn create(options: &Options, _ctx: &BitContext) -> Result<Box<dyn Bit>, OptionError> {
    config::read(options)?;
    Ok(Box::new(Power { state: PowerState::default() }))
}

struct Power {
    state: PowerState,
}

impl Bit for Power {
    fn title(&self) -> String {
        "Power".into()
    }

    fn needs(&self) -> Vec<Need> {
        vec![Need::Power]
    }

    fn update(&mut self, event: &Event) -> bool {
        match event {
            Event::Power(state) if *state != self.state => {
                self.state = *state;
                true
            }
            _ => false,
        }
    }

    fn closed(&self) -> Node {
        view::closed(&self.state)
    }

    fn open(&self) -> Option<Node> {
        Some(view::open(&self.state))
    }

    fn tooltip(&self) -> Option<String> {
        Some(logic::tooltip(&self.state))
    }

    fn click(&self, click: Click) -> Response {
        match click {
            Click::Left => Response::ToggleOpen,
            Click::Right => Response::Do(Action::Open("ms-settings:powersleep".into())),
            Click::Middle => Response::Nothing,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn battery_and_menu() {
        let locale = mochi_core::time::LocaleNames::english();
        let mut bit = create(&Options::new(), &BitContext { id: "power", locale: &locale }).unwrap();
        assert!(bit.closed().texts().is_empty());
        let sample = (KIND.sample)();
        assert!(bit.update(&sample[0]));
        assert!(!bit.update(&sample[0]));
        assert_eq!(bit.closed().texts(), ["76%"]);
        let menu = bit.open().unwrap();
        assert!(menu.texts().contains(&"76%") && menu.texts().contains(&"On battery"));
        let actions = [
            "tune.open",
            "power.sleep",
            "power.restart",
            "power.shutdown",
            "power.lock",
            "power.hibernate",
            "power.signout",
        ];
        assert_eq!(menu.actions(), actions.map(Action::command));
        let charging = PowerState { battery_percent: Some(12), charging: true, ..Default::default() };
        bit.update(&Event::Power(charging));
        assert_eq!(bit.closed().texts(), ["12%"]);
        assert!(bit.open().unwrap().texts().contains(&"Charging"));
        bit.update(&Event::Power(PowerState::default()));
        let desktop = bit.open().unwrap();
        assert!(!desktop.texts().contains(&"Charging"));
        assert_eq!(desktop.actions(), menu.actions());

        let mode = Some(mochi_core::events::PowerMode::Balanced);
        let state = PowerState { mode, keep_awake: true, saver: true, ..Default::default() };
        bit.update(&Event::Power(state));
        assert_eq!(bit.open().unwrap().texts()[..3], ["Power", "Keep awake", "Balanced"]);
        bit.update(&Event::Power(PowerState { battery_percent: Some(40), ..state }));
        assert!(bit.open().unwrap().texts().contains(&"Balanced mode  ·  Saver on"));
    }
}
