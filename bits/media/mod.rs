//! The media Bit: what is playing, with transport controls, a moving position slider, synced lyrics and the audio
//! output device when open.

mod config;
mod logic;
mod lyrics;
mod view;

use mochi_core::command::Action;
use mochi_core::events::{AudioDevice, AudioState, Event, MediaState, Need, Picture, Source};
use mochi_ui::Node;

use crate::bit::{Activity, Bit, BitContext, Click, Glance, Kind, Level, Response};
use crate::options::{OptionError, Options};
use lyrics::Lyrics;

pub const KIND: Kind = Kind {
    name: "media",
    summary: "What is playing and its cover, with previous, play/pause, next, a position slider, lyrics and the output device when \
              open",
    create,
    sample: || {
        vec![
            Event::Media(Some(MediaState {
                app: "Spotify".into(),
                title: "Teardrop".into(),
                artist: "Massive Attack".into(),
                album: "Mezzanine".into(),
                art: Some(sample_cover()),
                playing: true,
                can_previous: true,
                can_next: true,
                can_play_pause: true,
                can_seek: true,
                position_ms: Some(95_000),
                duration_ms: Some(330_000),
            })),
            Event::Audio(AudioState {
                devices: vec![
                    AudioDevice { id: "{speakers}".into(), name: "Speakers (Realtek(R) Audio)".into() },
                    AudioDevice { id: "{headphones}".into(), name: "Headphones (WH-1000XM4)".into() },
                ],
                default: Some("{speakers}".into()),
                ..AudioState::default()
            }),
            // Only a Bit with `lyrics = true` takes this in; the lines are placeholders, not the song's.
            Event::Output {
                key: "media:lyrics".into(),
                result: Ok(
                    r#"{"syncedLyrics": "[01:30.00] First line\n[01:34.20] Second line\n[01:39.80] Third line"}"#
                        .into(),
                ),
            },
        ]
    },
};

/// A made-up cover: a violet disc on a sky that goes from blue to teal.
fn sample_cover() -> Picture {
    const SIDE: u32 = 128;
    let pixel = |i: u32| {
        let (x, y) = ((i % SIDE) as f32 / SIDE as f32, (i / SIDE) as f32 / SIDE as f32);
        if (x - 0.6).hypot(y - 0.45) < 0.28 {
            return [235, 110, 160, 255];
        }
        [(180.0 - 60.0 * y) as u8, (70.0 + 110.0 * y) as u8, (60.0 * x) as u8, 255]
    };
    Picture::new(SIDE, (0..SIDE * SIDE).flat_map(pixel).collect(), Some([140, 90, 225]))
}

fn create(options: &Options, ctx: &BitContext) -> Result<Box<dyn Bit>, OptionError> {
    let config = config::read(options)?;
    Ok(Box::new(Media {
        id: ctx.id.to_string(),
        bars: config.bars,
        lyrics_key: config.lyrics.then(|| format!("{}:lyrics", ctx.id)),
        state: None,
        since: None,
        elapsed: 0,
        seek: None,
        audio: AudioState::default(),
        outputs_open: false,
        lyrics_url: None,
        lyrics: None,
    }))
}

/// Windows can take a full timeline reporting interval to acknowledge a seek.
const SEEK_TIMEOUT_SECONDS: u64 = 7;

struct PendingSeek {
    target_ms: u64,
    /// Elapsed seconds on the current report when the user released the slider.
    started: u64,
}

struct Media {
    id: String,
    /// Bars move beside what plays.
    bars: bool,
    /// The Output key lyrics arrive under; None with lyrics off.
    lyrics_key: Option<String>,
    state: Option<MediaState>,
    /// The UTC time (epoch seconds) of the first tick after the session last reported; None until it comes.
    since: Option<i64>,
    /// Seconds since `since`, by which a playing track has moved on from its reported position.
    elapsed: u64,
    seek: Option<PendingSeek>,
    audio: AudioState,
    /// The open look lists the output devices instead of just naming the one in use.
    outputs_open: bool,
    /// Where the current track's lyrics come from; None with lyrics off or no track known.
    lyrics_url: Option<String>,
    /// The current track's lyrics, once fetched.
    lyrics: Option<Lyrics>,
}

