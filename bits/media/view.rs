//! The media Bit's looks: what is playing on the Bar; track details, transport controls, lyrics and the output
//! device when open.

use mochi_core::command::{Action, Invocation};
use mochi_core::events::{AudioState, MediaState};
use mochi_glaze::TextSize;
use mochi_ui::{Node, Tone, glyph};

use super::logic;
use super::lyrics::{self, Lyrics};

/// Widest a line of the open look may be; with the panel's padding the look stays within about 420 DIPs.
const LINE: f32 = 380.0;

/// Plain (unsynced) lyrics show only their first lines: without times there is no telling which line is sung.
const PLAIN_LINES: usize = 3;

pub fn closed(state: Option<&MediaState>) -> Node {
    match state {
        None => Node::icon_sized(glyph::MUSIC, TextSize::Body, Tone::Muted),
        Some(state) => {
            Node::row([Node::icon(logic::state_glyph(state)), Node::text(logic::label(state)).max_width(260.0).into()])
        }
    }
}

/// What the Blob shows while something plays.
pub fn live(state: &MediaState) -> Node {
    Node::row([
        Node::icon_sized(glyph::MUSIC, TextSize::Body, Tone::Accent),
        Node::text(logic::label(state)).max_width(180.0).into(),
    ])
}

/// Track details at `position`, transport buttons, the lyrics (None: off or not fetched yet) and output devices.
pub fn open(state: Option<&MediaState>, position: Option<u64>, lyrics: Option<&Lyrics>, audio: &AudioState) -> Node {
    let mut children = match state {
        Some(state) => track(state, position),
        None => vec![Node::text("Nothing playing").tone(Tone::Muted).into()],
    };
    if let Some(lyrics) = lyrics {
        children.extend(lyric_lines(lyrics, position.unwrap_or(0)));
    }
    children.extend(outputs(audio));
    Node::column(children)
}

fn track(state: &MediaState, position: Option<u64>) -> Vec<Node> {
    let mut children = vec![Node::text(&state.title).size(TextSize::Subtitle).bold().max_width(LINE).into()];
    if !state.artist.is_empty() {
        children.push(Node::text(&state.artist).max_width(LINE).into());
    }
    let source = match (state.album.is_empty(), state.app.is_empty()) {
        (false, false) => format!("{} · {}", state.album, state.app),
        (false, true) => state.album.clone(),
        _ => state.app.clone(),
    };
    if !source.is_empty() {
        children.push(Node::text(source).tone(Tone::Muted).max_width(LINE).into());
    }
    if let (Some(value), Some(duration)) = (logic::seek_fraction(state, position), state.duration_ms) {
        children.push(Node::Slider { value, command: "media.seek".into(), label: "Position".into(), width: 240.0 });
        let at = logic::clock(position.unwrap_or(0).min(duration));
        children.push(Node::text(format!("{at} / {}", logic::clock(duration))).tone(Tone::Muted).into());
    }
    let buttons = logic::buttons(state);
    if !buttons.is_empty() {
        children.push(Node::row(buttons.into_iter().map(|(g, label, action)| Node::icon_button(g, label, action))));
    }
    children
}

/// Synced lyrics as the previous line (muted), the current one (bold) and the next (muted).
fn lyric_lines(lyrics: &Lyrics, position: u64) -> Vec<Node> {
    let line = |words: &str| {
        // A line without words marks an instrumental passage.
        Node::text(if words.is_empty() { "♪" } else { words }).max_width(LINE)
    };
    match lyrics {
        Lyrics::Missing => vec![Node::text("No lyrics found").tone(Tone::Muted).into()],
        Lyrics::Plain(lines) => lines.iter().take(PLAIN_LINES).map(|l| line(l).tone(Tone::Muted).into()).collect(),
        Lyrics::Synced(lines) => {
            let [previous, current, next] = lyrics::around(lines, position);
            [
                previous.map(|l| line(l).tone(Tone::Muted)),
                current.map(|l| line(l).bold()),
                next.map(|l| line(l).tone(Tone::Muted)),
            ]
            .into_iter()
            .flatten()
            .map(Node::from)
            .collect()
        }
    }
}

/// The output devices as buttons, the default one filled; one device is just its name.
fn outputs(audio: &AudioState) -> Vec<Node> {
    match audio.devices.as_slice() {
        [] => Vec::new(),
        [only] => vec![Node::text(&only.name).tone(Tone::Muted).max_width(LINE).into()],
        devices => {
            let buttons = devices.iter().map(|device| Node::Button {
                content: Box::new(Node::text(&device.name).max_width(LINE - 24.0).into()),
                action: Action::Command(Invocation::with_arg("media.output", &device.id)),
                label: device.name.clone(),
                filled: audio.default.as_ref() == Some(&device.id),
            });
            vec![Node::text("Output").tone(Tone::Muted).into(), Node::column(buttons)]
        }
    }
}
