//! The media Bit: what is playing, with transport controls and a position slider when open.

mod config;
mod logic;
mod view;

use mochi_core::command::Action;
use mochi_core::events::{Event, MediaState, Need};
use mochi_ui::Node;

use crate::bit::{Activity, Bit, BitContext, Click, Kind, Level, Response};
use crate::options::{OptionError, Options};

pub const KIND: Kind = Kind {
    name: "media",
    summary: "What is playing, with previous, play/pause, next and a position slider when open",
    create,
    sample: || {
        vec![Event::Media(Some(MediaState {
            app: "Spotify".into(),
            title: "Teardrop".into(),
            artist: "Massive Attack".into(),
            album: "Mezzanine".into(),
            playing: true,
            can_previous: true,
            can_next: true,
            can_play_pause: true,
            can_seek: true,
            position_ms: Some(95_000),
            duration_ms: Some(330_000),
        }))]
    },
};

fn create(options: &Options, _ctx: &BitContext) -> Result<Box<dyn Bit>, OptionError> {
    config::read(options)?;
    Ok(Box::new(Media { state: None }))
}

struct Media {
    state: Option<MediaState>,
}

impl Bit for Media {
    fn title(&self) -> String {
        "Media".into()
    }

    fn needs(&self) -> Vec<Need> {
        vec![Need::Media]
    }

    fn live(&self) -> Option<Activity> {
        let state = self.state.as_ref().filter(|s| s.playing)?;
        Some(Activity { look: view::live(state), level: Level::Ambient })
    }

    fn update(&mut self, event: &Event) -> bool {
        match event {
            Event::Media(state) if *state != self.state => {
                self.state = state.clone();
                true
            }
            _ => false,
        }
    }

    fn closed(&self) -> Node {
        view::closed(self.state.as_ref())
    }

    fn open(&self) -> Option<Node> {
        self.state.as_ref().map(view::open)
    }

    fn tooltip(&self) -> Option<String> {
        Some(match &self.state {
            None => "Nothing playing".into(),
            Some(state) if state.app.is_empty() => logic::label(state),
            Some(state) => format!("{}\n{}", logic::label(state), state.app),
        })
    }

    fn click(&self, click: Click) -> Response {
        match (click, &self.state) {
            (Click::Left, Some(_)) => Response::ToggleOpen,
            (Click::Middle, Some(state)) if state.can_play_pause => Response::Do(Action::command("media.play_pause")),
            _ => Response::Nothing,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bit() -> Box<dyn Bit> {
        let locale = mochi_core::time::LocaleNames::english();
        create(&Options::new(), &BitContext { id: "media", locale: &locale }).unwrap()
    }

    #[test]
    fn nothing_playing() {
        let bit = bit();
        assert!(bit.closed().texts().is_empty());
        assert_eq!(bit.tooltip().as_deref(), Some("Nothing playing"));
        assert_eq!(bit.click(Click::Middle), Response::Nothing);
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
        let Event::Media(Some(mut state)) = (KIND.sample)().remove(0) else { unreachable!() };
        bit.update(&Event::Media(Some(state.clone())));
        let live = bit.live().unwrap();
        assert_eq!((live.look.texts(), live.level), (vec!["Teardrop — Massive Attack"], Level::Ambient));
        state.playing = false;
        bit.update(&Event::Media(Some(state)));
        assert_eq!(bit.live(), None);
    }

    #[test]
    fn no_slider_without_seeking() {
        let mut bit = bit();
        let state = MediaState { title: "Radio".into(), can_play_pause: true, ..Default::default() };
        bit.update(&Event::Media(Some(state)));
        assert_eq!(bit.open().unwrap().actions(), [Action::command("media.play_pause")]);
    }
}
