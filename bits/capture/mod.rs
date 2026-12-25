//! The capture Bit: pictures of a part of the screen, a window or a whole screen, recordings, and the last pictures
//! to open or drag out.

mod view;

use mochi_core::events::{CapturesState, Event, Need, Picture, PictureFile};
use mochi_ui::Node;

use crate::bit::{Activity, Bit, BitContext, Kind, Level};
use crate::options::{self, OptionError, Options};

pub const KIND: Kind = Kind {
    name: "capture",
    summary: "Screenshots and recordings, with the last ones to open or drag out",
    create,
    sample: || {
        let shot = |n: u8, name: &str, colours| PictureFile {
            path: format!("C:\\Users\\Ana\\Pictures\\Screenshots\\{name}.png"),
            name: name.into(),
            picture: Some(sample_picture(n, colours)),
        };
        vec![Event::Captures(CapturesState {
            folder: "C:\\Users\\Ana\\Pictures\\Screenshots".into(),
            shots: vec![
                shot(1, "Screenshot 2026-12-24 101500", [[70, 110, 190], [30, 40, 70]]),
                shot(2, "Screenshot 2026-12-23 184210", [[210, 130, 80], [70, 40, 60]]),
                shot(3, "Screenshot 2026-12-23 090112", [[90, 160, 120], [30, 60, 60]]),
                shot(4, "Screenshot 2026-12-21 153000", [[160, 120, 200], [50, 40, 90]]),
            ],
        })]
    },
};

/// A small picture for previews: one colour (red, green, blue) running into another, with a band `n` tenths down.
pub(crate) fn sample_picture(n: u8, [from, to]: [[u8; 3]; 2]) -> Picture {
    const SIDE: usize = 40;
    let mix = |at: usize, i: usize| {
        let (a, b) = (usize::from(from[i]), usize::from(to[i]));
        ((a * (SIDE - at) + b * at) / SIDE) as u8
    };
    let pixels = (0..SIDE * SIDE).flat_map(|p| {
        let (x, y) = (p % SIDE, p / SIDE);
        let hill = SIDE * usize::from(n) / 10 + (x * usize::from(n + 2)) % SIDE / 5;
        let at = if y > hill { y.max(SIDE / 2) } else { y / 2 };
        [mix(at, 2), mix(at, 1), mix(at, 0), 255]
    });
    Picture::new(SIDE as u32, pixels.collect(), None)
}

/// Seconds to wait that the open look offers.
const WAITS: [u8; 4] = [0, 3, 5, 10];

fn create(options: &Options, ctx: &BitContext) -> Result<Box<dyn Bit>, OptionError> {
    options::only(options, &["folder", "copy"])?;
    Ok(Box::new(Capture {
        id: ctx.id.to_string(),
        folder: options::folder(options, "folder")?,
        copy: options::boolean(options, "copy")?.unwrap_or(true),
        state: CapturesState::default(),
        wait: 0,
        news: None,
    }))
}

struct Capture {
    id: String,
    folder: String,
    copy: bool,
    state: CapturesState,
    wait: u8,
    /// How a capture went, not told yet.
    news: Option<Result<PictureFile, String>>,
}

impl Bit for Capture {
    fn title(&self) -> String {
        "Capture".into()
    }

    fn needs(&self) -> Vec<Need> {
        vec![Need::Captures { folder: self.folder.clone(), copy: self.copy }]
    }

    fn update(&mut self, event: &Event) -> bool {
        match event {
            Event::Captures(state) => {
                let changed = *state != self.state;
                self.state = state.clone();
                changed
            }
            Event::Captured(news) => {
                self.news = Some(news.clone());
                true
            }
            _ => false,
        }
    }

    fn command(&mut self, name: &str, arg: Option<&str>) -> bool {
        match (name, arg.and_then(|arg| arg.parse().ok())) {
            ("wait", Some(wait)) if WAITS.contains(&wait) => std::mem::replace(&mut self.wait, wait) != wait,
            _ => false,
        }
    }

    fn closed(&self) -> Node {
        view::closed()
    }

    fn open(&self) -> Option<Node> {
        Some(view::open(&self.id, &WAITS, self.wait, &self.state))
    }

    fn tooltip(&self) -> Option<String> {
        Some("Capture the screen".into())
    }

    fn take_peek(&mut self) -> Option<Activity> {
        let news = self.news.take()?;
        Some(Activity { look: view::news(&news, self.copy), level: Level::Alert })
    }

    fn refresh_on_open(&self) -> bool {
        // Windows' snipping tool saves pictures there too.
        true
    }
}

#[cfg(test)]
mod tests {
    use mochi_core::command::{Action, Invocation};
    use mochi_core::drag::Carried;
    use mochi_core::time::LocaleNames;

    use super::*;

    fn bit(options: &str) -> Result<Box<dyn Bit>, OptionError> {
        create(&toml::from_str(options).unwrap(), &BitContext { id: "capture", locale: &LocaleNames::english() })
    }

    #[test]
    fn every_button_waits_as_long_as_chosen() {
        let mut bit = bit("").unwrap();
        let names = ["capture.region", "capture.window", "capture.screen", "capture.record", "capture.text"];
        let actions = bit.open().unwrap().actions();
        assert!(names.iter().all(|name| actions.contains(&Action::Command(Invocation::with_arg(*name, "0")))));
        assert!(bit.command("wait", Some("5")) && !bit.command("wait", Some("5")));
        assert!(!bit.command("wait", Some("7")) && !bit.command("wait", None));
        let actions = bit.open().unwrap().actions();
        assert!(names.iter().all(|name| actions.contains(&Action::Command(Invocation::with_arg(*name, "5")))));
    }

    #[test]
    fn pictures_open_and_can_be_dragged_out() {
        let mut bit = bit("").unwrap();
        for event in (KIND.sample)() {
            assert!(bit.update(&event) && !bit.update(&event));
        }
        let path = "C:\\Users\\Ana\\Pictures\\Screenshots\\Screenshot 2026-12-24 101500.png";
        let open = bit.open().unwrap();
        assert!(open.actions().contains(&Action::Open(path.into())));
        let mut dragged = Vec::new();
        open.visit(&mut |node| {
            if let Node::Drag { drag, .. } = node {
                assert!(!drag.moves, "a copy goes, the screenshot stays");
                dragged.extend(drag.items.clone());
            }
        });
        assert_eq!((dragged.len(), &dragged[0]), (4, &Carried::File(path.into())));
    }

    #[test]
    fn each_capture_is_told_once() {
        let mut bit = bit("copy = false").unwrap();
        assert!(bit.take_peek().is_none());
        let file = PictureFile { path: "C:\\a.png".into(), name: "a".into(), picture: None };
        assert!(bit.update(&Event::Captured(Ok(file))));
        assert_eq!(bit.take_peek().unwrap().look.texts(), ["Screenshot saved"]);
        assert!(bit.take_peek().is_none());
        bit.update(&Event::Captured(Err("there is no window in front".into())));
        assert_eq!(bit.take_peek().unwrap().look.texts(), ["No screenshot: there is no window in front"]);
    }

    #[test]
    fn reads_options() {
        let needs = |options: &str| bit(options).unwrap().needs();
        assert_eq!(needs(""), [Need::Captures { folder: String::new(), copy: true }]);
        assert_eq!(
            needs("folder = 'D:\\Shots'\ncopy = false"),
            [Need::Captures { folder: "D:\\Shots".into(), copy: false }]
        );
        assert_eq!(bit("copy = 1").err().unwrap().key.as_deref(), Some("copy"));
    }
}
