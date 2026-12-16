//! The calendar Bit's looks: what is next on the Bar, and a month with the chosen day's events, reminders and a
//! reminder field when open.

use mochi_core::command::{Action, Invocation};
use mochi_core::time::{self, LocaleNames};
use mochi_glaze::TextSize;
use mochi_ui::{Node, Tone, glyph};

use super::logic::{self, Date};

/// What the pill shows: the calendar icon and, when there is one, what comes next today.
pub fn closed(next: Option<&str>) -> Node {
    let icon = Node::icon_sized(glyph::CALENDAR, TextSize::Body, Tone::Normal);
    match next {
        Some(next) => Node::row([icon, Node::text(next).max_width(220.0).into()]),
        None => icon,
    }
}

/// One row for the Blob: a due reminder or an event about to start.
pub fn compact(text: &str) -> Node {
    Node::row([
        Node::icon_sized(glyph::CALENDAR, TextSize::Body, Tone::Accent),
        Node::text(text).max_width(170.0).into(),
    ])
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
        children.push(Node::text(heading).bold().into());
        if entries.is_empty() {
            children.push(Node::text("Nothing planned").tone(Tone::Muted).into());
        }
        children.extend(entries.into_iter().map(entry));
    }
    children.extend(problems.iter().map(|p| {
        Node::row([
            Node::icon_sized(glyph::WARNING, TextSize::Body, Tone::Warning),
            Node::text(p).tone(Tone::Muted).max_width(300.0).into(),
        ])
    }));
    let id = month.id;
    children.push(
        Node::input(draft, "Remind me… e.g. call Ana tomorrow 5pm", format!("bit.{id}.draft"), 300.0)
            .on_submit("reminders.add"),
    );
    if let Some((line, understood)) = preview {
        let tone = if understood { Tone::Normal } else { Tone::Muted };
        children.push(Node::text(line).tone(tone).max_width(320.0).into());
    }
    Node::column(children)
}

fn grid(month: &Month) -> Node {
    let (id, (year, number), locale) = (month.id, month.shown, month.locale);
    let title = format!("{} {year}", locale.months[usize::from(number.clamp(1, 12) - 1)]);
    let command = |name: &str| Action::command(format!("bit.{id}.{name}"));
    let header = Node::row([
        Node::icon_button(glyph::CHEVRON_LEFT, "Previous month", command("previous_month")),
        Node::text(title).size(TextSize::Subtitle).bold().into(),
        Node::icon_button(glyph::CHEVRON_RIGHT, "Next month", command("next_month")),
        Node::button(Node::text("Today").into(), "Today", command("today")),
    ]);
    let first = usize::from(locale.first_weekday % 7);
    let mut cells: Vec<Node> = (0..7)
        .map(|i| {
            let name = &locale.days_short[(first + i) % 7];
            Node::text(name.chars().next().map(String::from).unwrap_or_default()).tone(Tone::Muted).into()
        })
        .collect();
    cells.extend(time::month_cells(year, number, locale.first_weekday).into_iter().map(|cell| {
        let Some(day) = cell else { return Node::Spacer(0.0) };
        let date = (year, number, day);
        let mut text = Node::text(day.to_string());
        if month.marked[usize::from(day)] {
            text = text.tone(Tone::Accent);
        }
        if month.today == Some(date) {
            text = text.bold();
        }
        let label = format!("{day} {}", locale.months[usize::from(number - 1)]);
        Node::Button {
            content: Box::new(text.into()),
            action: Action::Command(Invocation::with_arg(format!("bit.{id}.day"), logic::format_day(date))),
            label,
            filled: month.selected == Some(date),
        }
    }));
    Node::column([header, Node::Grid { columns: 7, cells }])
}

fn entry(entry: Entry) -> Node {
    let mut row = vec![Node::text(entry.time).tone(Tone::Muted).into(), Node::text(entry.text).max_width(240.0).into()];
    row.extend(entry.button.map(|button| match button {
        EntryButton::Link(label, url) => Node::button(Node::text(label).into(), label, Action::Open(url)),
        EntryButton::Remove(id) => Node::icon_button(
            glyph::CLOSE,
            "Remove reminder",
            Action::Command(Invocation::with_arg("reminders.remove", id.to_string())),
        ),
    }));
    Node::row(row)
}
