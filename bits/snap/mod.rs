//! The Snap Bit: saves the open windows and their places under a name, and puts saved ones back.

mod logic;
mod view;

use mochi_core::events::{Event, Need, WorkspaceSummary};
use mochi_ui::Node;

use crate::bit::{Bit, BitContext, Kind};
use crate::options::{self, OptionError, Options};

pub const KIND: Kind = Kind {
    name: "snap",
    summary: "Saved sets of windows: save the open ones under a name, open a set again in place",
    create,
    sample: || {
        let set = |name: &str, windows| WorkspaceSummary { name: name.into(), windows };
        vec![Event::Workspaces(vec![set("Writing", 3), set("Mochi", 5), set("Evening", 1)])]
    },
};

fn create(options: &Options, ctx: &BitContext) -> Result<Box<dyn Bit>, OptionError> {
    options::only(options, &[])?;
    Ok(Box::new(Snap { id: ctx.id.to_string(), sets: Vec::new(), name: String::new() }))
}

struct Snap {
    id: String,
    sets: Vec<WorkspaceSummary>,
    /// The name being typed.
    name: String,
}

impl Bit for Snap {
    fn title(&self) -> String {
        "Snap".into()
    }

    /// The Snap service runs for Snap itself, while `[snap] enabled`.
    fn needs(&self) -> Vec<Need> {
        Vec::new()
    }

    fn update(&mut self, event: &Event) -> bool {
        match event {
            Event::Workspaces(sets) if *sets != self.sets => {
                self.sets = sets.clone();
                true
            }
            _ => false,
        }
    }

    fn closed(&self) -> Node {
        view::closed()
    }

    fn open(&self) -> Option<Node> {
        Some(view::open(&self.id, &self.name, &self.sets))
    }

    fn tooltip(&self) -> Option<String> {
        Some(logic::tooltip(&self.sets))
    }

    fn command(&mut self, name: &str, arg: Option<&str>) -> bool {
        let text = arg.unwrap_or_default();
        let changed = name == "name" && self.name != text;
        if changed {
            self.name = text.to_string();
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mochi_core::command::{Action, Invocation};

    #[test]
    fn saves_opens_and_forgets_by_name() {
        let locale = mochi_core::time::LocaleNames::english();
        let mut bit = create(&Options::new(), &BitContext { id: "sets", locale: &locale }).unwrap();
        assert!(bit.open().unwrap().texts().iter().any(|text| text.contains("Nothing saved")));
        let event = (KIND.sample)().remove(0);
        assert!(bit.update(&event) && !bit.update(&event));
        assert!(bit.command("name", Some("My set")) && !bit.command("name", Some("My set")));
        let actions = bit.open().unwrap().actions();
        let command = |name: &str, arg: &str| Action::Command(Invocation::with_arg(name, arg));
        for action in [
            Action::command("bit.sets.name"),
            Action::command("snap.save"),
            command("snap.open", "Mochi"),
            command("snap.forget", "Mochi"),
        ] {
            assert!(actions.contains(&action), "{action:?} not in {actions:?}");
        }
        assert_eq!(bit.tooltip().unwrap(), "Snap: 3 saved sets of windows");
    }
}
