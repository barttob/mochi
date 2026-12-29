//! The weather Bit's looks: the sky and temperature on the Bar; now, the next hours and the next days when open.

use mochi_core::command::Action;
use mochi_core::time::LocaleNames;
use mochi_glaze::TextSize;
use mochi_ui::{Align, Node, Tone, glyph};

use super::logic::{Day, Forecast, Hour};
use crate::lane;
use mochi_core::picture::{parse, render};

const WIDTH: f32 = 356.0;
const INNER: f32 = WIDTH - 20.0;

pub fn closed(forecast: Option<&Forecast>) -> Node {
    match forecast {
        Some(forecast) => Node::Row {
            children: vec![
                Node::text(forecast.now.sky.icon()).shaded().into(),
                Node::text(degrees(forecast.now.temperature)).bold().into(),
            ],
            gap: Some(6.0),
        },
        None => Node::icon_sized(glyph::CLOUD, TextSize::Body, Tone::Muted),
    }
}

pub fn degrees(temperature: i32) -> String {
    format!("{temperature}°")
}

/// Before there is a forecast: `line` says why, and `settings` offers mochi.toml.
pub fn message(line: &str, settings: bool) -> Node {
    let mut children =
        vec![Node::icon_sized(glyph::CLOUD, TextSize::Title, Tone::Muted), Node::text(line).max_width(INNER).into()];
    if settings {
        children.push(Node::text("In mochi.toml:").size(TextSize::Caption).tone(Tone::Muted).into());
        children.push(Node::text("[bit.weather]  place = \"Kraków\"").max_width(INNER).into());
        let open = Node::text("Open mochi.toml").bold().into();
        children.push(Node::button(open, "Open mochi.toml", Action::command("config.open")));
    }
    let children = vec![lane(INNER, Node::Column { children, gap: Some(8.0), align: Align::Centre }, Align::Centre)];
    Node::card(Node::Column { children, gap: Some(0.0), align: Align::Start })
}

pub fn open(place: &str, forecast: &Forecast, wind: &str, problem: Option<&str>, locale: &LocaleNames) -> Node {
    let mut children = vec![now(place, forecast, wind), hours(&forecast.hours, locale), days(&forecast.days, locale)];
    if let Some(problem) = problem {
        children.push(Node::row([
            Node::icon_sized(glyph::WARNING, TextSize::Caption, Tone::Warning),
            Node::text(problem).size(TextSize::Caption).tone(Tone::Muted).max_width(WIDTH - 30.0).into(),
        ]));
    }
    let at = render(&parse(&locale.short_time), &forecast.at, locale);
    let source = Node::text(format!("{at} · Open-Meteo.com")).size(TextSize::Caption).tone(Tone::Muted).into();
    let source = Node::button(source, "Open-Meteo.com", Action::Open("https://open-meteo.com/".into()));
    children.push(lane(WIDTH, source, Align::Centre));
    Node::Column { children, gap: Some(8.0), align: Align::Start }
}

fn now(place: &str, forecast: &Forecast, wind: &str) -> Node {
    let now = &forecast.now;
    let words = INNER - 72.0;
    let mut lines = Vec::with_capacity(4);
    if !place.is_empty() {
        lines.push(Node::text(place).size(TextSize::Subtitle).heading().max_width(words).into());
    }
    lines.push(Node::text(degrees(now.temperature)).size(TextSize::Display).bold().into());
    let feels = format!("{}, feels like {}", now.sky.words(), degrees(now.feels));
    lines.push(Node::text(feels).max_width(words).into());
    let mut details = format!("{} {wind}  ·  {}% humid", now.wind, now.humidity);
    if let Some(today) = forecast.days.first() {
        details = format!("Today {} to {}  ·  {details}", degrees(today.low), degrees(today.high));
    }
    lines.push(Node::text(details).size(TextSize::Caption).tone(Tone::Muted).max_width(words).into());
    let lines = Node::Column { children: lines, gap: Some(3.0), align: Align::Start };
    let sky = Node::text(now.sky.icon()).size(TextSize::Emblem).shaded().into();
    Node::card(Node::Row {
        children: vec![lane(words, lines, Align::Start), lane(INNER - words, sky, Align::End)],
        gap: Some(0.0),
    })
}

fn hours(hours: &[Hour], locale: &LocaleNames) -> Node {
    let time = parse(&locale.short_time);
    let width = INNER / hours.len().max(1) as f32;
    let hour = |hour: &Hour| {
        let small = |text: String, tone| Node::text(text).size(TextSize::Caption).tone(tone).max_width(width).into();
        Node::Column {
            children: vec![
                lane(width, small(render(&time, &hour.at, locale), Tone::Muted), Align::Centre),
                Node::text(hour.sky.icon()).size(TextSize::Subtitle).shaded().into(),
                Node::text(degrees(hour.temperature)).bold().into(),
                small(rain(hour.rain), Tone::Muted),
            ],
            gap: Some(4.0),
            align: Align::Centre,
        }
    };
    Node::card(Node::Row { children: hours.iter().map(hour).collect(), gap: Some(0.0) })
}

/// The chance of rain, once it is worth a thought.
fn rain(percent: i32) -> String {
    if percent < 10 { " ".into() } else { format!("{percent}%") }
}

fn days(days: &[Day], locale: &LocaleNames) -> Node {
    let coldest = days.iter().map(|day| day.low).min().unwrap_or(0);
    let warmest = days.iter().map(|day| day.high).max().unwrap_or(0);
    let track = 96.0;
    let step = track / (warmest - coldest).max(1) as f32;
    let row = |(i, day): (usize, &Day)| {
        let name = if i == 0 { "Today" } else { locale.days_short[usize::from(day.weekday % 7)].as_str() };
        let name = Node::text(name).max_width(70.0);
        // Where the day's temperatures lie among those of all the days.
        let width = ((day.high - day.low) as f32 * step).max(4.0);
        let range = Node::Row {
            children: vec![Node::Spacer(0.0), Node::Progress { value: 1.0, width, tone: Tone::Accent }],
            gap: Some((day.low - coldest) as f32 * step),
        };
        let small = Node::text(rain(day.rain)).size(TextSize::Caption).tone(Tone::Muted).into();
        Node::Row {
            children: vec![
                lane(74.0, if i == 0 { name.bold() } else { name }.into(), Align::Start),
                lane(30.0, Node::text(day.sky.icon()).shaded().into(), Align::Start),
                lane(44.0, small, Align::Start),
                lane(38.0, Node::text(degrees(day.low)).tone(Tone::Muted).into(), Align::End),
                Node::Spacer(8.0),
                lane(track + 4.0, range, Align::Start),
                lane(38.0, Node::text(degrees(day.high)).bold().into(), Align::End),
            ],
            gap: Some(0.0),
        }
    };
    let rows = days.iter().enumerate().map(row).collect();
    Node::card(Node::Column { children: rows, gap: Some(7.0), align: Align::Start })
}
