//! The tray Bit: notification area icons on the Bar, the rest in Crumbs, and a way back to Windows' own tray.

mod config;
mod logic;
mod view;

use mochi_core::command::Action;
use mochi_core::events::{Event, Need, TrayIcon, TrayRule, TrayState};
use mochi_ui::Node;

use crate::bit::{Bit, BitContext, Click, Kind, Response};
use crate::options::{OptionError, Options};

pub const KIND: Kind = Kind {
    name: "tray",
    summary: "Notification area icons: chosen ones on the Bar, every one in Crumbs, or Windows' own tray",
    create,
    sample: || {
        let icon = |key: &str, tip: &str, app: &str, rule, recent| TrayIcon {
            key: key.into(),
            icon: None,
            tip: tip.into(),
            app: app.into(),
            own_popup: false,
            rule,
            recent,
        };
        vec![Event::Tray(TrayState {
            icons: vec![
                icon(
                    "{7820ae76-23e3-4229-82c1-e41cb67d5b9c}",
                    "Network\nInternet access",
                    "Explorer",
                    TrayRule::Always,
                    false,
                ),
                icon(
                    "c:\\users\\bt\\appdata\\local\\discord\\discord.exe 1",
                    "Discord",
                    "Discord",
                    TrayRule::Active,
                    true,
                ),
                icon(
                    "c:\\program files\\onedrive\\onedrive.exe 2",
                    "OneDrive\nUp to date",
                    "OneDrive",
                    TrayRule::Active,
                    false,
                ),
                icon("c:\\program files\\steam\\steam.exe 1", "", "Steam", TrayRule::Never, false),
                icon(
                    "{a1b2c3d4-0000-4000-8000-000000000001}",
                    "Safely Remove Hardware",
                    "Explorer",
                    TrayRule::Never,
                    true,
                ),
            ],
            windows_tray: false,
        })]
    },
};

fn create(options: &Options, ctx: &BitContext) -> Result<Box<dyn Bit>, OptionError> {
    config::read(options)?;
    Ok(Box::new(Tray { id: ctx.id.to_string(), state: TrayState::default(), search: String::new() }))
}

struct Tray {
    id: String,
    state: TrayState,
    /// Crumbs' search field's text.
    search: String,
}

impl Tray {
    /// The icon an item key names, and whether the item is in Crumbs rather than on the Bar.
    fn icon(&self, key: &str) -> Option<(&TrayIcon, bool)> {
        let (key, in_crumbs) = match key.strip_prefix(logic::IN_CRUMBS) {
            Some(key) => (key, true),
            None => (key, false),
        };
        self.state.icons.iter().find(|i| i.key == key).map(|i| (i, in_crumbs))
    }
}

impl Bit for Tray {
    fn title(&self) -> String {
        "Tray".into()
    }

    fn needs(&self) -> Vec<Need> {
        vec![Need::Tray]
    }

    fn update(&mut self, event: &Event) -> bool {
        match event {
            Event::Tray(state) if *state != self.state => {
                self.state = state.clone();
                true
            }
            // Crumbs opens with an empty search.
            Event::Command(invocation) if invocation.name == format!("bit.{}.open", self.id) => {
                !std::mem::take(&mut self.search).is_empty()
            }
            _ => false,
        }
    }

    fn closed(&self) -> Node {
        view::closed(&self.state)
    }

    fn open(&self) -> Option<Node> {
        Some(view::open(&self.id, &self.search, &self.state))
    }

    fn command(&mut self, name: &str, arg: Option<&str>) -> bool {
        match name {
            "search" => {
                let text = arg.unwrap_or_default();
                let changed = self.search != text;
                if changed {
                    self.search = text.to_string();
                }
                changed
            }
            _ => false,
        }
    }

    fn item_click(&self, key: &str, click: Click) -> Response {
        match (key, click) {
            (logic::CRUMBS, Click::Left) => Response::ToggleOpen,
            (logic::WINDOWS_TRAY, Click::Left) => Response::Do(Action::command("tray.mochi")),
            _ => match self.icon(key) {
                Some((icon, _)) => logic::click(&icon.key, click),
                None => Response::Nothing,
            },
        }
    }

    fn item_peek(&self, key: &str) -> Option<Node> {
        match key {
            logic::CRUMBS => Some(Node::text("Crumbs: every tray icon").into()),
            logic::WINDOWS_TRAY => Some(view::windows_tray_peek()),
            _ => self.icon(key).filter(|(i, _)| !i.own_popup).map(|(i, _)| view::peek(i)),
        }
    }

    fn item_hover(&self, key: &str, resting: bool) -> Option<Action> {
        self.icon(key).map(|(icon, _)| logic::hover(&icon.key, resting))
    }

    fn item_moved(&self, key: &str, to: usize) -> Option<Action> {
        let (icon, in_crumbs) = self.icon(key)?;
        let shown = if in_crumbs { logic::found(&self.state, &self.search) } else { logic::bar_icons(&self.state) };
        logic::moved(&self.state, &shown, &icon.key, to)
    }
}

#[cfg(test)]
mod tests {
    use mochi_core::command::Invocation;

    use super::*;

    const DISCORD: &str = "c:\\users\\bt\\appdata\\local\\discord\\discord.exe 1";
    const STEAM: &str = "c:\\program files\\steam\\steam.exe 1";

    fn bit() -> Box<dyn Bit> {
        let locale = mochi_core::time::LocaleNames::english();
        create(&Options::new(), &BitContext { id: "tray", locale: &locale }).unwrap()
    }

    fn sample() -> TrayState {
        match (KIND.sample)().remove(0) {
            Event::Tray(state) => state,
            _ => unreachable!(),
        }
    }

