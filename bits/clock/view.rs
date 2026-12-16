//! The clock Bit's looks: the time on the Bar and a month calendar when open.

use mochi_core::command::Action;
use mochi_core::time::LocaleNames;
use mochi_glaze::TextSize;
use mochi_ui::{Node, Tone, glyph};

use super::logic;

pub fn closed(text: Option<&str>) -> Node {
    match text {
        Some(text) => Node::text(text).into(),
        None => Node::text("…").tone(Tone::Muted).into(),
    }
}

/// A calendar for `(year, month)`; `today` is the day to highlight when it falls in that month.
pub fn calendar(id: &str, year: u16, month: u8, today: Option<u8>, locale: &LocaleNames) -> Node {
    let title = format!("{} {year}", locale.months[usize::from(month.clamp(1, 12) - 1)]);
    let header = Node::row([
        Node::icon_button(glyph::CHEVRON_LEFT, "Previous month", Action::command(format!("bit.{id}.previous_month"))),
        Node::text(title).size(TextSize::Subtitle).bold().into(),
        Node::icon_button(glyph::CHEVRON_RIGHT, "Next month", Action::command(format!("bit.{id}.next_month"))),
    ]);
    let first = usize::from(locale.first_weekday % 7);
    let mut cells: Vec<Node> = (0..7)
        .map(|i| {
            let name = &locale.days_short[(first + i) % 7];
            Node::text(name.chars().next().map(String::from).unwrap_or_default()).tone(Tone::Muted).into()
        })
        .collect();
    cells.extend(logic::month_cells(year, month, locale.first_weekday).into_iter().map(|cell| match cell {
        None => Node::Spacer(0.0),
        Some(day) if Some(day) == today => Node::text(day.to_string()).tone(Tone::Accent).bold().into(),
        Some(day) => Node::text(day.to_string()).into(),
    }));
    Node::column([header, Node::Grid { columns: 7, cells }])
}