impl Media {
    fn position(&self) -> Option<u64> {
        let state = self.state.as_ref()?;
        if let Some(seek) = &self.seek {
            let age = self.elapsed.saturating_sub(seek.started);
            let advance = if state.playing { age * 1000 } else { 0 };
            return Some((seek.target_ms + advance).min(state.duration_ms?));
        }
        logic::position_ms(state, self.elapsed)
    }

    fn seek(&mut self, fraction: f32) -> bool {
        let Some(state) = self.state.as_ref().filter(|s| s.can_seek) else { return false };
        let Some(duration) = state.duration_ms.filter(|&d| d > 0) else { return false };
        let target_ms = (duration as f64 * f64::from(fraction.clamp(0.0, 1.0))).round() as u64;
        if !self.ticking() {
            // A paused or finished session may not have received a tick for a long time.
            self.since = None;
            self.elapsed = 0;
        }
        self.seek = Some(PendingSeek { target_ms, started: self.elapsed });
        true
    }

    fn stale_report(&self, next: &MediaState) -> bool {
        let (Some(seek), Some(old)) = (&self.seek, &self.state) else { return false };
        // Ignore old positions, including late replies to earlier drags, but never mask a track change.
        next.can_seek
            && next.app == old.app
            && next.title == old.title
            && next.artist == old.artist
            && next.album == old.album
            && next.art == old.art
            && next.duration_ms == old.duration_ms
            && next.playing == old.playing
            && next.position_ms.is_some_and(|ms| {
                let advance = if old.playing { (self.elapsed - seek.started) * 1000 } else { 0 };
                ms < seek.target_ms.saturating_sub(1000) || ms > seek.target_ms + advance + 1500
            })
    }

    fn synced(&self) -> Option<&[(u64, String)]> {
        match &self.lyrics {
            Some(Lyrics::Synced(lines)) => Some(lines),
            _ => None,
        }
    }

    /// The line being sung; None before the first one and in instrumental passages.
    fn sung(&self) -> Option<&str> {
        let [_, current, _] = lyrics::around(self.synced()?, self.position()?);
        current.filter(|words| !words.is_empty())
    }

    /// Whether the open look moves with the clock: a playing track before its end, with a slider or synced lyrics.
    fn ticking(&self) -> bool {
        if self.seek.is_some() {
            return true;
        }
        let Some(state) = self.state.as_ref().filter(|s| s.playing) else { return false };
        let shown = logic::seek_fraction(state, None).is_some() || self.synced().is_some();
        shown && self.position().is_some_and(|p| state.duration_ms.is_none_or(|d| p < d))
    }

    /// What a tick can change on screen: the seek position and the current lyrics line.
    fn shown(&self) -> (Option<u64>, Option<usize>) {
        let position = self.position();
        let line = self.synced().zip(position).and_then(|(lines, p)| lyrics::current_index(lines, p));
        let slider = self.state.as_ref().is_some_and(|s| logic::seek_fraction(s, None).is_some());
        (position.filter(|_| slider), line)
    }

    fn tick(&mut self, now: i64) -> bool {
        if !self.ticking() {
            return false;
        }
        let Some(since) = self.since else {
            // The first tick after a report: the reported position holds now.
            self.since = Some(now);
            return false;
        };
        let before = self.shown();
        self.elapsed = u64::try_from(now - since).unwrap_or(0);
        if self
            .seek
            .as_ref()
            .is_some_and(|s| self.elapsed < s.started || self.elapsed - s.started >= SEEK_TIMEOUT_SECONDS)
        {
            self.seek = None;
        }
        self.shown() != before
    }
}

impl Bit for Media {
    fn title(&self) -> String {
        "Media".into()
    }

    fn needs(&self) -> Vec<Need> {
        let mut needs = vec![Need::Media, Need::Audio];
        if self.ticking() {
            needs.push(Need::Clock { seconds: true });
        }
        if let (Some(key), Some(url)) = (&self.lyrics_key, &self.lyrics_url) {
            needs.push(Need::Output { key: key.clone(), source: Source::Url(url.clone()), every_ms: 0 });
        }
        needs
    }

    fn live(&self) -> Option<Activity> {
        let state = self.state.as_ref().filter(|s| s.playing)?;
        Some(Activity { look: view::live(state, self.sung(), self.bars), level: Level::Ambient })
    }

    fn glance(&self) -> Vec<Glance> {
        let song = self.state.as_ref().map(|state| Glance::Wide(view::glance(&self.id, state, self.position())));
        song.into_iter().collect()
    }

