//! Turns mochi.toml's Bars, Blob and `[bit.<id>]` tables into Bit specs, checking every Bit's options before any is
//! used.

use std::collections::BTreeMap;

use mochi_core::command::{Action, Invocation};
use mochi_core::config::{Config, ConfigError};
use mochi_core::time::LocaleNames;

use crate::KINDS;
use crate::bit::{Bit, BitContext, Kind};
use crate::options::{OptionError, Options};

/// Click and wheel actions set in mochi.toml, which win over the Bit's own.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Overrides {
    pub left: Option<Action>,
    pub right: Option<Action>,
    pub middle: Option<Action>,
    pub wheel_up: Option<Action>,
    pub wheel_down: Option<Action>,
}

const OVERRIDE_KEYS: [&str; 5] = ["on_click", "on_right_click", "on_middle_click", "on_wheel_up", "on_wheel_down"];

/// Everything needed to create one Bit, any number of times (once per Bar showing it).
#[derive(Clone)]
pub struct Spec {
    pub id: String,
    pub kind: &'static Kind,
    pub options: Options,
    pub overrides: Overrides,
}

impl std::fmt::Debug for Spec {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Spec").field("id", &self.id).field("kind", &self.kind.name).finish_non_exhaustive()
    }
}

impl Spec {
    /// Creates the Bit. Specs from `resolve` have been created once already, so this only fails if a Bit's
    /// `create` is not repeatable.
    pub fn create(&self, locale: &LocaleNames) -> Result<Box<dyn Bit>, OptionError> {
        (self.kind.create)(&self.options, &BitContext { id: &self.id, locale })
    }
}

pub fn kind(name: &str) -> Option<&'static Kind> {
    KINDS.iter().find(|k| k.name == name)
}

fn kind_names() -> String {
    KINDS.iter().map(|k| k.name).collect::<Vec<_>>().join(", ")
}

