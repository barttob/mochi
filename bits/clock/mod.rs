//! The clock Bit: the time and date in a Windows picture, with a month calendar when open.

mod config;
pub(crate) mod logic;
mod view;

use mochi_core::events::{Event, Need};
use mochi_core::time::{self, LocalTime, LocaleNames};
use mochi_ui::Node;

use crate::bit::{Bit, BitContext, Click, Kind, Response};
use crate::options::{OptionError, Options};
use config::Config;
use logic::Piece;

pub const KIND: Kind = Kind {
    name: "clock",
    summary: "The time and date, with a month calendar when open",
    create,
    sample: || vec![Event::Time(SAMPLE_TIME)],
};

const SAMPLE_TIME: LocalTime =
    LocalTime { year: 2026, month: 2, day: 5, weekday: 4, hour: 9, minute: 41, second: 0, utc_offset_minutes: 60 };

fn create(options: &Options, ctx: &BitContext) -> Result<Box<dyn Bit>, OptionError> {
    Ok(Box::new(Clock::new(Config::read(options, ctx.locale)?, ctx)))
}

struct Clock {
    id: String,
    locale: LocaleNames,
    pieces: Vec<Piece>,
    default_format: bool,
    short_time: Vec<Piece>,
    long_date: Vec<Piece>,
    seconds: bool,
    now: Option<LocalTime>,
    text: String,
    /// The month the calendar shows.
    shown: (u16, u8),
}

impl Clock {
    fn new(config: Config, ctx: &BitContext) -> Self {
        let pieces = logic::parse(&config.format);
        let short_time = logic::parse(&ctx.locale.short_time);
        Self {
            id: ctx.id.to_string(),
            locale: ctx.locale.clone(),
            seconds: logic::uses_seconds(&pieces) || logic::uses_seconds(&short_time),
            short_time,
            default_format: config.default_format,
            pieces,
            long_date: logic::parse("dddd d MMMM yyyy"),
            now: None,
            text: String::new(),
            shown: (0, 0),
        }
    }

    fn current_month(&self) -> (u16, u8) {
        self.now.map_or(self.shown, |t| (t.year, t.month))
    }

    /// Shows `month`; true when the calendar changed.
    fn show(&mut self, month: (u16, u8)) -> bool {
        std::mem::replace(&mut self.shown, month) != month
    }
}

impl Bit for Clock {
    fn title(&self) -> String {
        "Calendar".into()
    }

    fn needs(&self) -> Vec<Need> {
        vec![Need::Clock { seconds: self.seconds }]
    }

    fn update(&mut self, event: &Event) -> bool {
        match event {
            Event::Time(time) => {
                let text = logic::render(&self.pieces, time, &self.locale);
                let header = |t: &LocalTime| (t.year, t.month, t.day, t.hour, t.minute, t.utc_offset_minutes);
                let header_changed = self.now.as_ref().map(header) != Some(header(time))
                    || (self.seconds && self.now.is_some_and(|t| t.second != time.second));
                let new_month = self.now.map(|t| (t.year, t.month)) != Some((time.year, time.month));
                self.now = Some(*time);
                if new_month {
                    self.show((time.year, time.month));
                }
                let text_changed = text != self.text;
                self.text = text;
                text_changed || header_changed
            }
            Event::Command(invocation) if invocation.name == format!("bit.{}.open", self.id) => {
                self.show(self.current_month())
            }
            _ => false,
        }
    }

    fn closed(&self) -> Node {
        view::closed(self.now.map(|_| self.text.as_str()), self.default_format)
    }

    fn open(&self) -> Option<Node> {
        let now = self.now?;
        let clock = logic::render(&self.short_time, &now, &self.locale);
        let date = logic::render(&self.long_date, &now, &self.locale);
        Some(view::calendar(&self.id, self.shown, now, clock, date, &self.locale))
    }

    fn tooltip(&self) -> Option<String> {
        self.now.map(|t| logic::render(&self.long_date, &t, &self.locale))
    }

    fn click(&self, click: Click) -> Response {
        match click {
            Click::Left => Response::ToggleOpen,
            Click::Right => Response::Do(view::settings()),
            Click::Middle => Response::Nothing,
        }
    }

