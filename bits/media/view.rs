//! The media Bit's looks: what is playing on the Bar; track details, transport controls, lyrics and the output
//! device when open.

use mochi_core::command::{Action, Invocation};
use mochi_core::events::{AudioState, MediaState};
use mochi_glaze::{Rgba, TextSize};
use mochi_ui::node::GroupStyle;
use mochi_ui::{Align, Node, Tone, glyph};

use super::logic;
use super::lyrics::{self, Lyrics};
use crate::home::CARD;
use crate::lane;

/// Leave room for the player card and open panel insets.
const LINE: f32 = 360.0;

/// Plain (unsynced) lyrics show only their first lines: without times there is no telling which line is sung.
const PLAIN_LINES: usize = 3;

/// Room for a line of lyrics in the closed Blob, DIPs.
const SUNG: f32 = 250.0;

/// The cover in the open look, DIPs.
const COVER: f32 = 64.0;
/// How far the cover's light reaches in the open look, DIPs, and how strong it is, of 255.
const GLOW: f32 = 260.0;
const GLOW_ALPHA: u8 = 150;

/// The colour that stands for the cover.
fn colour(state: &MediaState) -> Option<Rgba> {
    let [r, g, b] = state.art.as_ref()?.colour()?;
    Some(Rgba::rgb(r, g, b))
}

/// The cover, or `otherwise` when there is none.
fn cover(state: &MediaState, size: f32, radius: f32, otherwise: Node) -> Node {
    match &state.art {
        Some(art) => Node::Picture { picture: art.clone(), size, radius },
        None => otherwise,
    }
}

/// Bars in the cover's colour, moving while something plays.
fn bars(state: &MediaState, size: f32) -> Node {
    Node::Bars { size, playing: state.playing, colour: colour(state) }
}

pub fn closed(state: Option<&MediaState>, moving: bool) -> Node {
    match state {
        None => Node::icon_sized(glyph::MUSIC, TextSize::Body, Tone::Muted),
        Some(state) => {
            let tone = if state.playing { Tone::Accent } else { Tone::Muted };
            let glyph = Node::icon_sized(logic::state_glyph(state), TextSize::Body, tone);
            let mut row = vec![cover(state, 18.0, 4.0, glyph), Node::text(logic::label(state)).max_width(260.0).into()];
            // With a cover in place of the glyph, still bars are what says it is paused.
            if state.art.is_some() && (moving || !state.playing) {
                row.push(bars(state, 12.0));
            }
            Node::row(row)
        }
    }
}

/// What the Blob shows while something plays: the line being sung, if known, else the song.
pub fn live(state: &MediaState, line: Option<&str>, moving: bool) -> Node {
    let words = match line {
        // As wide for every line, so the Blob holds still while the words change.
        Some(line) => lane(SUNG, Node::text(line).bold().max_width(SUNG).into(), Align::Centre),
        None => Node::text(logic::label(state)).bold().max_width(210.0).into(),
    };
    let mut row = vec![cover(state, 20.0, 5.0, Node::icon_sized(glyph::MUSIC, TextSize::Body, Tone::Accent)), words];
    if moving {
        row.push(bars(state, 14.0));
    }
    Node::Row { children: row, gap: Some(8.0) }
}

