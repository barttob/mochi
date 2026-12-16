//! The clipboard Bit: a searchable history of copied text with pins; password managers' copies skipped or hidden.

mod config;
mod logic;
mod view;

use mochi_core::events::{ClipEntry, Event, Need};
use mochi_core::time::LocalTime;
use mochi_ui::Node;

use crate::bit::{Bit, BitContext, Kind};
use crate::options::{OptionError, Options};

pub const KIND: Kind = Kind {
    name: "clipboard",
    summary: "A searchable history of copied text with pins; password managers' copies skipped or kept encrypted",
    create,
    sample: || {
        let at = |hour, minute| LocalTime {
            year: 2026,
            month: 12,
            day: 16,
            weekday: 3,
            hour,
            minute,
            ..LocalTime::default()
        };
        let entry =
            |id, text: &str, secret, pinned, copied| ClipEntry { id, text: text.into(), secret, pinned, copied };
        vec![Event::Clipboard(vec![
            entry(5, "cargo test -p mochi-bits clipboard", false, false, at(16, 42)),
            entry(4, "", true, false, at(16, 30)),
            entry(3, "https://github.com/rust-lang/rust/issues", false, false, at(15, 8)),
            entry(2, "Meeting notes\n- ship the Blob\n- clipboard history", false, false, at(11, 15)),
            entry(1, "bt@example.com", false, true, at(9, 2)),
        ])]
    },
};

fn create(options: &Options, ctx: &BitContext) -> Result<Box<dyn Bit>, OptionError> {
    let config = config::Config::read(options)?;
    Ok(Box::new(Clipboard { id: ctx.id.to_string(), config, entries: Vec::new(), search: String::new() }))
}

struct Clipboard {
    id: String,
    config: config::Config,
    /// Newest first, as the service sends them.
    entries: Vec<ClipEntry>,
    search: String,
}

impl Bit for Clipboard {
    fn title(&self) -> String {
        "Clipboard".into()
    }

    fn needs(&self) -> Vec<Need> {
        let config::Config { keep, secrets, save } = self.config;
        vec![Need::Clipboard { keep, secrets, save }]
    }

    fn update(&mut self, event: &Event) -> bool {
        match event {
            Event::Clipboard(entries) if *entries != self.entries => {
                self.entries = entries.clone();
                true
            }
            // Opening starts with a fresh search.
            Event::Command(invocation) if invocation.name == format!("bit.{}.open", self.id) => {
                !std::mem::take(&mut self.search).is_empty()
            }
            _ => false,
        }
    }

    fn closed(&self) -> Node {
        view::closed()
    }

    fn open(&self) -> Option<Node> {
        Some(view::open(&self.id, &self.search, &self.entries))
    }

    fn command(&mut self, name: &str, arg: Option<&str>) -> bool {
        match name {
            "search" => {
                let search = arg.unwrap_or_default();
                let changed = self.search != search;
                if changed {
                    self.search = search.to_string();
                }
                changed
            }
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use mochi_core::command::{Action, Invocation};
    use mochi_core::events::Secrets;

    use super::*;

    fn bit(options: &str) -> Box<dyn Bit> {
        let locale = mochi_core::time::LocaleNames::english();
        create(&toml::from_str(options).unwrap(), &BitContext { id: "clip", locale: &locale }).unwrap()
    }

    fn sampled() -> Box<dyn Bit> {
        let mut bit = bit("");
        let events = (KIND.sample)();
        assert!(bit.update(&events[0]));
        assert!(!bit.update(&events[0]));
        bit
    }

    fn command(name: &str, id: u64) -> Action {
        Action::Command(Invocation::with_arg(name, id.to_string()))
    }

    #[test]
    fn needs_its_options() {
        assert_eq!(bit("").needs(), [Need::Clipboard { keep: 50, secrets: Secrets::Skip, save: false }]);
        let needs = bit("keep = 10\nsecrets = \"encrypt\"\nsave = true").needs();
        assert_eq!(needs, [Need::Clipboard { keep: 10, secrets: Secrets::Encrypt, save: true }]);
        assert_eq!(bit("").title(), "Clipboard");
    }

    #[test]
    fn closed_is_only_the_icon() {
        let closed = sampled().closed();
        assert!(closed.texts().is_empty() && closed.actions().is_empty());
        assert_eq!(closed, Node::icon(mochi_ui::glyph::CLIPBOARD));
    }

    #[test]
    fn open_lists_pinned_first_and_hides_secrets() {
        let open = sampled().open().unwrap();
        let texts = open.texts();
        assert_eq!(texts[0], "Clear");
        assert_eq!(texts[1..3], ["09:02", "bt@example.com"]);
        assert!(texts.contains(&view::HIDDEN) && texts.contains(&"Meeting notes"));
        assert!(!texts.iter().any(|t| t.contains("ship the Blob")));
        let actions = open.actions();
        assert_eq!(actions[..2], [Action::command("bit.clip.search"), Action::command("clipboard.clear")]);
        assert_eq!(
            actions[2..5],
            [command("clipboard.unpin", 1), command("clipboard.remove", 1), command("clipboard.copy", 1)]
        );
        assert_eq!(actions[5], command("clipboard.pin", 5));
    }

    #[test]
    fn search_filters_and_resets_on_open() {
        let mut bit = sampled();
        assert!(bit.command("search", Some("MEETING")));
        assert!(!bit.command("search", Some("MEETING")));
        let open = bit.open().unwrap();
        assert!(open.texts().contains(&"Meeting notes") && !open.texts().contains(&view::HIDDEN));
        assert!(bit.command("search", Some("zzz")));
        assert!(bit.open().unwrap().texts().contains(&"Nothing matches"));
        assert!(bit.update(&Event::Command(Invocation::new("bit.clip.open"))));
        assert!(bit.open().unwrap().texts().contains(&view::HIDDEN));
        assert!(!bit.command("other", None));
    }

    #[test]
    fn says_how_many_more_match() {
        let mut bit = bit("");
        let entries = (1..=15)
            .rev()
            .map(|id| ClipEntry {
                id,
                text: format!("entry {id}"),
                secret: false,
                pinned: false,
                copied: LocalTime::default(),
            })
            .collect();
        bit.update(&Event::Clipboard(entries));
        assert_eq!(bit.open().unwrap().texts().last(), Some(&"3 more · search to find them"));
        bit.command("search", Some("entry 1"));
        assert_eq!(bit.open().unwrap().texts().last(), Some(&"entry 1"));
    }

    #[test]
    fn empty_history() {
        let open = bit("").open().unwrap();
        assert_eq!(open.texts(), ["Nothing copied yet"]);
        assert_eq!(open.actions(), [Action::command("bit.clip.search")]);
    }
}