    fn command(&mut self, name: &str, _arg: Option<&str>) -> bool {
        match name {
            "previous_month" | "next_month" if self.shown.1 != 0 => {
                let delta = if name == "next_month" { 1 } else { -1 };
                self.show(time::step_month(self.shown.0, self.shown.1, delta))
            }
            "today" => self.show(self.current_month()),
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use mochi_core::command::{Action, Invocation};

    use super::*;

    fn clock(options: &str) -> Box<dyn Bit> {
        let locale = LocaleNames::english();
        create(&toml::from_str(options).unwrap(), &BitContext { id: "clock", locale: &locale }).unwrap()
    }

    fn time(month: u8, day: u8, minute: u8, second: u8) -> LocalTime {
        let weekday = time::weekday(2026, month, day);
        LocalTime { year: 2026, month, day, weekday, hour: 9, minute, second, ..Default::default() }
    }

    #[test]
    fn asks_for_seconds_only_when_shown() {
        assert_eq!(clock("").needs(), [Need::Clock { seconds: false }]);
        assert_eq!(clock("format = \"HH:mm:ss\"").needs(), [Need::Clock { seconds: true }]);
    }

    #[test]
    fn redraws_only_when_the_text_or_date_changes() {
        let mut bit = clock("");
        assert!(bit.update(&Event::Time(time(2, 5, 41, 0))));
        assert_eq!(bit.closed().texts(), ["09:41", "Thu 5 Feb"]);
        let mut custom = clock("format = \"HH:mm  ddd d MMM\"");
        custom.update(&Event::Time(time(2, 5, 41, 0)));
        assert_eq!(custom.closed().texts(), ["09:41  Thu 5 Feb"]);
        assert!(!bit.update(&Event::Time(time(2, 5, 41, 30))));
        assert!(bit.update(&Event::Time(time(2, 5, 42, 0))));
        assert!(!bit.update(&Event::Power(Default::default())));
        assert_eq!(bit.tooltip().as_deref(), Some("Thursday 5 February 2026"));
    }

    #[test]
    fn navigates_months_and_comes_back() {
        let mut bit = clock("");
        bit.update(&Event::Time(time(2, 5, 0, 0)));
        assert!(bit.open().unwrap().texts().contains(&"February 2026"));
        assert!(bit.command("next_month", None));
        assert!(bit.open().unwrap().texts().contains(&"March 2026"));
        assert!(bit.command("previous_month", None));
        assert!(bit.command("previous_month", None));
        assert!(bit.open().unwrap().texts().contains(&"January 2026"));
        assert!(bit.command("today", None));
        assert!(!bit.command("today", None));
        bit.command("next_month", None);
        assert!(bit.update(&Event::Command(Invocation::new("bit.clock.open"))));
        assert!(bit.open().unwrap().texts().contains(&"February 2026"));
        bit.command("next_month", None);
        bit.command("next_month", None);
        bit.update(&Event::Time(time(3, 1, 0, 0)));
        assert!(bit.open().unwrap().texts().contains(&"March 2026"));
    }

    #[test]
    fn highlights_today() {
        let mut bit = clock("");
        bit.update(&Event::Time(time(2, 5, 0, 0)));
        let open = bit.open().unwrap();
        let cells = crate::month::cells(&open);
        assert_eq!(cells.len(), 7 + 6 + 28);
        assert_eq!(cells[0].texts(), ["Mon"]);
        assert_eq!(cells[1].texts(), ["Tue"]);
        assert_eq!(cells[3].texts(), ["Thu"]);
        assert!(open.actions().contains(&Action::command("bit.clock.today")));
        assert!(matches!(cells[7], Node::Spacer(_)));
        let today = cells.iter().find(|c| c.texts() == ["5"]).unwrap();
        assert!(matches!(today, Node::Group { style: mochi_ui::node::GroupStyle::Tile(mochi_ui::Tone::Accent), .. }));
        bit.command("next_month", None);
        let next = bit.open().unwrap();
        assert!(crate::month::cells(&next).iter().all(|c| !matches!(c, Node::Group { .. })));
    }

    #[test]
    fn date_only_bar_keeps_local_time_and_offset_current_while_browsing() {
        let mut bit = clock("format = 'dddd'");
        let mut now = LocalTime { utc_offset_minutes: 330, ..time(2, 5, 41, 0) };
        bit.update(&Event::Time(now));
        bit.command("next_month", None);
        now.minute += 1;
        assert!(bit.update(&Event::Time(now)));
        assert!(bit.open().unwrap().texts().contains(&"UTC+5:30"));
        now.utc_offset_minutes = -210;
        assert!(bit.update(&Event::Time(now)));
        assert_eq!(bit.closed().texts(), ["Thursday"]);
        let open = bit.open().unwrap();
        assert!(open.texts().starts_with(&["09:42", "UTC-3:30", "Thursday 5 February 2026", "March 2026"]));
        assert!(open.actions().contains(&Action::Open("ms-settings:dateandtime".into())));
    }
}