/// The home tab's card: the cover, title and artist, the transport buttons, and how far the track is.
pub fn glance(id: &str, state: &MediaState, position: Option<u64>) -> Node {
    const SMALL: f32 = 44.0;
    let buttons: Vec<Node> =
        logic::buttons(state).into_iter().map(|(g, label, action)| Node::icon_button(g, label, action)).collect();
    // An icon button with a body-sized glyph is 35 DIPs wide.
    let room = CARD - 16.0 - SMALL - 10.0 - 35.0 * buttons.len() as f32;
    let (title, artist) = (state.title.trim(), state.artist.trim());
    let headline = if title.is_empty() { logic::label(state) } else { title.into() };
    let mut words = vec![Node::text(headline).bold().max_width(room).into()];
    if !title.is_empty() && !artist.is_empty() {
        words.push(Node::text(artist).size(TextSize::Caption).tone(Tone::Muted).max_width(room).into());
    }
    let note = lane(SMALL, Node::icon_sized(glyph::MUSIC, TextSize::Title, Tone::Accent), Align::Centre);
    let song = Node::Row {
        children: vec![
            cover(state, SMALL, 8.0, note),
            lane(room, Node::Column { children: words, gap: Some(1.0), align: Align::Start }, Align::Start),
        ],
        gap: Some(10.0),
    };
    let open = Action::Command(Invocation::with_arg("blob.tab", id));
    let mut top = vec![Node::button(song, logic::label(state), open)];
    top.extend(buttons);
    let mut rows = vec![Node::Row { children: top, gap: Some(0.0) }];
    if let (Some(value), Some(duration)) = (logic::seek_fraction(state, position), state.duration_ms) {
        let time = |ms, align| {
            let text = Node::text(mochi_ui::controls::clock(ms)).size(TextSize::Caption).tone(Tone::Muted);
            lane(44.0, text.max_width(44.0).into(), align)
        };
        rows.push(Node::Row {
            children: vec![
                time(position.unwrap_or(0).min(duration), Align::Start),
                Node::progress(value, CARD - 16.0 - 88.0),
                time(duration, Align::End),
            ],
            gap: Some(0.0),
        });
    }
    let card =
        Node::card(lane(CARD, Node::Column { children: rows, gap: Some(4.0), align: Align::Centre }, Align::Centre));
    match colour(state) {
        Some(colour) => Node::Glow {
            content: Box::new(card),
            colour: colour.with_alpha(GLOW_ALPHA),
            centre: (SMALL, SMALL * 0.8),
            reach: GLOW * 0.8,
        },
        None => card,
    }
}

fn music_tile() -> Node {
    let note = Node::icon_sized(glyph::MUSIC, TextSize::Title, Tone::Accent);
    let face = Node::Column {
        children: vec![Node::Spacer(11.0), lane(50.0, note, Align::Centre), Node::Spacer(11.0)],
        gap: Some(0.0),
        align: Align::Centre,
    };
    Node::Group { style: GroupStyle::Tile(Tone::Accent), content: Box::new(face) }
}

fn card(children: Vec<Node>, align: Align) -> Node {
    let stack = Node::Column { children, gap: Some(6.0), align };
    Node::card(lane(LINE, stack, align))
}

/// Track details at `position`, with bars when `moving`, transport buttons, the lyrics (None: off or not fetched yet) and output devices.
pub fn open(
    state: Option<&MediaState>,
    position: Option<u64>,
    lyrics: Option<&Lyrics>,
    audio: &AudioState,
    moving: bool,
) -> Node {
    let player = match state {
        Some(state) => track(state, position, moving),
        None => card(
            vec![
                Node::Spacer(4.0),
                music_tile(),
                Node::text("Nothing playing").size(TextSize::Subtitle).heading().into(),
                Node::text("Play music or a video to see controls here.").tone(Tone::Muted).into(),
                Node::Spacer(4.0),
            ],
            Align::Centre,
        ),
    };
    let mut children = Vec::with_capacity(3);
    children.push(player);
    if let Some(lyrics) = lyrics {
        children.push(card(lyric_lines(lyrics, position.unwrap_or(0)), Align::Centre));
    }
    if !audio.devices.is_empty() {
        children.push(outputs(audio));
    }
    let content = Node::Column { children, gap: Some(10.0), align: Align::Centre };
    match state.and_then(colour) {
        // From behind the cover, a little towards the middle.
        Some(colour) => Node::Glow {
            content: Box::new(content),
            colour: colour.with_alpha(GLOW_ALPHA),
            centre: (COVER, COVER * 0.8),
            reach: GLOW,
        },
        None => content,
    }
}

