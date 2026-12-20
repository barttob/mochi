//! The tasks Bit: the taskbar's app buttons, with pins, badges, progress, previews and jump lists.

mod config;
mod logic;
mod view;

use mochi_core::command::Action;
use mochi_core::events::{
    Event, IconRef, JumpList, Need, ProgressState, TaskApp, TaskProgress, TaskWindow, TasksState,
};
use mochi_ui::Node;

use crate::bit::{Bit, BitContext, Click, Kind, Response};
use crate::options::{OptionError, Options};

pub const KIND: Kind = Kind {
    name: "tasks",
    summary: "The taskbar's apps: pins, open windows with previews, badges, progress and jump lists, Win+1 to Win+0",
    create,
    sample: || {
        let window = |id: isize, title: &str| TaskWindow {
            id,
            title: title.into(),
            icon: None,
            active: false,
            minimised: false,
            flashing: false,
            progress: None,
            badge: None,
        };
        let app = |key: &str, name: &str, pinned, windows| TaskApp {
            key: key.into(),
            name: name.into(),
            icon: None,
            pinned,
            windows,
        };
        vec![Event::Tasks(TasksState {
            apps: vec![
                app("Microsoft.WindowsTerminal_8wekyb3d8bbwe!App", "Terminal", true, vec![]),
                app(
                    "c:\\program files\\microsoft vs code\\code.exe",
                    "Visual Studio Code",
                    true,
                    vec![
                        TaskWindow { active: true, ..window(0x1_0042, "ROADMAP.md - mochi - Visual Studio Code") },
                        window(0x1_0044, "notes.md - Visual Studio Code"),
                    ],
                ),
                app(
                    "Microsoft.Windows.Explorer",
                    "File Explorer",
                    true,
                    vec![TaskWindow {
                        progress: Some(TaskProgress { state: ProgressState::Normal, value: 0.6 }),
                        ..window(0x1_0050, "Copying 3 items")
                    }],
                ),
                app(
                    "c:\\users\\bt\\appdata\\local\\discord\\discord.exe",
                    "Discord",
                    false,
                    vec![TaskWindow {
                        flashing: true,
                        badge: Some((IconRef::borrowed(0), "2 unread".into())),
                        ..window(0x1_0060, "#general - Discord")
                    }],
                ),
                app(
                    "c:\\windows\\system32\\notepad.exe",
                    "Notepad",
                    false,
                    vec![window(0x1_0070, "todo.txt - Notepad")],
                ),
            ],
        })]
    },
};

fn create(options: &Options, _ctx: &BitContext) -> Result<Box<dyn Bit>, OptionError> {
    let config = config::Config::read(options)?;
    Ok(Box::new(Tasks { config, state: TasksState::default(), jump: None }))
}

struct Tasks {
    config: config::Config,
    state: TasksState,
    /// The last jump list a service sent; the menu shows it while it belongs to its app.
    jump: Option<JumpList>,
}

impl Tasks {
    fn app(&self, key: &str) -> Option<&TaskApp> {
        self.state.apps.iter().find(|a| a.key == key)
    }
}

impl Bit for Tasks {
    fn title(&self) -> String {
        "Tasks".into()
    }

    fn needs(&self) -> Vec<Need> {
        vec![Need::Tasks { numbers: self.config.numbers, progress: self.config.progress }]
    }

    fn update(&mut self, event: &Event) -> bool {
        match event {
            Event::Tasks(state) if *state != self.state => {
                self.state = state.clone();
                true
            }
            Event::JumpList(list) if self.jump.as_ref() != Some(list) => {
                self.jump = Some(list.clone());
                true
            }
            _ => false,
        }
    }

    fn closed(&self) -> Node {
        view::closed(&self.state, self.config.labels)
    }

    fn item_click(&self, key: &str, click: Click) -> Response {
        match self.app(key) {
            Some(app) => logic::click(app, click),
            None => Response::Nothing,
        }
    }

