//! The wallpapers Bit: the pictures of a folder to choose the wallpaper from, by hand or a new one every so often.

mod view;

use std::time::Duration;

use mochi_core::events::{Event, Need, PictureFile, WallpapersState};
use mochi_ui::Node;

use crate::bit::{Bit, BitContext, Kind};
use crate::options::{self, OptionError, Options};

pub const KIND: Kind = Kind {
    name: "wallpapers",
    summary: "Choose the wallpaper from a folder, or have a new one every so often",
    create,
    sample: || {
        let names = ["Beach", "Dunes", "Evening", "Forest", "Harbour", "Lake", "Meadow", "Mountains", "Snow"];
        let colours = [
            [[240, 200, 150], [40, 110, 150]],
            [[230, 170, 110], [120, 70, 50]],
            [[220, 110, 90], [50, 30, 80]],
            [[120, 170, 110], [20, 50, 40]],
            [[120, 160, 200], [40, 50, 80]],
            [[170, 200, 220], [30, 80, 110]],
            [[230, 210, 120], [70, 120, 60]],
            [[190, 180, 220], [60, 60, 110]],
            [[235, 240, 250], [120, 140, 180]],
        ];
        let folder = "C:\\Users\\Ana\\Pictures\\Wallpapers";
        let path = |name: &str| format!("{folder}\\{name}.jpg");
        let shown = names.iter().zip(colours).zip(2..).map(|((name, colours), n)| PictureFile {
            path: path(name),
            name: (*name).into(),
            picture: Some(crate::capture::sample_picture(n % 7 + 2, colours)),
        });
        vec![Event::Wallpapers(WallpapersState {
            folder: folder.into(),
            count: 24,
            page: 0,
            pages: 3,
            shown: shown.collect(),
            current: Some(path("Evening")),
            problem: None,
        })]
    },
};

fn create(options: &Options, _: &BitContext) -> Result<Box<dyn Bit>, OptionError> {
    options::only(options, &["folder", "every", "shuffle"])?;
    let every_s = match options::duration(options, "every", Duration::from_secs(60))? {
        None => 0,
        Some(every) => u32::try_from(every.as_secs()).map_err(|_| OptionError::new("every", "is too long"))?,
    };
    Ok(Box::new(Wallpapers {
        need: Need::Wallpapers {
            folder: options::folder(options, "folder")?,
            every_s,
            shuffle: options::boolean(options, "shuffle")?.unwrap_or(false),
        },
        state: WallpapersState::default(),
    }))
}

struct Wallpapers {
    need: Need,
    state: WallpapersState,
}

impl Wallpapers {
    /// The wallpaper's name.
    fn current(&self) -> Option<&str> {
        let file = self.state.current.as_deref()?.rsplit(['\\', '/']).next()?;
        Some(file.rsplit_once('.').map_or(file, |(name, _)| name))
    }
}

impl Bit for Wallpapers {
    fn title(&self) -> String {
        "Wallpapers".into()
    }

    fn needs(&self) -> Vec<Need> {
        vec![self.need.clone()]
    }

    fn update(&mut self, event: &Event) -> bool {
        let Event::Wallpapers(state) = event else { return false };
        let changed = *state != self.state;
        self.state = state.clone();
        changed
    }

    fn closed(&self) -> Node {
        view::closed()
    }

    fn open(&self) -> Option<Node> {
        Some(view::open(&self.state, self.current()))
    }

    fn tooltip(&self) -> Option<String> {
        Some(self.current().map_or("Choose a wallpaper".into(), |name| format!("Wallpaper: {name}")))
    }

    fn refresh_on_open(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use mochi_core::command::{Action, Invocation};
    use mochi_core::time::LocaleNames;

    use super::*;

    fn bit(options: &str) -> Result<Box<dyn Bit>, OptionError> {
        create(&toml::from_str(options).unwrap(), &BitContext { id: "wallpapers", locale: &LocaleNames::english() })
    }

    #[test]
    fn shows_a_page_and_marks_the_wallpaper() {
        let mut bit = bit("").unwrap();
        assert!(bit.open().unwrap().texts().contains(&"No pictures in the folder"));
        for event in (KIND.sample)() {
            assert!(bit.update(&event) && !bit.update(&event));
        }
        let open = bit.open().unwrap();
        let with = |name: &str, arg: &str| Action::Command(Invocation::with_arg(name, arg));
        let set = with("wallpapers.set", "C:\\Users\\Ana\\Pictures\\Wallpapers\\Snow.jpg");
        for action in [set, Action::command("wallpapers.next"), with("wallpapers.page", "2")] {
            assert!(open.actions().contains(&action), "{action:?}");
        }
        assert!(!open.actions().contains(&with("wallpapers.page", "0")));
        let mut marked = 0;
        open.visit(&mut |node| marked += usize::from(matches!(node, Node::Badged { .. })));
        assert_eq!(marked, 1);
        assert_eq!(bit.tooltip().as_deref(), Some("Wallpaper: Evening"));
    }

    #[test]
    fn reads_options() {
        let need = |options: &str| bit(options).unwrap().needs().remove(0);
        assert_eq!(need(""), Need::Wallpapers { folder: String::new(), every_s: 0, shuffle: false });
        assert_eq!(
            need("folder = 'D:\\Art'\nevery = \"24h\"\nshuffle = true"),
            Need::Wallpapers { folder: "D:\\Art".into(), every_s: 86_400, shuffle: true }
        );
        for (wrong, key) in [("every = \"30s\"", "every"), ("folder = 'Art'", "folder"), ("shuffle = 1", "shuffle")] {
            assert_eq!(bit(wrong).err().unwrap().key.as_deref(), Some(key), "{wrong}");
        }
    }
}