    fn update(&mut self, event: &Event) -> bool {
        match event {
            Event::Command(invocation) if invocation.name == "media.seek" => invocation
                .arg
                .as_deref()
                .and_then(|arg| arg.parse::<f32>().ok())
                .is_some_and(|fraction| fraction.is_finite() && self.seek(fraction)),
            Event::Media(state) if *state != self.state || self.seek.is_some() => {
                if state.as_ref().is_some_and(|next| self.stale_report(next)) {
                    return false;
                }
                self.seek = None;
                self.state = state.clone();
                (self.since, self.elapsed) = (None, 0);
                let url = self.lyrics_key.as_ref().and(self.state.as_ref()).and_then(logic::lyrics_url);
                if url != self.lyrics_url {
                    (self.lyrics_url, self.lyrics) = (url, None);
                }
                true
            }
            Event::Time(now) => self.tick(now.epoch_seconds() - i64::from(now.utc_offset_minutes) * 60),
            Event::Audio(audio) => {
                // Mixer levels, sessions and microphone changes don't affect the output picker.
                let devices = audio.devices != self.audio.devices;
                let default = audio.default != self.audio.default;
                if devices {
                    self.audio.devices.clone_from(&audio.devices);
                }
                if default {
                    self.outputs_open = false;
                    self.audio.default.clone_from(&audio.default);
                }
                devices || default
            }
            Event::Output { key, result } if self.lyrics_url.is_some() && self.lyrics_key.as_ref() == Some(key) => {
                let lyrics = Lyrics::from_answer(result);
                let changed = self.lyrics.as_ref() != Some(&lyrics);
                self.lyrics = Some(lyrics);
                changed
            }
            _ => false,
        }
    }

    fn command(&mut self, name: &str, _: Option<&str>) -> bool {
        if name == "outputs" {
            self.outputs_open = !self.outputs_open;
        }
        name == "outputs"
    }

    fn closed(&self) -> Node {
        view::closed(self.state.as_ref(), self.bars)
    }

    fn open(&self) -> Option<Node> {
        if self.state.is_none() && self.audio.devices.is_empty() {
            return None;
        }
        let lyrics = self.lyrics.as_ref().filter(|_| self.state.is_some());
        let outputs = view::Outputs { id: &self.id, audio: &self.audio, open: self.outputs_open };
        Some(view::open(self.state.as_ref(), self.position(), lyrics, &outputs, self.bars))
    }

    fn tooltip(&self) -> Option<String> {
        Some(match &self.state {
            None => "Nothing playing".into(),
            Some(state) => {
                let mut label = logic::label(state);
                let app = state.app.trim();
                if !app.is_empty() && label != app {
                    label.push('\n');
                    label.push_str(app);
                }
                label
            }
        })
    }

    fn click(&self, click: Click) -> Response {
        match (click, &self.state) {
            (Click::Left, Some(_)) => Response::ToggleOpen,
            (Click::Left, None) if !self.audio.devices.is_empty() => Response::ToggleOpen,
            (Click::Middle, Some(state)) if state.can_play_pause => Response::Do(Action::command("media.play_pause")),
            _ => Response::Nothing,
        }
    }
}

#[cfg(test)]
mod tests {
    use mochi_core::command::Invocation;
    use mochi_core::time::LocalTime;

    use super::*;

    fn bit_with(options: &str) -> Box<dyn Bit> {
        let locale = mochi_core::time::LocaleNames::english();
        create(&toml::from_str(options).unwrap(), &BitContext { id: "media", locale: &locale }).unwrap()
    }

    fn bit() -> Box<dyn Bit> {
        bit_with("")
    }

    fn sample_state() -> MediaState {
        let Event::Media(Some(state)) = (KIND.sample)().remove(0) else { unreachable!() };
        state
    }

    fn at(seconds: i64) -> Event {
        Event::Time(LocalTime::from_epoch_seconds(1_800_000_000 + seconds))
    }

    fn ticks(bit: &dyn Bit) -> bool {
        bit.needs().contains(&Need::Clock { seconds: true })
    }

    #[test]
    fn nothing_playing() {
        let bit = bit();
        assert!(bit.closed().texts().is_empty());
        assert_eq!(bit.tooltip().as_deref(), Some("Nothing playing"));
        assert_eq!(bit.click(Click::Middle), Response::Nothing);
        assert_eq!((bit.open(), bit.click(Click::Left)), (None, Response::Nothing));
        assert_eq!(bit.needs(), [Need::Media, Need::Audio]);
    }