    fn item_look(&self, key: &str) -> Option<Node> {
        if let Some(app) = key.strip_prefix(logic::WINDOWS).and_then(|k| self.app(k)) {
            return (!app.windows.is_empty()).then(|| view::windows(app));
        }
        let app = key.strip_prefix(logic::MENU).and_then(|k| self.app(k))?;
        Some(view::menu(app, self.jump.as_ref()))
    }

    fn item_peek(&self, key: &str) -> Option<Node> {
        self.app(key).map(view::peek)
    }

    fn item_moved(&self, key: &str, to: usize) -> Option<Action> {
        self.app(key).map(|app| logic::moved(&app.key, to))
    }
}

#[cfg(test)]
mod tests {
    use mochi_core::command::Invocation;
    use mochi_core::events::{JumpCategory, JumpItem};
    use mochi_ui::ItemState;
    use mochi_ui::Tone;

    use super::*;

    const CODE: &str = "c:\\program files\\microsoft vs code\\code.exe";

    fn bit(text: &str) -> Box<dyn Bit> {
        let locale = mochi_core::time::LocaleNames::english();
        create(&toml::from_str(text).unwrap(), &BitContext { id: "tasks", locale: &locale }).unwrap()
    }

    fn sampled() -> Box<dyn Bit> {
        let mut bit = bit("");
        for event in (KIND.sample)() {
            assert!(bit.update(&event));
            assert!(!bit.update(&event));
        }
        bit
    }

    fn command(name: &str, arg: &str) -> Action {
        Action::Command(Invocation::with_arg(name, arg))
    }

    /// Each item's key and state, in order.
    fn items(node: &Node) -> Vec<(String, ItemState)> {
        match node {
            Node::Row { children, .. } => children
                .iter()
                .filter_map(|c| match c {
                    Node::Item { key, state, .. } => Some((key.clone(), *state)),
                    _ => None,
                })
                .collect(),
            _ => panic!("the closed look is a row"),
        }
    }

    fn jump_list(app: &str) -> JumpList {
        let item = |id, title: &str| JumpItem { id, title: title.into(), icon: None };
        JumpList {
            app: app.into(),
            categories: vec![
                JumpCategory { name: "Tasks".into(), items: vec![item(1, "New window")] },
                JumpCategory { name: "Empty".into(), items: vec![] },
                JumpCategory { name: "Recent".into(), items: vec![item(2, "D:\\DEV\\mochi")] },
            ],
        }
    }

    #[test]
    fn needs_follow_the_options() {
        assert_eq!(bit("").needs(), [Need::Tasks { numbers: true, progress: true }]);
        assert_eq!(bit("numbers = false\nprogress = false").needs(), [Need::Tasks { numbers: false, progress: false }]);
    }

    #[test]
    fn closed_shows_every_app_in_order_with_its_state() {
        let closed = sampled().closed();
        let states: Vec<ItemState> = items(&closed).into_iter().map(|(_, s)| s).collect();
        use ItemState::*;
        assert_eq!(states, [Plain, Active, Plain, Attention, Plain]);
        assert_eq!(items(&closed)[1].0, CODE);
        assert!(closed.texts().is_empty(), "icons only without labels");
        let labelled = {
            let mut bit = bit("labels = true");
            (KIND.sample)().iter().for_each(|e| _ = bit.update(e));
            bit.closed()
        };
        assert_eq!(labelled.texts()[0], "ROADMAP.md - mochi - Visual Studio Code");
        assert_eq!(labelled.texts().len(), 4, "a title for each running app");
    }

    #[test]
    fn progress_shows_under_the_icon() {
        let closed = sampled().closed();
        let mut bars = Vec::new();
        fn walk(node: &Node, out: &mut Vec<(f32, Tone)>) {
            match node {
                Node::Progress { value, tone, .. } => out.push((*value, *tone)),
                Node::Row { children, .. } | Node::Column { children, .. } => {
                    children.iter().for_each(|c| walk(c, out))
                }
                Node::Item { content, .. } => walk(content, out),
                _ => {}
            }
        }
        walk(&closed, &mut bars);
        // Code is active, Explorer copies, Discord and Notepad run; Terminal is only pinned.
        assert_eq!(
            bars,
            [(1.0, Tone::Accent), (1.0, Tone::Accent), (0.6, Tone::Normal), (1.0, Tone::Muted), (1.0, Tone::Muted)]
        );
    }

