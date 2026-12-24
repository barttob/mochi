//! The mirror Bit: what the camera sees, while it is open and never otherwise.

mod view;

use mochi_core::events::{Event, MirrorNews, Need};
use mochi_ui::Node;

use crate::bit::{Bit, BitContext, Kind};
use crate::options::{self, OptionError, Options};

pub const KIND: Kind = Kind {
    name: "mirror",
    summary: "A mirror: the camera's picture, while it is open",
    create,
    sample: || {
        let picture = crate::capture::sample_picture(6, [[200, 170, 150], [60, 50, 70]]);
        vec![Event::Mirror(MirrorNews::Frame(picture))]
    },
};

fn create(options: &Options, ctx: &BitContext) -> Result<Box<dyn Bit>, OptionError> {
    options::only(options, &["camera", "flip"])?;
    Ok(Box::new(Mirror {
        id: ctx.id.to_string(),
        need: Need::Mirror {
            camera: options::string(options, "camera")?.map(|name| name.trim().to_string()).unwrap_or_default(),
            flip: options::boolean(options, "flip")?.unwrap_or(true),
        },
        news: None,
    }))
}

struct Mirror {
    id: String,
    need: Need,
    /// None until the camera has started.
    news: Option<MirrorNews>,
}

impl Bit for Mirror {
    fn title(&self) -> String {
        "Mirror".into()
    }

    fn needs(&self) -> Vec<Need> {
        Vec::new()
    }

    fn open_needs(&self) -> Vec<Need> {
        vec![self.need.clone()]
    }

    fn update(&mut self, event: &Event) -> bool {
        match event {
            Event::Mirror(news) => self.news.replace(news.clone()).as_ref() != Some(news),
            // Not the picture from last time.
            Event::Command(invocation) if invocation.name == format!("bit.{}.open", self.id) => {
                self.news.take().is_some()
            }
            _ => false,
        }
    }

    fn closed(&self) -> Node {
        view::closed()
    }

    fn open(&self) -> Option<Node> {
        Some(view::open(self.news.as_ref()))
    }

    fn tooltip(&self) -> Option<String> {
        Some("Mirror: the camera is on while it is open".into())
    }
}

#[cfg(test)]
mod tests {
    use mochi_core::command::{Action, Invocation};
    use mochi_core::time::LocaleNames;

    use super::*;

    fn bit(options: &str) -> Result<Box<dyn Bit>, OptionError> {
        create(&toml::from_str(options).unwrap(), &BitContext { id: "mirror", locale: &LocaleNames::english() })
    }

    #[test]
    fn needs_the_camera_only_while_open_and_forgets_its_picture() {
        let mut bit = bit("").unwrap();
        assert!(bit.needs().is_empty(), "nothing on the Bar or at rest may switch the camera on");
        assert_eq!(bit.open_needs(), [Need::Mirror { camera: String::new(), flip: true }]);
        let pictures = |bit: &dyn Bit| {
            let mut count = 0;
            bit.open().unwrap().visit(&mut |node| count += usize::from(matches!(node, Node::Picture { .. })));
            count
        };
        let frame = (KIND.sample)().remove(0);
        assert!(bit.update(&frame) && !bit.update(&frame));
        assert_eq!(pictures(bit.as_ref()), 1);
        assert!(bit.update(&Event::Command(Invocation::new("bit.mirror.open"))));
        assert_eq!(pictures(bit.as_ref()), 0, "opening again starts empty");
        assert_eq!(frame.state_key(), None, "and no surface hands the old picture to a new Bit");
    }

    #[test]
    fn says_why_there_is_no_picture() {
        let mut bit = bit("camera = \" Brio \"\nflip = false").unwrap();
        assert_eq!(bit.open_needs(), [Need::Mirror { camera: "Brio".into(), flip: false }]);
        bit.update(&Event::Mirror(MirrorNews::Denied));
        assert!(bit.open().unwrap().actions().contains(&Action::Open("ms-settings:privacy-webcam".into())));
        bit.update(&Event::Mirror(MirrorNews::Failed("it broke".into())));
        assert!(bit.open().unwrap().texts().contains(&"it broke"));
    }
}