    fn with(state: TrayState) -> Box<dyn Bit> {
        let mut bit = bit();
        let event = Event::Tray(state);
        assert!(bit.update(&event));
        assert!(!bit.update(&event));
        bit
    }

    fn command(name: &str, arg: &str) -> Action {
        Action::Command(Invocation::with_arg(name, arg))
    }

    fn item_keys(node: &Node) -> Vec<String> {
        let mut out = Vec::new();
        fn walk(node: &Node, out: &mut Vec<String>) {
            match node {
                Node::Item { key, .. } => out.push(key.clone()),
                Node::Row { children, .. } | Node::Column { children, .. } => {
                    children.iter().for_each(|c| walk(c, out))
                }
                _ => {}
            }
        }
        walk(node, &mut out);
        out
    }

    #[test]
    fn needs_the_tray_and_has_no_options() {
        assert_eq!(bit().needs(), [Need::Tray]);
        let locale = mochi_core::time::LocaleNames::english();
        let options = toml::from_str("size = 3").unwrap();
        assert_eq!(
            create(&options, &BitContext { id: "tray", locale: &locale }).err().unwrap().key,
            Some("size".into())
        );
    }

    #[test]
    fn bar_shows_chosen_icons_then_the_chevron() {
        assert_eq!(item_keys(&bit().closed()), ["crumbs"]);
        let bit = with(sample());
        assert_eq!(item_keys(&bit.closed()), ["{7820ae76-23e3-4229-82c1-e41cb67d5b9c}", DISCORD, "crumbs"]);
        assert_eq!(bit.item_click("crumbs", Click::Left), Response::ToggleOpen);
        assert_eq!(
            bit.item_click(DISCORD, Click::Right),
            Response::Do(command("tray.click", &format!("right {DISCORD}")))
        );
        assert_eq!(bit.item_click("gone", Click::Left), Response::Nothing);
        assert_eq!(bit.item_hover(DISCORD, true), Some(command("tray.hover", &format!("on {DISCORD}"))));
        // Discord to the front of the Bar.
        assert_eq!(bit.item_moved(DISCORD, 0), Some(command("tray.move", &format!("1 {DISCORD}"))));
    }

    #[test]
    fn peeks_show_tips_unless_the_app_has_its_own() {
        let mut state = sample();
        state.icons[1].own_popup = true;
        let bit = with(state);
        assert_eq!(
            bit.item_peek("{7820ae76-23e3-4229-82c1-e41cb67d5b9c}").unwrap().texts(),
            ["Network", "Internet access"]
        );
        assert_eq!(bit.item_peek(STEAM).unwrap().texts(), ["Steam"]);
        assert!(bit.item_peek(DISCORD).is_none());
        assert!(bit.item_peek("crumbs").is_some());
    }

    #[test]
    fn windows_tray_shows_one_item_and_a_way_back() {
        let bit = with(TrayState { windows_tray: true, ..sample() });
        assert_eq!(item_keys(&bit.closed()), ["windows-tray"]);
        assert_eq!(bit.item_click("windows-tray", Click::Left), Response::Do(Action::command("tray.mochi")));
        assert!(bit.item_peek("windows-tray").is_some());
        assert_eq!(bit.open().unwrap().actions(), [Action::command("tray.mochi")]);
    }

    #[test]
    fn crumbs_lists_every_icon_with_its_rule() {
        let bit = with(sample());
        let open = bit.open().unwrap();
        let keys = item_keys(&open);
        assert_eq!(keys.len(), 5);
        assert_eq!(keys[3], format!("crumbs|{STEAM}"));
        let actions = open.actions();
        assert_eq!(actions[0], Action::command("bit.tray.search"));
        assert_eq!(actions.last(), Some(&Action::command("tray.windows")));
        // Steam's row: its rules, then up and down.
        let steam = &actions[1 + 3 * 5..1 + 4 * 5];
        assert_eq!(
            steam,
            [
                command("tray.rule", &format!("always {STEAM}")),
                command("tray.rule", &format!("active {STEAM}")),
                command("tray.rule", &format!("never {STEAM}")),
                command("tray.move", &format!("3 {STEAM}")),
                command("tray.move", &format!("5 {STEAM}")),
            ]
        );
        // Icons in Crumbs click and peek like on the Bar.
        let in_crumbs = format!("crumbs|{STEAM}");
        assert_eq!(
            bit.item_click(&in_crumbs, Click::Left),
            Response::Do(command("tray.click", &format!("left {STEAM}")))
        );
        assert_eq!(bit.item_peek(&in_crumbs).unwrap().texts(), ["Steam"]);
    }

    #[test]
    fn search_filters_crumbs_and_resets_on_open() {
        let mut bit = with(sample());
        assert!(bit.command("search", Some("STEAM")));
        assert!(!bit.command("search", Some("STEAM")));
        assert_eq!(item_keys(&bit.open().unwrap()), [format!("crumbs|{STEAM}")]);
        // A drag in Crumbs maps through what it shows: Steam onto itself stays.
        assert_eq!(bit.item_moved(&format!("crumbs|{STEAM}"), 0), None);
        assert!(bit.command("search", Some("zzz")));
        assert!(bit.open().unwrap().texts().contains(&"No icon matches"));
        assert!(bit.update(&Event::Command(Invocation::new("bit.tray.open"))));
        assert!(!bit.update(&Event::Command(Invocation::new("bit.tray.open"))));
        assert_eq!(item_keys(&bit.open().unwrap()).len(), 5);
        assert!(!bit.command("other", None));
    }
}
