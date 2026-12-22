//! The launcher Bit: an icon on the Bar that opens Pop, Mochi's launcher, or Box, its start menu.

mod config;
mod logic;
mod view;

use mochi_core::events::{Event, Need};
use mochi_ui::Node;

use crate::bit::{Bit, BitContext, Click, Kind, Response};
use crate::options::{OptionError, Options};
use config::LauncherConfig;

pub const KIND: Kind = Kind {
    name: "launcher",
    summary: "An icon that opens Pop (`query` starts it with a prefix such as `>`) or, with `opens = \"box\"`, Box",
    create,
    sample: Vec::new,
};

fn create(options: &Options, _ctx: &BitContext) -> Result<Box<dyn Bit>, OptionError> {
    Ok(Box::new(Launcher { config: config::read(options)? }))
}

struct Launcher {
    config: LauncherConfig,
}

impl Bit for Launcher {
    fn title(&self) -> String {
        "Search".into()
    }

    fn needs(&self) -> Vec<Need> {
        Vec::new()
    }

    fn update(&mut self, _event: &Event) -> bool {
        false
    }

    fn closed(&self) -> Node {
        view::closed(&self.config)
    }

    fn tooltip(&self) -> Option<String> {
        Some(logic::tooltip(&self.config))
    }

    fn click(&self, click: Click) -> Response {
        match click {
            Click::Left => Response::Do(logic::open(&self.config)),
            Click::Right | Click::Middle => Response::Nothing,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mochi_core::command::Action;

    fn launcher(text: &str) -> Box<dyn Bit> {
        let locale = mochi_core::time::LocaleNames::english();
        let options: Options = text.parse().unwrap();
        create(&options, &BitContext { id: "launcher", locale: &locale }).unwrap()
    }

    #[test]
    fn clicks_open_pop() {
        let bit = launcher("");
        assert_eq!(bit.closed().texts(), Vec::<&str>::new());
        assert_eq!(bit.click(Click::Left), Response::Do(Action::command("pop.open")));
        assert_eq!(bit.click(Click::Right), Response::Nothing);
        let bit = launcher("text = \"Run\"\nquery = \">\"");
        assert_eq!(bit.closed().texts(), ["Run"]);
        let locale = mochi_core::time::LocaleNames::english();
        for bad in ["colour = \"red\"", "opens = \"start\"", "opens = \"box\"\nquery = \">\""] {
            let bad: Options = bad.parse().unwrap();
            assert!(create(&bad, &BitContext { id: "launcher", locale: &locale }).is_err());
        }
    }

    #[test]
    fn clicks_open_box_when_asked_to() {
        assert_eq!(launcher("opens = \"box\"").click(Click::Left), Response::Do(Action::command("box.open")));
    }
}