    #[test]
    fn playing() {
        let mut bit = bit();
        let events = (KIND.sample)();
        assert!(bit.update(&events[0]));
        assert!(!bit.update(&events[0]));
        assert_eq!(bit.closed().texts(), ["Teardrop — Massive Attack"]);
        let actions = bit.open().unwrap().actions();
        let names: Vec<_> = ["media.seek", "media.previous", "media.play_pause", "media.next"]
            .iter()
            .map(|n| Action::command(*n))
            .collect();
        assert_eq!(actions, names);
        assert_eq!(bit.click(Click::Middle), Response::Do(Action::command("media.play_pause")));
    }

    #[test]
    fn live_only_while_playing() {
        let mut bit = bit();
        assert_eq!(bit.live(), None);
        let mut state = sample_state();
        bit.update(&Event::Media(Some(state.clone())));
        let live = bit.live().unwrap();
        assert_eq!((live.look.texts(), live.level), (vec!["Teardrop — Massive Attack"], Level::Ambient));
        state.playing = false;
        bit.update(&Event::Media(Some(state)));
        assert_eq!(bit.live(), None);
    }

    #[test]
    fn the_cover_lights_the_open_look_and_bars_move_only_while_playing() {
        /// The covers, lights and bars in a look, the bars as whether they move.
        fn parts(node: &Node) -> (usize, usize, Vec<bool>) {
            let (mut covers, mut lights, mut bars) = (0, 0, Vec::new());
            node.visit(&mut |node| match node {
                Node::Picture { .. } => covers += 1,
                Node::Glow { .. } => lights += 1,
                Node::Bars { playing, .. } => bars.push(*playing),
                _ => {}
            });
            (covers, lights, bars)
        }
        let mut bit = bit();
        let mut state = sample_state();
        bit.update(&Event::Media(Some(state.clone())));
        assert_eq!(parts(&bit.live().unwrap().look), (1, 0, vec![true]));
        assert_eq!(parts(&bit.open().unwrap()), (1, 1, vec![true]));
        assert_eq!(parts(&bit.closed()), (1, 0, vec![true]));
        state.playing = false;
        bit.update(&Event::Media(Some(state.clone())));
        assert_eq!(parts(&bit.closed()), (1, 0, vec![false]), "still bars say it is paused");
        // Covers often come a moment after the title, and must show even while a seek waits for its answer.
        state.art = None;
        assert!(bit.update(&Event::Media(Some(state.clone()))));
        assert_eq!(parts(&bit.open().unwrap()), (0, 0, vec![false]));
        bit.update(&Event::Command(mochi_core::command::Invocation::with_arg("media.seek", "0.9")));
        state.art = Some(sample_cover());
        assert!(bit.update(&Event::Media(Some(state.clone()))));
        assert_eq!(parts(&bit.open().unwrap()).0, 1);

        let locale = mochi_core::time::LocaleNames::english();
        let options = toml::from_str("bars = false").unwrap();
        let mut still = create(&options, &BitContext { id: "media", locale: &locale }).unwrap();
        state.playing = true;
        still.update(&Event::Media(Some(state)));
        for look in [still.live().unwrap().look, still.open().unwrap(), still.closed()] {
            assert_eq!(parts(&look).2, Vec::<bool>::new());
        }
    }

    #[test]
    fn no_slider_without_seeking() {
        let mut bit = bit();
        let state = MediaState { title: "Radio".into(), can_play_pause: true, playing: true, ..Default::default() };
        bit.update(&Event::Media(Some(state)));
        assert_eq!(bit.open().unwrap().actions(), [Action::command("media.play_pause")]);
        assert!(!ticks(&*bit), "nothing on screen moves");
    }