fn track(state: &MediaState, position: Option<u64>, moving: bool) -> Node {
    let title = state.title.trim();
    let artist = state.artist.trim();
    let headline = if title.is_empty() { logic::label(state) } else { title.into() };
    let mut details = Vec::with_capacity(3);
    let meter = if moving { 44.0 } else { 0.0 };
    let width = LINE - COVER - 12.0 - meter;
    details.push(Node::text(headline).size(TextSize::Title).bold().max_width(width).into());
    if !title.is_empty() && !artist.is_empty() {
        details.push(Node::text(artist).size(TextSize::Subtitle).max_width(width).into());
    }
    let app = if title.is_empty() && artist.is_empty() { "" } else { state.app.trim() };
    let source = match (state.album.trim(), app) {
        ("", "") => None,
        (album, "") => Some(album.into()),
        ("", app) => Some(app.into()),
        (album, app) => Some(format!("{album} · {app}")),
    };
    if let Some(source) = source {
        details.push(Node::text(source).size(TextSize::Caption).tone(Tone::Muted).max_width(width).into());
    }
    let header = Node::Row {
        children: vec![
            cover(state, COVER, 10.0, music_tile()),
            Node::Spacer(12.0),
            lane(width, Node::Column { children: details, gap: Some(2.0), align: Align::Start }, Align::Start),
            lane(meter, if moving { bars(state, 20.0) } else { Node::Spacer(0.0) }, Align::End),
        ],
        gap: Some(0.0),
    };
    let mut children = vec![lane(LINE, header, Align::Start)];
    let buttons = logic::buttons(state);
    let controls = if buttons.is_empty() {
        None
    } else {
        let buttons = buttons.into_iter().map(|(g, label, action)| {
            let filled = matches!(g, glyph::PLAY | glyph::PAUSE);
            let size = if filled { TextSize::Title } else { TextSize::Subtitle };
            let face = lane(if filled { 42.0 } else { 28.0 }, Node::icon_sized(g, size, Tone::Normal), Align::Centre);
            Node::Button { content: Box::new(face), label: label.into(), action, filled, on: None }
        });
        Some(Node::Row { children: buttons.collect(), gap: Some(10.0) })
    };
    if let (Some(value), Some(duration)) = (logic::seek_fraction(state, position), state.duration_ms) {
        children.push(Node::Slider {
            value,
            command: "media.seek".into(),
            label: "Position".into(),
            width: LINE,
            duration_ms: Some(duration),
        });
        let elapsed = mochi_ui::controls::clock(position.unwrap_or(0).min(duration));
        let end = mochi_ui::controls::clock(duration);
        let side = 92.0;
        children.push(Node::Row {
            children: vec![
                lane(side, Node::text(elapsed).size(TextSize::Caption).bold().max_width(side).into(), Align::Start),
                lane(LINE - 2.0 * side, controls.unwrap_or(Node::Spacer(0.0)), Align::Centre),
                lane(
                    side,
                    Node::text(end).size(TextSize::Caption).tone(Tone::Muted).max_width(side).into(),
                    Align::End,
                ),
            ],
            gap: Some(0.0),
        });
    } else {
        children.extend(controls);
    }
    Node::card(Node::Column { children, gap: Some(8.0), align: Align::Centre })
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
                current.map(|l| line(l).size(TextSize::Subtitle).tone(Tone::Accent).bold()),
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
fn outputs(audio: &AudioState) -> Node {
    let heading = Node::row([
        Node::icon_sized(glyph::SPEAKERS, TextSize::Body, Tone::Accent),
        Node::text("Audio output").size(TextSize::Subtitle).heading().into(),
    ]);
    if let [only] = audio.devices.as_slice() {
        return card(vec![heading, Node::text(&only.name).tone(Tone::Muted).max_width(LINE).into()], Align::Start);
    }
    let buttons = audio.devices.iter().map(|device| {
        let selected = audio.default.as_ref() == Some(&device.id);
        let name = Node::text(&device.name).max_width(LINE - 16.0);
        let name = if selected { name.bold() } else { name };
        Node::Button {
            content: Box::new(lane(LINE - 16.0, name.into(), Align::Start)),
            action: Action::Command(Invocation::with_arg("media.output", &device.id)),
            label: device.name.clone(),
            filled: selected,
            on: Some(selected),
        }
    });
    let list = Node::Column { children: buttons.collect(), gap: Some(2.0), align: Align::Start };
    card(vec![heading, list], Align::Start)
}
