//! The mirror Bit's looks: a webcam on the Bar; open, the camera's picture, or why there is none in the same room.

use mochi_core::command::Action;
use mochi_core::events::MirrorNews;
use mochi_glaze::TextSize;
use mochi_ui::{Align, Node, Tone, glyph};

const SIZE: f32 = 320.0;

pub fn closed() -> Node {
    Node::icon_sized(glyph::WEBCAM, TextSize::Body, Tone::Accent)
}

pub fn open(news: Option<&MirrorNews>) -> Node {
    let settings = || {
        let face = Node::text("Camera settings").bold().into();
        Node::button(face, "Open Windows' camera settings", Action::Open("ms-settings:privacy-webcam".into()))
    };
    match news {
        Some(MirrorNews::Frame(picture)) => Node::Picture { picture: picture.clone(), size: SIZE, radius: 14.0 },
        None => without("Starting the camera…", None, None),
        Some(MirrorNews::Missing) => without("No camera found", None, None),
        Some(MirrorNews::Denied) => without("Windows keeps apps from the camera", None, Some(settings())),
        Some(MirrorNews::Failed(why)) => without("The camera does not work", Some(why), None),
    }
}

/// Words in the middle of the room the picture takes, so the look keeps its size when the picture comes.
fn without(title: &str, why: Option<&str>, button: Option<Node>) -> Node {
    let mut words = vec![
        Node::icon_sized(glyph::WEBCAM, TextSize::Title, Tone::Muted),
        Node::text(title).bold().max_width(SIZE).into(),
    ];
    words.extend(why.map(|why| Node::text(why).size(TextSize::Caption).tone(Tone::Muted).max_width(SIZE).into()));
    words.extend(button);
    crate::square(SIZE, Node::Column { children: words, gap: Some(8.0), align: Align::Centre })
}
