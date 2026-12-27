//! The mod Bit: shows what a Mod, a program of someone else's, sends (docs/mods.md). The service runs the program; this
//! turns its looks into Mochi's and says how it is doing while it has none.

mod view;

use std::collections::BTreeMap;

use mochi_core::command::{Action, Invocation};
use mochi_core::events::{Event, Need};
use mochi_core::mods::{self, Control, Input, State, Status};
use mochi_ui::Node;

use crate::bit::{self, Activity, Bit, BitContext, Click, Glance, Kind, Response};
use crate::options::{self, OptionError, Options};

pub const KIND: Kind = Kind {
    name: "mod",
    summary: "A Mod: a Bit from a program of its own, which runs fenced in and only once you allow it in Tune",
    create,
    sample: view::sample,
};

fn create(options: &Options, ctx: &BitContext) -> Result<Box<dyn Bit>, OptionError> {
    options::only(options, &["mod", "options"])?;
    let name = options::string(options, "mod")?.ok_or_else(|| OptionError {
        key: None,
        message: "set mod to the name of a folder in Mochi's mods folder".into(),
    })?;
    if !mods::valid_name(&name) {
        return Err(OptionError::new("mod", "must be 1 to 32 of a-z, 0-9 and -"));
    }
    let own = match options.get("options") {
        None => Options::new(),
        Some(toml::Value::Table(table)) => table.clone(),
        Some(_) => return Err(OptionError::new("options", "must be a table, such as { place = \"Lisbon\" }")),
    };
    Ok(Box::new(ModBit {
        id: ctx.id.into(),
        name,
        options: mods::options_json(&own),
        state: None,
        controls: BTreeMap::new(),
        peek: None,
    }))
}

struct ModBit {
    id: String,
    name: String,
    /// What the Mod is told, as JSON.
    options: String,
    state: Option<State>,
    /// The open look's controls as they show here: what the user does is there at once.
    controls: BTreeMap<String, Control>,
    peek: Option<Activity>,
}

impl ModBit {
    fn running(&self) -> Option<&State> {
        self.state.as_ref().filter(|state| state.status == Status::Running)
    }
}

impl Bit for ModBit {
    fn title(&self) -> String {
        self.state.as_ref().map_or_else(|| self.name.clone(), |state| state.title.clone())
    }

    fn needs(&self) -> Vec<Need> {
        vec![Need::Mod { bit: self.id.clone(), name: self.name.clone(), options: self.options.clone() }]
    }

    fn open_needs(&self) -> Vec<Need> {
        vec![Need::ModOpen { bit: self.id.clone() }]
    }

    fn update(&mut self, event: &Event) -> bool {
        match event {
            Event::Mod(state) if state.bit == self.id => {
                let mut controls = (*state.controls).clone();
                for (id, control) in &mut controls {
                    // Unless the Mod gave it a new value, what the user did last stays: the service may be behind.
                    if let Some(own) = self.controls.get(id).filter(|own| own.revision == control.revision) {
                        control.value = own.value.clone();
                    }
                }
                let same = controls == self.controls
                    && self.state.as_ref().is_some_and(|old| {
                        old.status == state.status && old.title == state.title && old.looks == state.looks
                    });
                self.controls = controls;
                self.state = Some(state.clone());
                !same
            }
            Event::ModPeek { bit, peek } if *bit == self.id => {
                self.peek = Some(view::short(peek));
                true
            }
            _ => false,
        }
    }

    fn closed(&self) -> Node {
        match &self.state {
            Some(state) => view::closed(state),
            None => view::waiting(),
        }
    }

    fn open(&self) -> Option<Node> {
        view::open(&self.id, self.state.as_ref()?, &self.controls)
    }

    fn tooltip(&self) -> Option<String> {
        let state = self.state.as_ref()?;
        match &state.status {
            Status::Running => state.looks.tooltip.clone(),
            Status::Starting => None,
            Status::Waiting => Some(format!("{} is not switched on", state.title)),
            Status::Missing(why) | Status::Again(why) | Status::Off(why) => Some(format!("{}: {why}", state.title)),
        }
    }

