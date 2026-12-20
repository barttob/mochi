//! The window Bit: the icon and title of the window in front, with controls for it when open.

mod config;
mod logic;
mod view;

use mochi_core::events::{Event, Need, WindowSummary};
use mochi_ui::Node;

use crate::bit::{Bit, BitContext, Click, Kind, Response};
use crate::options::{OptionError, Options};

pub const KIND: Kind = Kind {
    name: "window",
    summary: "The icon and title of the window in front, with buttons to minimise, maximise, pin or close it",
    create,
    sample: || {
        vec![Event::Foreground(Some(WindowSummary {
            id: 0x1_0042,
            title: "ROADMAP.md - mochi - Visual Studio Code".into(),
            app: "Code".into(),
            icon: None,
            maximised: true,
            topmost: false,
        }))]
    },
};

fn create(options: &Options, _ctx: &BitContext) -> Result<Box<dyn Bit>, OptionError> {
    config::read(options)?;
    Ok(Box::new(Window { window: None }))
}

struct Window {
    window: Option<WindowSummary>,
}

impl Bit for Window {
    fn title(&self) -> String {
        "Window".into()
    }

    fn needs(&self) -> Vec<Need> {
        vec![Need::Foreground]
    }

    fn update(&mut self, event: &Event) -> bool {
        match event {
            Event::Foreground(window) if *window != self.window => {
                self.window = window.clone();
                true
            }
            _ => false,
        }
    }

    fn closed(&self) -> Node {
        view::closed(self.window.as_ref())
    }

    fn open(&self) -> Option<Node> {
        self.window.as_ref().map(view::open)
    }

    fn tooltip(&self) -> Option<String> {
        Some(logic::tooltip(self.window.as_ref()))
    }

    fn click(&self, click: Click) -> Response {
        match (click, &self.window) {
            (Click::Left, Some(_)) => Response::ToggleOpen,
            (Click::Middle, Some(window)) => Response::Do(logic::action("close", window)),
            _ => Response::Nothing,
        }
    }
}

#[cfg(test)]
mod tests {
    use mochi_core::command::{Action, Invocation};

    use super::*;

    fn bit() -> Box<dyn Bit> {
        let locale = mochi_core::time::LocaleNames::english();
        create(&Options::new(), &BitContext { id: "window", locale: &locale }).unwrap()
    }

    #[test]
    fn shows_desktop_until_a_window_is_in_front() {
        let mut bit = bit();
        assert_eq!(bit.closed().texts(), ["Desktop"]);
        assert!(bit.open().is_none());
        assert!(!bit.update(&Event::Foreground(None)));
        for event in (KIND.sample)() {
            assert!(bit.update(&event));
            assert!(!bit.update(&event));
        }
        assert_eq!(bit.closed().texts(), ["ROADMAP.md - mochi - Visual Studio Code"]);
    }

    #[test]
    fn buttons_and_middle_click_carry_the_window_id() {
        let mut bit = bit();
        (KIND.sample)().iter().for_each(|e| _ = bit.update(e));
        let id = 0x1_0042.to_string();
        let expected: Vec<Action> = ["window.minimise", "window.maximise", "window.pin", "window.close"]
            .iter()
            .map(|name| Action::Command(Invocation::with_arg(*name, id.clone())))
            .collect();
        assert_eq!(bit.open().unwrap().actions(), expected);
        assert_eq!(bit.click(Click::Middle), Response::Do(expected[3].clone()));
    }

    #[test]
    fn controls_follow_size_and_pin_changes_without_repeating_the_app() {
        let mut bit = bit();
        let Event::Foreground(Some(mut window)) = (KIND.sample)().remove(0) else { unreachable!() };
        bit.update(&Event::Foreground(Some(window.clone())));
        let before = bit.open().unwrap();
        assert!(before.texts().contains(&"Restore") && before.texts().contains(&"Keep on top"));
        window.maximised = false;
        window.topmost = true;
        window.title.clear();
        bit.update(&Event::Foreground(Some(window)));
        let after = bit.open().unwrap();
        let texts = after.texts();
        assert_eq!(texts.iter().filter(|&&text| text == "Code").count(), 1);
        assert!(texts.contains(&"Maximise") && texts.contains(&"Unpin"));
        assert_eq!(bit.tooltip().as_deref(), Some("Code\nOn top"));
        assert_eq!(before.actions(), after.actions());
    }

    #[test]
    fn rejects_options() {
        let locale = mochi_core::time::LocaleNames::english();
        let options: Options = toml::from_str("x = 1").unwrap();
        let error = create(&options, &BitContext { id: "window", locale: &locale }).err().unwrap();
        assert_eq!(error.key.as_deref(), Some("x"));
    }
}
