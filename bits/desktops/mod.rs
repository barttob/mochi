//! The Desktops Bit: a dot per virtual desktop. A dot shows its desktop; the one shown, and everything beside the
//! dots, opens Spread.

mod logic;
mod view;

use mochi_core::command::Action;
use mochi_core::desktops::{Desktop, Desktops};
use mochi_core::events::{Event, Need};
use mochi_ui::Node;

use crate::bit::{Bit, BitContext, Click, Kind, Response};
use crate::options::{self, OptionError, Options};

pub const KIND: Kind = Kind {
    name: "desktops",
    summary: "A dot per virtual desktop: click one to show it, or the one shown to open Spread; the wheel goes along",
    create,
    sample: || {
        let desktop = |(i, name): (usize, &str)| Desktop { id: i.to_string(), name: name.into() };
        let list = ["Mail", "Desktop 2", "Music"].into_iter().enumerate().map(desktop).collect();
        vec![Event::Desktops(Desktops { list, current: 1 })]
    },
};

fn create(options: &Options, _ctx: &BitContext) -> Result<Box<dyn Bit>, OptionError> {
    options::only(options, &[])?;
    Ok(Box::new(DesktopsBit { state: Desktops::default() }))
}

struct DesktopsBit {
    state: Desktops,
}

impl Bit for DesktopsBit {
    fn title(&self) -> String {
        "Desktops".into()
    }

    fn needs(&self) -> Vec<Need> {
        vec![Need::Desktops]
    }

    fn update(&mut self, event: &Event) -> bool {
        match event {
            Event::Desktops(state) if *state != self.state => {
                self.state = state.clone();
                true
            }
            _ => false,
        }
    }

    fn closed(&self) -> Node {
        view::closed(&self.state)
    }

    fn click(&self, click: Click) -> Response {
        match click {
            Click::Left | Click::Right => Response::Do(Action::command("spread.open")),
            Click::Middle => Response::Do(Action::command("desktops.new")),
        }
    }

    fn wheel(&self, steps: i32) -> Option<Action> {
        logic::wheel(&self.state, steps)
    }

    fn item_click(&self, key: &str, click: Click) -> Response {
        match (logic::action(&self.state, key), click) {
            (Some(action), Click::Left) => Response::Do(action),
            _ => self.click(click),
        }
    }

    fn item_peek(&self, key: &str) -> Option<Node> {
        view::peek(&self.state, key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bit() -> Box<dyn Bit> {
        let locale = mochi_core::time::LocaleNames::english();
        create(&Options::new(), &BitContext { id: "desktops", locale: &locale }).unwrap()
    }

    #[test]
    fn dots_show_desktops_and_the_current_one_opens_spread() {
        let mut bit = bit();
        let event = (KIND.sample)().remove(0);
        assert!(bit.update(&event) && !bit.update(&event));
        let go =
            |n: &str| Response::Do(Action::Command(mochi_core::command::Invocation::with_arg("desktops.switch", n)));
        let spread = Response::Do(Action::command("spread.open"));
        assert_eq!(bit.item_click("1", Click::Left), go("1"));
        assert_eq!(bit.item_click("3", Click::Left), go("3"));
        assert_eq!(bit.item_click("2", Click::Left), spread);
        assert_eq!(bit.item_click("9", Click::Left), spread);
        assert_eq!(bit.click(Click::Left), spread);
        assert_eq!(bit.item_peek("3").unwrap().texts(), ["Music"]);
        assert!(bit.item_peek("9").is_none());
    }

    #[test]
    fn the_wheel_stops_at_the_ends() {
        let mut bit = bit();
        assert_eq!(bit.wheel(1), None, "one desktop has no neighbours");
        bit.update(&(KIND.sample)().remove(0));
        assert_eq!(bit.wheel(1), Some(Action::command("desktops.previous")));
        assert_eq!(bit.wheel(-1), Some(Action::command("desktops.next")));
        let mut last = bit;
        let Event::Desktops(state) = (KIND.sample)().remove(0) else { unreachable!() };
        last.update(&Event::Desktops(Desktops { current: 2, ..state }));
        assert_eq!(last.wheel(-1), None);
    }
}
