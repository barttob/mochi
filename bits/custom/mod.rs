//! The custom Bit: text from a command, a file or a web address, shown through a template.

mod config;
mod logic;
mod view;

use mochi_core::command::Action;
use mochi_core::events::{Event, Need};
use mochi_ui::Node;

use crate::bit::{Activity, Bit, BitContext, Click, Kind, Level, Response};
use crate::options::{OptionError, Options};
use config::Config;

pub const KIND: Kind = Kind {
    name: "custom",
    summary: "Text from a command, a file or a web address, refreshed on a timer and shown through a template",
    create,
    sample: || vec![Event::Output { key: "custom".into(), result: Ok("VPN up\nWork network\n".into()) }],
};

fn create(options: &Options, ctx: &BitContext) -> Result<Box<dyn Bit>, OptionError> {
    Ok(Box::new(Custom {
        id: ctx.id.to_string(),
        config: Config::read(options)?,
        result: None,
        text: String::new(),
        peek: None,
    }))
}

struct Custom {
    id: String,
    config: Config,
    result: Option<Result<String, String>>,
    /// The closed look's text, rendered once per result, its lines joined into one.
    text: String,
    /// A changed text not yet handed to the Blob.
    peek: Option<Activity>,
}

impl Custom {
    fn output(&self) -> Option<&str> {
        self.result.as_ref()?.as_deref().ok()
    }
}

impl Bit for Custom {
    fn title(&self) -> String {
        self.config.title.clone().unwrap_or_else(|| {
            let mut chars = self.id.chars();
            chars.next().map(|first| first.to_uppercase().chain(chars).collect()).unwrap_or_default()
        })
    }

    fn needs(&self) -> Vec<Need> {
        vec![Need::Output { key: self.id.clone(), source: self.config.source.clone(), every_ms: self.config.every_ms }]
    }

    fn update(&mut self, event: &Event) -> bool {
        let Event::Output { key, result } = event else { return false };
        if *key != self.id || self.result.as_ref() == Some(result) {
            return false;
        }
        let before = self.result.as_ref().map(|_| self.text.clone());
        self.text = match result {
            Ok(output) => {
                let text = logic::render(&self.config.text, output, &logic::fields(output));
                text.lines().map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join("  ")
            }
            Err(_) => String::new(),
        };
        self.result = Some(result.clone());
        // The first result is how things are, not something that happened.
        if self.config.peek && before.is_some_and(|b| b != self.text) && !self.text.is_empty() {
            self.peek = Some(Activity { look: view::compact(self.config.icon, &self.text), level: Level::Alert });
        }
        true
    }

    fn live(&self) -> Option<Activity> {
        let shown = self.config.live && self.output().is_some() && !self.text.is_empty();
        shown.then(|| Activity { look: view::compact(self.config.icon, &self.text), level: Level::Running })
    }

    fn take_peek(&mut self) -> Option<Activity> {
        self.peek.take()
    }

    fn closed(&self) -> Node {
        match &self.result {
            None => view::waiting(self.config.icon),
            Some(Err(_)) => view::failed(),
            Some(Ok(_)) => view::closed(self.config.icon, &self.text),
        }
    }

    fn open(&self) -> Option<Node> {
        if !self.config.details {
            return None;
        }
        let error = self.result.as_ref().and_then(|r| r.as_ref().err()).map(String::as_str);
        Some(view::details(&self.id, &logic::first_lines(self.output().unwrap_or(""), 20), error))
    }

    fn tooltip(&self) -> Option<String> {
        match self.result.as_ref()? {
            Err(error) => Some(error.clone()),
            Ok(output) => {
                let text = match &self.config.tooltip {
                    Some(template) => logic::render(template, output, &logic::fields(output)),
                    None => logic::first_lines(output, 10).join("\n"),
                };
                (!text.trim().is_empty()).then_some(text)
            }
        }
    }

    fn click(&self, click: Click) -> Response {
        match click {
            Click::Left if self.config.details => Response::ToggleOpen,
            Click::Left => Response::Do(Action::command(format!("bit.{}.refresh", self.id))),
            _ => Response::Nothing,
        }
    }
}

#[cfg(test)]
mod tests {
    use mochi_core::events::Source;

    use super::*;

    fn bit(id: &str, options: &str) -> Box<dyn Bit> {
        let locale = mochi_core::time::LocaleNames::english();
        create(&toml::from_str(options).unwrap(), &BitContext { id, locale: &locale }).unwrap()
    }

    fn output(id: &str, result: Result<&str, &str>) -> Event {
        Event::Output { key: id.into(), result: result.map(String::from).map_err(String::from) }
    }

    #[test]
    fn needs_its_source() {
        let bit = bit("vpn", "source = \"vpn status\"\nevery = \"30s\"");
        assert_eq!(
            bit.needs(),
            [Need::Output { key: "vpn".into(), source: Source::Command("vpn status".into()), every_ms: 30_000 }]
        );
    }

    #[test]
    fn waits_then_shows_the_template() {
        let mut bit = bit("vpn", "source = \"x\"\ntext = \"{state} ({line2})\"\nicon = \"E774\"");
        assert_eq!(bit.closed().texts(), ["…"]);
        assert!(!bit.update(&output("other", Ok("state=down"))));
        assert!(bit.update(&output("vpn", Ok("state=up\nWork"))));
        assert!(!bit.update(&output("vpn", Ok("state=up\nWork"))));
        assert_eq!(bit.closed().texts(), ["up (Work)"]);
        assert_eq!(bit.tooltip().as_deref(), Some("state=up\nWork"));
        assert_eq!(bit.click(Click::Left), Response::Do(Action::command("bit.vpn.refresh")));
        assert!(bit.open().is_none());
    }

    #[test]
    fn shows_errors() {
        let mut bit = bit("vpn", "source = \"x\"\ndetails = true");
        assert!(bit.update(&output("vpn", Err("exit code 1"))));
        assert_eq!(bit.closed().texts(), ["error"]);
        assert_eq!(bit.tooltip().as_deref(), Some("exit code 1"));
        assert_eq!(bit.open().unwrap().texts(), ["exit code 1"]);
        assert_eq!(bit.click(Click::Left), Response::ToggleOpen);
    }

    #[test]
    fn live_and_peeks_in_the_blob() {
        let mut bit = bit("build", "source = \"x\"\nlive = true\npeek = true");
        assert_eq!(bit.title(), "Build");
        assert!(bit.update(&output("build", Ok("compiling"))));
        assert_eq!(bit.take_peek(), None, "the first result is not news");
        assert_eq!(bit.live().unwrap().look.texts(), ["compiling"]);
        assert!(bit.update(&output("build", Ok("done"))));
        let peek = bit.take_peek().unwrap();
        assert_eq!((peek.look.texts(), peek.level), (vec!["done"], Level::Alert));
        assert_eq!(bit.take_peek(), None, "a peek is handed out once");
        assert!(bit.update(&output("build", Ok(""))));
        assert_eq!((bit.live(), bit.take_peek()), (None, None));
        let quiet = self::bit("vpn", "source = \"x\"\ntitle = \"Work VPN\"");
        assert_eq!((quiet.title(), quiet.live()), ("Work VPN".into(), None));
    }

    #[test]
    fn sample_works_with_defaults() {
        let mut bit = bit("custom", "source = \"x\"");
        for event in (KIND.sample)() {
            assert!(bit.update(&event));
        }
        assert_eq!(bit.closed().texts(), ["VPN up  Work network"]);
    }
}
