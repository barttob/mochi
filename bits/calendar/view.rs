//! The calendar Bit's looks: what is next on the Bar, and a month with the chosen day's events, reminders and a
//! reminder field when open.

use mochi_core::command::{Action, Invocation};
use mochi_core::time::LocaleNames;
use mochi_glaze::TextSize;
use mochi_ui::node::GroupStyle;
use mochi_ui::{Align, Node, Tone, glyph};

use super::logic::{self, Date};
use crate::home::CARD;
use crate::lane;

const WIDTH: f32 = 376.0;
const INNER: f32 = WIDTH - 20.0;

/// What the pill shows: the calendar icon and, when there is one, what comes next today.
pub fn closed(next: Option<&str>) -> Node {
    let icon = Node::icon_sized(glyph::CALENDAR, TextSize::Body, Tone::Normal);
    match next {
        Some(next) => Node::row([
            Node::icon_sized(glyph::CALENDAR, TextSize::Body, Tone::Accent),
            Node::text(next).max_width(220.0).into(),
        ]),
        None => icon,
    }
}

/// One row for the Blob: a due reminder or an event about to start, with a button to `join` its online meeting.
pub fn compact(text: &str, reminder: bool, join: Option<&str>) -> Node {
    let icon = if reminder { glyph::BELL } else { glyph::CALENDAR };
    let mut row =
        vec![Node::icon_sized(icon, TextSize::Body, Tone::Accent), Node::text(text).bold().max_width(170.0).into()];
    row.extend(join.map(|url| small_button("Join", url.to_string())));
    Node::row(row)
}

/// A filled button that opens an address, small enough for a line of text.
fn small_button(label: &str, url: String) -> Node {
    Node::Button {
        content: Box::new(Node::text(label).size(TextSize::Caption).bold().into()),
        label: label.into(),
        action: Action::Open(url),
        filled: true,
        on: None,
    }
}

/// The month grid's state.
pub struct Month<'a> {
    pub id: &'a str,
    pub shown: (u16, u8),
    pub today: Option<Date>,
    pub selected: Option<Date>,
    /// Days of the shown month (index 1 to 31) with events or reminders.
    pub marked: [bool; 32],
    pub locale: &'a LocaleNames,
}

/// A line in the chosen day's list.
pub struct Entry {
    /// `09:30` or `All day`.
    pub time: String,
    pub text: String,
    pub button: Option<EntryButton>,
}