/// Specs for every Bit placed on a Bar, used by the Blob, or configured in a `[bit.<id>]` table, keyed by id.
pub fn resolve(config: &Config, text: &str, locale: &LocaleNames) -> Result<BTreeMap<String, Spec>, ConfigError> {
    let mut specs = BTreeMap::new();
    let placed = || {
        let blob = config.has_blob().then(|| config.blob.bit_ids()).into_iter().flatten();
        config.bar.values().flat_map(|bar| bar.bit_ids()).chain(blob)
    };
    // These services own one file and publish one shared state, even when several Bit ids show it.
    // Compare resolved needs, not raw tables: explicit defaults and different looks are fine.
    let mut shared = BTreeMap::new();
    let mut check = |spec: &Spec, offset| {
        let at = |message| ConfigError::at(text, offset, message);
        let bit = spec.create(locale).map_err(|error| at(format!("[bit.{}] {error}", spec.id)))?;
        let options = match spec.kind.name {
            "clipboard" => "keep, secrets and save",
            "pings" => "keep and save",
            "tasks" => "numbers and progress",
            "notes" => "folder",
            "capture" => "folder and copy",
            "wallpapers" => "folder, every and shuffle",
            "mirror" => "camera and flip",
            _ => return Ok(()),
        };
        if placed().any(|id| id.get_ref() == &spec.id) {
            let needs = [bit.needs(), bit.open_needs()].concat();
            if let Some((other, first)) = shared.get(spec.kind.name) {
                if first != &needs {
                    return Err(at(format!(
                        "{} and {other} share the {} service; set the same {options} for both",
                        spec.id, spec.kind.name
                    )));
                }
            } else {
                shared.insert(spec.kind.name, (spec.id.clone(), needs));
            }
        }
        Ok(())
    };
    for (id, table) in &config.bit {
        let at = |message: String| ConfigError::at(text, table.span().start, format!("[bit.{id}] {message}"));
        let mut options = table.get_ref().clone();
        let kind_name = match options.remove("type") {
            Some(toml::Value::String(name)) => name,
            Some(_) => return Err(at("type: must be text in quotes".into())),
            None => id.clone(),
        };
        let kind = kind(&kind_name)
            .ok_or_else(|| at(format!("there is no Bit kind \"{kind_name}\"; set type to one of {}", kind_names())))?;
        let mut overrides = Overrides::default();
        for key in OVERRIDE_KEYS {
            let action = match options.remove(key) {
                None => continue,
                Some(toml::Value::String(s)) => Action::parse(&s),
                Some(_) => return Err(at(format!("{key}: must be text in quotes"))),
            };
            let slot = match key {
                "on_click" => &mut overrides.left,
                "on_right_click" => &mut overrides.right,
                "on_middle_click" => &mut overrides.middle,
                "on_wheel_up" => &mut overrides.wheel_up,
                _ => &mut overrides.wheel_down,
            };
            *slot = Some(action);
        }
        let spec = Spec { id: id.clone(), kind, options, overrides };
        check(&spec, table.span().start)?;
        specs.insert(id.clone(), spec);
    }

    for id in placed() {
        let name = id.get_ref();
        if specs.contains_key(name) {
            continue;
        }
        let kind = kind(name).ok_or_else(|| {
            ConfigError::at(
                text,
                id.span().start,
                format!("there is no Bit \"{name}\"; use one of {} or add a [bit.{name}] table", kind_names()),
            )
        })?;
        let spec = Spec { id: name.clone(), kind, options: Options::new(), overrides: Overrides::default() };
        check(&spec, id.span().start)?;
        specs.insert(name.clone(), spec);
    }

    for id in config.bar.values().flat_map(|bar| bar.bit_ids()) {
        if specs.get(id.get_ref()).is_some_and(|spec| spec.kind.name == "home") {
            let message = format!("\"{}\" is a tab for the Blob; for the time on a Bar use \"clock\"", id.get_ref());
            return Err(ConfigError::at(text, id.span().start, message));
        }
    }

    for (command, shortcut) in config.keys.iter().filter(|(_, shortcut)| !shortcut.get_ref().is_empty()) {
        let invocation = Invocation::parse(command);
        if let Some(id) = invocation.name.strip_prefix("bit.").and_then(|rest| rest.rsplit_once('.')).map(|(id, _)| id)
            && !specs.contains_key(id)
        {
            return Err(ConfigError::at(text, shortcut.span().start, format!("'{command}' names no Bit in use")));
        }
    }
    Ok(specs)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(text: &str) -> Result<BTreeMap<String, Spec>, ConfigError> {
        let config = Config::parse(text).unwrap();
        resolve(&config, text, &LocaleNames::english())
    }

    #[test]
    fn default_bar_and_blob_resolve_to_their_bits() {
        let specs = run("").unwrap();
        assert_eq!(
            specs.keys().map(String::as_str).collect::<Vec<_>>(),
            [
                "calendar",
                "clipboard",
                "clock",
                "home",
                "launcher",
                "media",
                "pocket",
                "status",
                "system",
                "tasks",
                "timers",
                "tray"
            ]
        );
    }

    #[test]
    fn custom_bits_and_overrides() {
        let text = "[bar.main]\nright = [\"vpn\", \"clock\"]\n[bit.vpn]\ntype = \"custom\"\nsource = \"echo up\"\non_click = \"bit.vpn.refresh\"\n[bit.clock]\non_right_click = \"ms-settings:dateandtime\"\n";
        let specs = run(text).unwrap();
        assert_eq!(specs["vpn"].kind.name, "custom");
        assert_eq!(specs["vpn"].overrides.left, Some(Action::command("bit.vpn.refresh")));
        assert!(!specs["vpn"].options.contains_key("on_click"));
        assert_eq!(specs["clock"].overrides.right, Some(Action::Open("ms-settings:dateandtime".into())));
    }

    #[test]
    fn errors_point_at_the_mistake() {
        let error = run("[bar.main]\nleft = [\"window\",\n  \"rocket\"]\n").unwrap_err();
        assert_eq!(error.line, 3, "{error}");
        assert!(error.message.contains("no Bit \"rocket\""), "{error}");

        let error = run("[bar.main]\nright = [\"vpn\"]\n\n[bit.vpn]\ntype = \"vpn\"\n").unwrap_err();
        assert_eq!(error.line, 4, "{error}");
        assert!(error.message.contains("no Bit kind \"vpn\""), "{error}");

        let error = run("[bar.main]\nright = [\"clock\",\n \"home\"]\n").unwrap_err();
        assert_eq!(error.line, 3, "{error}");
        assert!(error.message.contains("a tab for the Blob"), "{error}");

        let error = run("[bit.clock]\non_click = 5\n").unwrap_err();
        assert!(error.message.contains("on_click: must be text"), "{error}");

        let error = run("[keys]\n\"bit.vpn.refresh\" = \"Win+Alt+V\"\n").unwrap_err();
        assert_eq!(error.line, 2, "{error}");
        assert!(run("[keys]\n\"bit.vpn.refresh\" = \"\"\n").is_ok(), "\"\" is no shortcut");

        let error = run("[blob]\nbits = [\"media\",\n \"rocket\"]\n").unwrap_err();
        assert_eq!(error.line, 3, "{error}");
        assert!(error.message.contains("no Bit \"rocket\""), "{error}");
    }

    #[test]
    fn placed_aliases_cannot_start_competing_writers() {
        for (kind, setting) in [
            ("clipboard", "secrets = \"encrypt\""),
            ("clipboard", "keep = 1"),
            ("pings", "save = true"),
            ("tasks", "numbers = false"),
        ] {
            let text = format!(
                "[bar.main]\nleft = [\"other\"]\n[blob]\nbits = [\"{kind}\"]\n[bit.other]\ntype = \"{kind}\"\n{setting}"
            );
            let error = run(&text).unwrap_err();
            assert!(error.message.contains("other") && error.message.contains(kind), "{error}");
        }

        let text = "[bar.main]\nleft = [\"pings\", \"other\"]\n[bit.other]\ntype = \"pings\"\n\
                    keep = 100\nquiet_in_focus = false\n[bit.unused]\ntype = \"pings\"\nsave = true";
        assert!(run(text).is_ok());
    }

    #[test]
    fn blob_bits_count_only_with_the_blob_on_a_bar() {
        let specs = run(
            "[bar.main]\ncentre = [\"blob\"]\nright = []\nleft = []\n[blob]\nbits = [\"system\"]\nrest = \"clock\"\n",
        )
        .unwrap();
        assert_eq!(specs.keys().map(String::as_str).collect::<Vec<_>>(), ["clock", "system"]);
        let specs = run("[bar.main]\ncentre = []\nright = []\nleft = []\n[blob]\nbits = [\"rocket\"]\n").unwrap();
        assert!(specs.is_empty(), "an unused [blob] creates nothing");
    }
}
