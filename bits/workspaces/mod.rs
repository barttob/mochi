//! The Workspaces Bit: the workspaces of Mochi Tiles, the tiling window manager beside Mochi, as dots, and as icons where
//! there are windows. A click goes to one; the one in use opens the picture of all of them.

mod config;
mod logic;
mod view;

use mochi_core::command::{Action, Invocation};
use mochi_core::events::{Event, Need};
use mochi_core::tiles::{Tiles, Workspace};
use mochi_ui::Node;

use crate::bit::{Bit, BitContext, Click, Kind, Response};
use crate::options::{OptionError, Options};
use config::Config;

pub const KIND: Kind = Kind {
    name: "workspaces",
    summary: "The workspaces of Mochi Tiles: click one to go there, or the one in use to see them all; the wheel goes along",
    create,
    sample: || {
        let workspace = |name: &str, screen, shown, programs: &[&str]| Workspace {
            name: name.into(),
            screen,
            shown,
            in_use: name == "4",
            urgent: name == "mail",
            layout: "dwindle".into(),
            programs: programs.iter().map(|program| program.to_string()).collect(),
            windows: Vec::new(),
            icon: None,
        };
        let workspaces = vec![
            workspace("1", 1, false, &["Terminal.exe"]),
            workspace("2", 1, false, &["Firefox.exe", "Discord.exe", "Firefox.exe"]),
            workspace("3", 2, true, &["Spotify.exe"]),
            workspace("4", 1, true, &[]),
            workspace("mail", 1, false, &["Outlook.exe"]),
        ];
        vec![Event::Tiles(Some(Tiles { paused: false, workspaces }))]
    },
};

fn create(options: &Options, ctx: &BitContext) -> Result<Box<dyn Bit>, OptionError> {
    Ok(Box::new(WorkspacesBit { id: ctx.id.into(), config: Config::read(options)?, state: None }))
}

struct WorkspacesBit {
    id: String,
    config: Config,
    /// None without Mochi Tiles.
    state: Option<Tiles>,
}

impl Bit for WorkspacesBit {
    fn title(&self) -> String {
        "Workspaces".into()
    }

    fn needs(&self) -> Vec<Need> {
        vec![Need::Tiles]
    }

    fn update(&mut self, event: &Event) -> bool {
        match event {
            Event::Tiles(state) if *state != self.state => {
                self.state = state.clone();
                true
            }
            _ => false,
        }
    }

    fn closed(&self) -> Node {
        view::closed(self.state.as_ref(), self.config.slots)
    }

    fn tooltip(&self) -> Option<String> {
        self.state.is_none().then(|| "Mochi Tiles does not run".into())
    }

    fn click(&self, click: Click) -> Response {
        match click {
            Click::Left | Click::Right if self.state.is_some() => Response::Do(logic::tiles("workspace.overview")),
            _ => Response::Nothing,
        }
    }

    fn wheel(&self, steps: i32) -> Option<Action> {
        self.state.as_ref().and_then(|_| logic::wheel(steps))
    }

    fn item_click(&self, key: &str, click: Click) -> Response {
        match (&self.state, click) {
            (Some(state), Click::Left) => Response::Do(logic::go(state, key)),
            _ => self.click(click),
        }
    }

    fn item_peek(&self, key: &str) -> Option<Node> {
        view::peek(self.state.as_ref()?, key)
    }

    /// Mochi Tiles tells of workspaces and the window in front on each, not of every one that opens behind it.
    fn item_hover(&self, _: &str, resting: bool) -> Option<Action> {
        resting.then(|| Action::Command(Invocation::new(format!("bit.{}.refresh", self.id))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_go_to_workspaces_and_the_one_in_use_shows_them_all() {
        let locale = mochi_core::time::LocaleNames::english();
        let mut bit = create(&Options::new(), &BitContext { id: "workspaces", locale: &locale }).unwrap();
        assert_eq!(bit.tooltip().as_deref(), Some("Mochi Tiles does not run"));
        assert_eq!((bit.click(Click::Left), bit.wheel(1)), (Response::Nothing, None));

        let event = (KIND.sample)().remove(0);
        assert!(bit.update(&event) && !bit.update(&event));
        let says = format!("{:?}", bit.closed());
        for label in [
            "Workspace 2: Firefox (2)",
            "Workspace 3, shown: Spotify",
            "Workspace 4, in use, empty",
            "Workspace 5, empty",
        ] {
            assert!(says.contains(label), "{label}");
        }
        let run = |command| Response::Do(Action::Command(Invocation::with_arg("tiles.run", command)));
        assert_eq!(bit.item_click("mail", Click::Left), run("workspace.show mail"));
        assert_eq!(bit.item_click("4", Click::Left), run("workspace.overview"));
        assert_eq!(bit.wheel(-1).map(Response::Do), Some(run("workspace.next")));
        assert_eq!(bit.item_click("5", Click::Left), run("workspace.show 5"), "it is made when gone to");
        assert_eq!(bit.item_peek("2").unwrap().texts(), ["Workspace 2", "Firefox (2), Discord", "dwindle"]);
        assert_eq!(bit.item_peek("5").unwrap().texts(), ["Workspace 5", "No windows"]);

        assert!(bit.update(&Event::Tiles(None)), "Mochi Tiles was quit");
        assert!(bit.tooltip().is_some());
    }
}