    fn click(&self, click: Click) -> Response {
        let button = match click {
            Click::Left if self.open().is_some() => return Response::ToggleOpen,
            Click::Left => "left",
            Click::Right => "right",
            Click::Middle => "middle",
        };
        if self.running().is_none() {
            return Response::Nothing;
        }
        Response::Do(Action::Command(Invocation::with_arg(format!("bit.{}.mod_click", self.id), button)))
    }

    fn wheel(&self, steps: i32) -> Option<Action> {
        self.running()?;
        Some(Action::Command(Invocation::with_arg(format!("bit.{}.mod_wheel", self.id), steps.to_string())))
    }

    fn command(&mut self, name: &str, arg: Option<&str>) -> bool {
        let Ok(Input::Set(id, text)) = mods::input(name, arg) else { return false };
        let Some(control) = self.controls.get_mut(&id) else { return false };
        match control.value.read(&text) {
            Some(value) if value != control.value => {
                control.value = value;
                true
            }
            _ => false,
        }
    }

    fn live(&self) -> Option<Activity> {
        self.running()?.looks.live.as_ref().map(view::short)
    }

    fn take_peek(&mut self) -> Option<Activity> {
        self.peek.take()
    }

    fn glance(&self) -> Vec<Glance> {
        let tile = self.running().and_then(|state| state.looks.tile.as_ref());
        tile.into_iter()
            .map(|tile| {
                Glance::Tile(bit::Tile {
                    icon: tile.icon,
                    title: tile.title.clone(),
                    note: tile.note.clone(),
                    line: tile.line.clone(),
                    idle: tile.idle,
                    art: bit::Art::None,
                })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use mochi_core::mods::{Controls, Looks, Permissions, Said, parse};

    use super::*;

    fn bit(options: &str) -> Result<Box<dyn Bit>, OptionError> {
        let locale = mochi_core::time::LocaleNames::english();
        create(&toml::from_str(options).unwrap(), &BitContext { id: "my.builds", locale: &locale })
    }

    /// The Mod's looks after `line`, with its controls.
    fn state(status: Status, controls: &mut Controls, line: &str) -> Event {
        let mut looks = Looks::default();
        let allowed = Permissions { links: true, ..Permissions::default() };
        let Ok(Said::Look(change)) = parse(line, &allowed) else { panic!("{line}") };
        looks.apply(*change);
        controls.look(looks.open.as_ref());
        Event::Mod(State {
            bit: "my.builds".into(),
            title: "Builds".into(),
            status,
            looks: Arc::new(looks),
            controls: Arc::new(controls.shown.clone()),
        })
    }

    fn field(text: &str) -> String {
        format!(r#"{{"type":"look","open":{{"type":"input","id":"a.b","width":90,"label":"L","value":"{text}"}}}}"#)
    }

    /// The first text field's value and what typing in it runs.
    fn input(bit: &dyn Bit) -> (String, String) {
        let mut found = None;
        bit.open().unwrap().visit(&mut |node| {
            if let Node::Input { value, on_change, .. } = node {
                found = Some((value.clone(), on_change.clone()));
            }
        });
        found.unwrap()
    }

    #[test]
    fn checks_its_options() {
        let made = bit("mod = \"builds\"\noptions = { a = 1 }").unwrap();
        let need = Need::Mod { bit: "my.builds".into(), name: "builds".into(), options: "{\"a\":1}".into() };
        assert_eq!(made.needs(), [need]);
        assert!(bit("").is_err_and(|e| e.message.contains("set mod")));
        assert!(bit("mod = \"..\"").is_err_and(|e| e.key.as_deref() == Some("mod")));
        assert!(bit("mod = \"a\"\noptions = 1").is_err_and(|e| e.key.as_deref() == Some("options")));
        assert!(bit("mod = \"a\"\nsource = \"x\"").is_err());
    }

    #[test]
    fn what_the_user_types_shows_at_once_and_stays() {
        let mut bit = bit("mod = \"builds\"").unwrap();
        let mut controls = Controls::default();
        assert!(bit.update(&state(Status::Running, &mut controls, &field(""))));
        let (value, change) = input(bit.as_ref());
        assert_eq!(value, "");
        let name = change.strip_prefix("bit.").and_then(|rest| rest.rsplit_once('.')).unwrap();
        assert_eq!(name.0, "my.builds");
        assert!(bit.command(name.1, Some("two words ")));
        assert_eq!(input(bit.as_ref()).0, "two words ");
        // A look sent before the Mod heard of it says the old value.
        assert!(!bit.update(&state(Status::Running, &mut controls, &field(""))));
        assert_eq!(input(bit.as_ref()).0, "two words ");
        // The Mod means it when it says another.
        assert!(bit.update(&state(Status::Running, &mut controls, &field("new"))));
        assert_eq!(input(bit.as_ref()).0, "new");
    }

    #[test]
    fn says_how_a_mod_is_doing_while_it_shows_nothing() {
        let mut bit = bit("mod = \"builds\"").unwrap();
        let mut controls = Controls::default();
        assert_eq!(bit.closed().texts(), ["…"]);
        let nothing = r#"{"type":"look"}"#;
        assert!(bit.update(&state(Status::Waiting, &mut controls, nothing)));
        assert_eq!(bit.click(Click::Left), Response::ToggleOpen);
        assert_eq!(bit.click(Click::Right), Response::Nothing);
        assert_eq!(bit.open().unwrap().actions(), [Action::command("tune.open")]);
        assert!(bit.update(&state(Status::Off("it did not answer".into()), &mut controls, nothing)));
        assert!(bit.tooltip().unwrap().contains("did not answer"));
        assert!(bit.open().unwrap().actions().contains(&Action::command("bit.my.builds.mod_start")));
        assert!(bit.update(&state(Status::Running, &mut controls, nothing)));
        assert_eq!((bit.closed().texts(), bit.open()), (vec!["…"], None));
        let click = Action::Command(Invocation::with_arg("bit.my.builds.mod_click", "left"));
        assert_eq!(bit.click(Click::Left), Response::Do(click));
        assert!(!bit.update(&state(Status::Running, &mut controls, nothing)));
    }

    /// A Mod's button goes back to the Mod or opens a web page: it can never run a program.
    #[test]
    fn a_mods_buttons_only_tell_it_or_open_the_web() {
        let mut bit = bit("mod = \"builds\"").unwrap();
        let line = r#"{"type":"look","open":{"type":"row","children":[
            {"type":"button","id":"power.shutdown","content":"a"},{"type":"button","link":"https://x.test/","content":"b"},
            {"type":"list","items":[{"id":"cmd","content":"c"}]},{"type":"switch","id":"s","on":true,"label":"s"}]}}"#;
        bit.update(&state(Status::Running, &mut Controls::default(), &line.replace('\n', "")));
        for action in bit.open().unwrap().actions() {
            match action {
                Action::Open(link) => assert_eq!(link, "https://x.test/"),
                Action::Command(run) => assert!(run.name.starts_with("bit.my.builds.mod_"), "{run}"),
                Action::Run(line) => panic!("{line}"),
            }
        }
    }

    #[test]
    fn the_sample_shows_everything() {
        let locale = mochi_core::time::LocaleNames::english();
        let options = toml::from_str("mod = \"builds\"").unwrap();
        let mut bit = create(&options, &BitContext { id: "mod", locale: &locale }).unwrap();
        for event in (KIND.sample)() {
            assert!(bit.update(&event));
        }
        assert!(!bit.closed().texts().is_empty() && bit.open().is_some() && bit.live().is_some());
        assert_eq!((bit.glance().len(), bit.take_peek().is_some(), bit.take_peek().is_some()), (1, true, false));
    }
}