pub enum EntryButton {
    /// `Join` or `Open`, and the address.
    Link(&'static str, String),
    /// Removes the reminder with this id.
    Remove(u64),
}

/// The open look: the month, the chosen day, feed problems, and the reminder field with its preview.
pub fn open(
    month: &Month,
    day: Option<(String, Vec<Entry>)>,
    problems: &[String],
    draft: &str,
    preview: Option<(String, bool)>,
) -> Node {
    let mut children = vec![grid(month)];
    if let Some((heading, entries)) = day {
        let title = Node::row([
            Node::icon_sized(glyph::CALENDAR, TextSize::Body, Tone::Accent),
            Node::text(heading).size(TextSize::Subtitle).heading().max_width(INNER - 30.0).into(),
        ]);
        let mut agenda = Vec::with_capacity(entries.len() + 2);
        agenda.push(lane(INNER, title, Align::Start));
        if entries.is_empty() {
            agenda.push(Node::text("Nothing planned").tone(Tone::Muted).into());
        }
        agenda.extend(entries.into_iter().map(entry));
        children.push(Node::card(Node::Column { children: agenda, gap: Some(6.0), align: Align::Start }));
    }
    children.extend(problems.iter().map(|p| {
        Node::row([
            Node::icon_sized(glyph::WARNING, TextSize::Body, Tone::Warning),
            Node::text(p).tone(Tone::Muted).max_width(300.0).into(),
        ])
    }));
    let input = reminder_field(month.id, draft, preview.as_ref(), WIDTH - 40.0);
    let bell = Node::icon_sized(glyph::BELL, TextSize::Body, Tone::Accent);
    children.push(Node::Row {
        children: vec![Node::Group { style: GroupStyle::Tile(Tone::Accent), content: Box::new(bell) }, input],
        gap: Some(9.0),
    });
    children.extend(preview.map(|preview| understood(preview, WIDTH)));
    Node::Column { children, gap: Some(10.0), align: Align::Centre }
}

fn reminder_field(id: &str, draft: &str, preview: Option<&(String, bool)>, width: f32) -> Node {
    let input = Node::input(draft, "Remind me… e.g. call Ana tomorrow 5pm", format!("bit.{id}.draft"), width);
    // Submitting clears the field. Keep an unparsed reminder editable instead of silently discarding it.
    if matches!(preview, Some((_, true))) { input.on_submit("reminders.add") } else { input }
}

/// What the field's text would make, or why it cannot.
fn understood((line, understood): (String, bool), width: f32) -> Node {
    let tone = if understood { Tone::Normal } else { Tone::Warning };
    Node::text(line).size(TextSize::Caption).tone(tone).max_width(width).into()
}

/// A day of the home tab's week.
pub struct WeekDay {
    pub date: Date,
    pub name: String,
    pub today: bool,
    pub selected: bool,
    pub marked: bool,
}

/// How many of the chosen day's entries the home tab lists.
const GLANCE_ENTRIES: usize = 3;

/// The home tab's card: this week, what the chosen day holds, and the reminder field.
pub fn glance(
    id: &str,
    heading: String,
    week: Vec<WeekDay>,
    entries: Vec<Entry>,
    draft: &str,
    preview: Option<(String, bool)>,
) -> Node {
    let title = Node::Row {
        children: vec![
            Node::icon_sized(glyph::CALENDAR, TextSize::Caption, Tone::Muted),
            lane(
                CARD - 16.0 - 44.0,
                Node::text(heading).size(TextSize::Caption).tone(Tone::Muted).bold().max_width(CARD - 60.0).into(),
                Align::Start,
            ),
            Node::icon_sized(glyph::CHEVRON_RIGHT, TextSize::Caption, Tone::Muted),
        ],
        gap: Some(6.0),
    };
    let open = Action::Command(Invocation::with_arg("blob.tab", id));
    let days = week.into_iter().map(|day| {
        let number = Node::text(day.date.2.to_string()).bold();
        let number = if day.today { number.tone(Tone::Accent) } else { number };
        let name = Node::text(day.name).size(TextSize::Caption).tone(Tone::Muted).max_width(32.0);
        let dot =
            if day.marked { Node::Progress { value: 1.0, width: 4.0, tone: Tone::Accent } } else { Node::Spacer(4.0) };
        let face = Node::Column {
            children: vec![lane(32.0, name.into(), Align::Centre), number.into(), dot],
            gap: Some(1.0),
            align: Align::Centre,
        };
        let date = logic::format_day(day.date);
        let button = Node::button(face, &date, Action::Command(Invocation::with_arg(format!("bit.{id}.day"), &date)));
        if day.selected { Node::raised(button) } else { button }
    });
    let mut children =
        vec![Node::button(title, "Calendar", open), Node::Row { children: days.collect(), gap: Some(1.0) }];
    let more = entries.len().saturating_sub(GLANCE_ENTRIES);
    if entries.is_empty() {
        let line = Node::text("Nothing planned").tone(Tone::Muted).into();
        children.push(lane(CARD - 16.0, line, Align::Start));
    }
    children.extend(entries.into_iter().take(GLANCE_ENTRIES).map(|entry| {
        let join = match entry.button {
            Some(EntryButton::Link(label, url)) => Some(small_button(label, url)),
            _ => None,
        };
        let room = CARD - 16.0 - 58.0 - if join.is_some() { 60.0 } else { 0.0 };
        let time = Node::text(entry.time).size(TextSize::Caption).tone(Tone::Muted).max_width(56.0).into();
        let mut row = vec![
            lane(58.0, time, Align::Start),
            lane(room, Node::text(entry.text).bold().max_width(room).into(), Align::Start),
        ];
        row.extend(join.map(|join| lane(60.0, join, Align::End)));
        Node::Row { children: row, gap: Some(0.0) }
    }));
    if more > 0 {
        let line = Node::text(format!("{more} more")).size(TextSize::Caption).tone(Tone::Muted).into();
        children.push(lane(CARD - 16.0, line, Align::Start));
    }
    children.push(reminder_field(id, draft, preview.as_ref(), CARD));
    children.extend(preview.map(|preview| understood(preview, CARD - 16.0)));
    Node::card(Node::Column { children, gap: Some(5.0), align: Align::Centre })
}

fn grid(month: &Month) -> Node {
    let (id, (year, number), locale) = (month.id, month.shown, month.locale);
    crate::month::grid(id, year, number, locale, |day| {
        let date = (year, number, day);
        let marked = month.marked[usize::from(day)];
        let today = month.today == Some(date);
        let selected = month.selected == Some(date);
        let text = Node::text(day.to_string());
        let text = if today || selected { text.bold() } else { text };
        let text = if today { text.tone(Tone::Accent) } else { text };
        let dot =
            if marked { Node::Progress { value: 1.0, width: 4.0, tone: Tone::Accent } } else { Node::Spacer(4.0) };
        let face = Node::Column {
            children: vec![lane(24.0, text.into(), Align::Centre), dot],
            gap: Some(1.0),
            align: Align::Centre,
        };
        let label = format!("{day} {}", locale.months[usize::from(number - 1)]);
        Node::Button {
            content: Box::new(face),
            action: Action::Command(Invocation::with_arg(format!("bit.{id}.day"), logic::format_day(date))),
            label,
            filled: selected,
            on: Some(selected),
        }
    })
}

fn entry(entry: Entry) -> Node {
    let icon = if matches!(entry.button, Some(EntryButton::Remove(_))) { glyph::BELL } else { glyph::CLOCK };
    let place = if entry.button.is_some() { 202.0 } else { 260.0 };
    let time = Node::text(entry.time).size(TextSize::Caption).tone(Tone::Muted).bold().into();
    let mut row = vec![
        Node::icon_sized(icon, TextSize::Body, Tone::Accent),
        lane(50.0, time, Align::Start),
        lane(place, Node::text(entry.text).max_width(place).into(), Align::Start),
    ];
    match entry.button {
        Some(EntryButton::Remove(id)) => {
            let remove = Action::Command(Invocation::with_arg("reminders.remove", id.to_string()));
            let remove = Node::icon_button(glyph::CLOSE, "Remove reminder", remove);
            return Node::quiet(Node::Wrap { children: row, gap: Some(8.0) }, remove, 8.0);
        }
        Some(EntryButton::Link(label, url)) => row.push(Node::Button {
            content: Box::new(Node::text(label).bold().into()),
            label: label.into(),
            action: Action::Open(url),
            filled: true,
            on: None,
        }),
        None => {}
    }
    Node::Wrap { children: row, gap: Some(8.0) }
}
