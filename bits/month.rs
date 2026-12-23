//! The Clock and Calendar share month navigation and localised weekday headings.

use mochi_core::command::Action;
use mochi_core::time::{self, LocaleNames};
use mochi_glaze::TextSize;
use mochi_ui::{Align, Node, Tone, glyph};

use crate::lane;

pub(crate) fn grid(id: &str, year: u16, month: u8, locale: &LocaleNames, day: impl Fn(u8) -> Node) -> Node {
    let title = format!("{} {year}", locale.months[usize::from(month - 1)]);
    let command = |name: &str| Action::command(format!("bit.{id}.{name}"));
    let controls = Node::Row {
        children: vec![
            Node::button(Node::text("Today").bold().into(), "Today", command("today")),
            Node::segments(Node::Row {
                children: vec![
                    Node::icon_button(glyph::CHEVRON_LEFT, "Previous month", command("previous_month")),
                    Node::icon_button(glyph::CHEVRON_RIGHT, "Next month", command("next_month")),
                ],
                gap: Some(2.0),
            }),
        ],
        gap: Some(2.0),
    };
    let heading = lane(194.0, Node::text(title).size(TextSize::Title).heading().into(), Align::Start);
    let header = Node::Wrap { children: vec![heading, controls], gap: Some(12.0) };
    let first = usize::from(locale.first_weekday % 7);
    let mut cells = Vec::with_capacity(44);
    for i in 0..7 {
        let name = &locale.days_short[(first + i) % 7];
        // The headings set the same day pitch for plain clock dates and selectable calendar dates.
        let label = Node::text(name).size(TextSize::Caption).tone(Tone::Muted).bold().max_width(48.0);
        cells.push(lane(48.0, label.into(), Align::Centre));
    }
    cells.extend(
        time::month_cells(year, month, locale.first_weekday)
            .into_iter()
            .map(|cell| cell.map_or(Node::Spacer(0.0), &day)),
    );
    Node::card(Node::Column {
        children: vec![header, Node::Grid { columns: 7, cells }],
        gap: Some(8.0),
        align: Align::Centre,
    })
}

#[cfg(test)]
pub(crate) fn cells(open: &Node) -> &[Node] {
    let mut grid = None;
    open.visit(&mut |node| {
        if let Node::Grid { columns: 7, cells } = node {
            grid = Some(cells);
        }
    });
    grid.expect("a seven-day week")
}
