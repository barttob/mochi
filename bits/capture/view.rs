//! The capture Bit's looks: a camera on the Bar; open, what to capture and when, over the last pictures.

use mochi_core::command::{Action, Invocation};
use mochi_core::drag::{Carried, Drag};
use mochi_core::events::{CapturesState, PictureFile};
use mochi_glaze::TextSize;
use mochi_ui::{Align, Node, Tone, glyph};

use crate::lane;

const WIDTH: f32 = 348.0;
const GAP: f32 = 6.0;
/// Pictures side by side.
const ABREAST: usize = 3;

pub fn closed() -> Node {
    Node::icon_sized(glyph::CAMERA, TextSize::Body, Tone::Accent)
}

pub fn news(news: &Result<PictureFile, String>, copied: bool) -> Node {
    match news {
        Ok(shot) => Node::row([
            match &shot.picture {
                Some(picture) => Node::Picture { picture: picture.clone(), size: 22.0, radius: 5.0 },
                None => Node::icon_sized(glyph::CAMERA, TextSize::Body, Tone::Accent),
            },
            Node::text(if copied { "Screenshot saved and copied" } else { "Screenshot saved" }).bold().into(),
        ]),
        Err(why) => Node::row([
            Node::icon_sized(glyph::WARNING, TextSize::Body, Tone::Warning),
            Node::text(format!("No screenshot: {why}")).bold().max_width(360.0).into(),
        ]),
    }
}

pub fn open(id: &str, waits: &[u8], wait: u8, state: &CapturesState) -> Node {
    let kinds = [
        (glyph::REGION, "Region", "Choose a part of the screen to capture", "capture.region"),
        (glyph::APP, "Window", "Capture the window in front", "capture.window"),
        (glyph::SCREEN, "Screen", "Capture the screen under the pointer", "capture.screen"),
        (glyph::VIDEO, "Record", "Record a part of the screen", "capture.record"),
        (glyph::TEXT, "Text", "Copy the text in a part of the screen", "capture.text"),
    ];
    let width = (WIDTH - GAP * (kinds.len() - 1) as f32) / kinds.len() as f32;
    let kinds = kinds.map(|(icon, name, label, command)| {
        let face = Node::Column {
            children: vec![
                Node::Spacer(3.0),
                Node::icon_sized(icon, TextSize::Title, Tone::Accent),
                Node::text(name).size(TextSize::Caption).bold().into(),
                Node::Spacer(3.0),
            ],
            gap: Some(5.0),
            align: Align::Centre,
        };
        let face = lane(width - 2.0 * mochi_ui::layout::BUTTON_PAD, face, Align::Centre);
        Node::cell(Node::button(face, label, Action::Command(Invocation::with_arg(command, wait.to_string()))))
    });
    let waits = waits.iter().map(|&seconds| {
        let (text, label) = match seconds {
            0 => ("Now".to_string(), "Capture at once".to_string()),
            seconds => (format!("{seconds} s"), format!("Wait {seconds} seconds first")),
        };
        Node::Button {
            content: Box::new(lane(28.0, Node::text(text).size(TextSize::Caption).bold().into(), Align::Centre)),
            action: Action::Command(Invocation::with_arg(format!("bit.{id}.wait"), seconds.to_string())),
            label,
            filled: seconds == wait,
            on: Some(seconds == wait),
        }
    });
    let waits = Node::segments(Node::Row { children: waits.collect(), gap: Some(2.0) });
    let mut children = vec![
        Node::Row { children: kinds.into(), gap: Some(GAP) },
        Node::Row {
            children: vec![lane(60.0, Node::text("Capture").tone(Tone::Muted).into(), Align::Start), waits],
            gap: Some(8.0),
        },
    ];
    if state.shots.is_empty() {
        let none = Node::text("No screenshots yet").tone(Tone::Muted).into();
        children.push(Node::card(lane(WIDTH - 20.0, none, Align::Centre)));
    } else {
        let size = (WIDTH - GAP * (ABREAST - 1) as f32) / ABREAST as f32;
        children.extend(
            state.shots.chunks(ABREAST).map(|row| Node::Row {
                children: row.iter().map(|shot| picture(shot, size)).collect(),
                gap: Some(GAP),
            }),
        );
    }
    if !state.folder.is_empty() {
        let face = Node::row([
            Node::icon_sized(glyph::FOLDER, TextSize::Caption, Tone::Accent),
            Node::text("Open the folder").size(TextSize::Caption).into(),
        ]);
        children.push(Node::button(face, "Open the folder", Action::Open(state.folder.clone())));
    }
    Node::Column { children, gap: Some(8.0), align: Align::Start }
}

fn picture(shot: &PictureFile, size: f32) -> Node {
    let inner = size - 2.0 * mochi_ui::layout::BUTTON_PAD;
    let drag = Drag { items: vec![Carried::File(shot.path.clone())], moves: false, after: None };
    Node::button(crate::thumbnail(shot, inner), format!("Open {}", shot.name), Action::Open(shot.path.clone()))
        .draggable(drag)
}