    #[test]
    fn position_ticks_while_playing() {
        let mut bit = bit();
        let mut state = sample_state();
        bit.update(&Event::Media(Some(state.clone())));
        assert!(ticks(&*bit));
        assert!(!bit.update(&at(0)), "the first tick only marks when the report holds");
        let times = |bit: &dyn Bit| {
            let open = bit.open().unwrap();
            open.texts().into_iter().filter(|t| t.contains(':')).map(str::to_owned).collect::<Vec<_>>()
        };
        assert_eq!(times(&*bit), ["1:35", "5:30"]);
        assert!(bit.update(&at(2)));
        assert!(!bit.update(&at(2)), "the same second again changes nothing");
        assert_eq!(times(&*bit), ["1:37", "5:30"]);
        let mut slider = None;
        bit.open().unwrap().visit(&mut |node| {
            if let Node::Slider { command, value, .. } = node
                && command == "media.seek"
            {
                slider = Some(*value);
            }
        });
        assert_eq!(slider, Some(97.0 / 330.0));

        // Never past the end, and no more ticks once there.
        assert!(bit.update(&at(10_000)));
        assert_eq!(times(&*bit), ["5:30", "5:30"]);
        assert!(!ticks(&*bit));

        // A new report starts over from its own position.
        state.position_ms = Some(60_000);
        assert!(bit.update(&Event::Media(Some(state.clone()))));
        assert!(!bit.update(&at(10_001)));
        assert!(bit.update(&at(10_003)));
        assert_eq!(times(&*bit), ["1:02", "5:30"]);

        // Pausing freezes the position and stops the ticks.
        state.playing = false;
        state.position_ms = Some(62_500);
        assert!(bit.update(&Event::Media(Some(state))));
        assert!(!ticks(&*bit));
        assert!(!bit.update(&at(10_010)));
        assert_eq!(times(&*bit), ["1:02", "5:30"]);
    }

    fn seek(fraction: &str) -> Event {
        Event::Command(mochi_core::command::Invocation::with_arg("media.seek", fraction))
    }

    #[test]
    fn latest_seek_advances_through_stale_reports_until_confirmed() {
        let mut bit = bit();
        let mut state = sample_state();
        bit.update(&Event::Media(Some(state.clone())));
        bit.update(&at(0));
        bit.update(&at(10));
        bit.update(&seek("0.5"));
        assert!(bit.open().unwrap().texts().contains(&"2:45"));
        bit.update(&seek("0.2"));
        state.position_ms = Some(165_000);
        assert!(!bit.update(&Event::Media(Some(state.clone()))));
        bit.update(&at(12));
        assert!(bit.open().unwrap().texts().contains(&"1:08"));
        state.position_ms = Some(68_500);
        bit.update(&Event::Media(Some(state.clone())));
        state.position_ms = Some(10_000);
        bit.update(&Event::Media(Some(state)));
        assert!(bit.open().unwrap().texts().contains(&"0:10"));
    }

    #[test]
    fn paused_seek_waits_for_confirmation_but_not_forever_or_across_tracks() {
        let mut bit = bit();
        let mut state = sample_state();
        state.playing = false;
        bit.update(&Event::Media(Some(state.clone())));
        bit.update(&seek("1"));
        assert!(ticks(&*bit));
        bit.update(&at(0));
        bit.update(&at(3));
        assert_eq!(bit.open().unwrap().texts().iter().filter(|&&t| t == "5:30").count(), 2);
        bit.update(&at(9));
        assert!(bit.open().unwrap().texts().contains(&"1:35"));
        assert!(!ticks(&*bit));
        bit.update(&seek("0.5"));
        bit.update(&at(100));
        assert!(bit.open().unwrap().texts().contains(&"2:45"));
        state.title = "Another track".into();
        state.position_ms = Some(0);
        bit.update(&Event::Media(Some(state)));
        assert!(bit.open().unwrap().texts().contains(&"0:00"));
        assert!(!ticks(&*bit));
    }

    #[test]
    fn playback_uses_elapsed_time_across_a_clock_change() {
        let mut bit = bit();
        bit.update(&Event::Media(Some(sample_state())));
        bit.update(&at(0));
        let Event::Time(mut next) = at(3603) else { unreachable!() };
        next.utc_offset_minutes = 60;
        bit.update(&Event::Time(next));
        assert!(bit.open().unwrap().texts().contains(&"1:38"));
    }

    #[test]
    fn a_session_without_track_details_shows_its_app_once() {
        let mut bit = bit();
        bit.update(&Event::Media(Some(MediaState { app: "Radio".into(), ..Default::default() })));
        assert_eq!(bit.tooltip().as_deref(), Some("Radio"));
        assert_eq!(bit.open().unwrap().texts(), ["Radio"]);
    }