    #[test]
    fn clicks_moves_and_unknown_keys() {
        let bit = sampled();
        assert_eq!(
            bit.item_click(CODE, Click::Left),
            Response::OpenItem { key: format!("windows:{CODE}"), fetch: None }
        );
        assert_eq!(
            bit.item_click("c:\\windows\\system32\\notepad.exe", Click::Left),
            Response::Do(command("tasks.activate", &0x1_0070.to_string()))
        );
        assert_eq!(bit.item_click("gone", Click::Left), Response::Nothing);
        assert_eq!(bit.item_moved(CODE, 3), Some(command("tasks.move", &format!("4 {CODE}"))));
        assert_eq!(bit.item_moved("gone", 3), None);
        assert!(bit.tooltip().is_none() && bit.open().is_none());
    }

    #[test]
    fn windows_look_previews_each_window_with_close() {
        let bit = sampled();
        let look = bit.item_look(&format!("windows:{CODE}")).unwrap();
        let (a, b) = (0x1_0042.to_string(), 0x1_0044.to_string());
        assert_eq!(
            look.actions(),
            [
                command("tasks.activate", &a),
                command("window.close", &a),
                command("tasks.activate", &b),
                command("window.close", &b)
            ]
        );
        assert!(bit.item_look("windows:Microsoft.WindowsTerminal_8wekyb3d8bbwe!App").is_none());
    }

    #[test]
    fn menu_waits_for_its_jump_list() {
        let mut bit = sampled();
        let key = format!("menu:{CODE}");
        let before = bit.item_look(&key).unwrap();
        assert_eq!(before.texts(), ["Loading…", "Visual Studio Code", "Unpin", "Close all windows"]);
        assert_eq!(
            before.actions(),
            [command("tasks.launch", CODE), command("tasks.unpin", CODE), command("tasks.close", CODE)]
        );

        // Another app's list does not show here.
        assert!(bit.update(&Event::JumpList(jump_list("other"))));
        assert_eq!(bit.item_look(&key).unwrap().texts()[0], "Loading…");

        let list = Event::JumpList(jump_list(CODE));
        assert!(bit.update(&list));
        assert!(!bit.update(&list));
        let after = bit.item_look(&key).unwrap();
        assert_eq!(after.texts()[..4], ["Tasks", "New window", "Recent", "D:\\DEV\\mochi"]);
        assert_eq!(after.actions()[..2], [command("tasks.jump", "1"), command("tasks.jump", "2")]);

        // Empty: nothing but the app's own buttons; not running and not pinned: no Close, Pin offered.
        assert!(bit.update(&Event::JumpList(JumpList { app: CODE.into(), categories: vec![] })));
        assert_eq!(bit.item_look(&key).unwrap().texts(), ["Visual Studio Code", "Unpin", "Close all windows"]);
        let terminal = "Microsoft.WindowsTerminal_8wekyb3d8bbwe!App";
        assert_eq!(bit.item_look(&format!("menu:{terminal}")).unwrap().texts(), ["Loading…", "Terminal", "Unpin"]);
        let notepad = bit.item_look("menu:c:\\windows\\system32\\notepad.exe").unwrap();
        assert_eq!(notepad.texts()[1..], ["Notepad", "Pin", "Close window"]);
        assert!(bit.item_look("menu:gone").is_none() && bit.item_look("other").is_none());
    }

    #[test]
    fn peeks_preview_running_apps_and_name_pinned_ones() {
        let bit = sampled();
        let peek = bit.item_peek(CODE).unwrap();
        assert_eq!(&peek.texts()[..2], ["Visual Studio Code", "2"]);
        assert_eq!(peek.actions().len(), 2);
        assert_eq!(peek.actions()[0], command("tasks.activate", &0x1_0042.to_string()));
        assert_eq!(bit.item_peek("Microsoft.WindowsTerminal_8wekyb3d8bbwe!App").unwrap().texts(), ["Terminal"]);
        assert!(bit.item_peek("gone").is_none());
    }
}