    #[test]
    fn output_devices() {
        let mut bit = bit();
        let audio = (KIND.sample)().remove(1);
        assert!(bit.update(&audio));
        assert!(!bit.update(&audio));
        let Event::Audio(mut other) = audio else { unreachable!() };
        other.default_input = Some("microphone".into());
        assert!(!bit.update(&Event::Audio(other.clone())));
        // Nothing playing, yet the outputs can be switched.
        assert_eq!(bit.click(Click::Left), Response::ToggleOpen);
        let list = Action::command("bit.media.outputs");
        let open = bit.open().unwrap();
        assert_eq!(open.actions(), std::slice::from_ref(&list), "one row until asked for the rest");
        assert!(open.texts().contains(&"Speakers (Realtek(R) Audio)"));
        assert!(bit.command("outputs", None));
        let open = bit.open().unwrap();
        let to = |id: &str| Action::Command(Invocation::with_arg("media.output", id));
        assert_eq!(open.actions(), [list.clone(), to("{speakers}"), to("{headphones}")]);
        let mut chosen = Vec::new();
        open.visit(&mut |node| {
            if let Node::List(items) = node {
                chosen.extend(items.iter().map(|item| item.selected));
            }
        });
        assert_eq!(chosen, [true, false], "the default is marked");
        other.default = Some("{headphones}".into());
        assert!(bit.update(&Event::Audio(other)));
        let open = bit.open().unwrap();
        assert_eq!(open.actions(), [list], "choosing one closes the list");
        assert!(open.texts().contains(&"Headphones (WH-1000XM4)"));

        let one = AudioState {
            devices: vec![AudioDevice { id: "{a}".into(), name: "Speakers".into() }],
            default: Some("{a}".into()),
            ..AudioState::default()
        };
        assert!(bit.update(&Event::Audio(one)));
        let open = bit.open().unwrap();
        assert!(open.texts().contains(&"Nothing playing") && open.texts().contains(&"Speakers"));
        assert!(open.actions().is_empty());
    }

    #[test]
    fn lyrics_follow_the_track() {
        let events = (KIND.sample)();
        let mut off = bit();
        off.update(&events[0]);
        assert!(!off.update(&events[2]), "lyrics are off by default");
        assert!(!off.needs().iter().any(|n| matches!(n, Need::Output { .. })));

        let mut bit = bit_with("lyrics = true");
        assert!(!bit.update(&events[2]), "no track, no lyrics");
        bit.update(&events[0]);
        let source = Source::Url(
            "https://lrclib.net/api/get?artist_name=Massive%20Attack&track_name=Teardrop&album_name=Mezzanine\
             &duration=330"
                .into(),
        );
        assert!(bit.needs().contains(&Need::Output { key: "media:lyrics".into(), source, every_ms: 0 }));
        assert!(bit.update(&events[2]));
        assert!(!bit.update(&events[2]));
        // At 1:35 the second line is sung.
        let open = bit.open().unwrap();
        let mut lines = Vec::new();
        open.visit(&mut |node| {
            if let Node::Text(t) = node
                && t.text.ends_with(" line")
            {
                lines.push((t.text.as_str(), t.bold));
            }
        });
        assert_eq!(lines, [("First line", false), ("Second line", true), ("Third line", false)]);

        // The closed Blob sings along.
        let live = |bit: &dyn Bit| bit.live().unwrap().look.texts().concat();
        assert_eq!(live(bit.as_ref()), "Second line");

        // The lines move on with the position.
        bit.update(&at(0));
        assert!(bit.update(&at(5)));
        assert!(bit.open().unwrap().texts().contains(&"Third line"));
        assert_eq!(live(bit.as_ref()), "Third line");
        let mut early = sample_state();
        early.position_ms = Some(10_000);
        bit.update(&Event::Media(Some(early)));
        assert_eq!(live(bit.as_ref()), "Teardrop — Massive Attack", "the song until the first line");

        // Another track drops the old lyrics; an error shows that none were found.
        let mut state = sample_state();
        state.title = "Angel".into();
        assert!(bit.update(&Event::Media(Some(state))));
        assert!(!bit.open().unwrap().texts().iter().any(|t| t.ends_with(" line")));
        assert!(bit.update(&Event::Output { key: "media:lyrics".into(), result: Err("Not found".into()) }));
        assert!(bit.open().unwrap().texts().contains(&"No lyrics found"));
    }
}
