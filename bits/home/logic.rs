//! Which greeting the time of day gets, and how small cards share rows.

use crate::bit::{Glance, Tile};

pub fn greeting(hour: u8) -> &'static str {
    match hour {
        5..=11 => "Good morning",
        12..=17 => "Good afternoon",
        _ => "Good evening",
    }
}

/// A row of the home tab: each card with the id of the Bit it is from.
#[derive(Debug, PartialEq)]
pub enum Row {
    Wide(mochi_ui::Node),
    One(String, Tile),
    Two([(String, Tile); 2]),
}

/// Cards in rows, in the order they came: small ones two to a row, unless only one is left before a wide one.
pub fn rows(cards: impl IntoIterator<Item = (String, Glance)>) -> Vec<Row> {
    let mut rows = Vec::new();
    let mut waiting: Option<(String, Tile)> = None;
    for (id, card) in cards {
        match card {
            Glance::Wide(node) => {
                rows.extend(waiting.take().map(|(id, tile)| Row::One(id, tile)));
                rows.push(Row::Wide(node));
            }
            Glance::Tile(tile) => match waiting.take() {
                Some(first) => rows.push(Row::Two([first, (id, tile)])),
                None => waiting = Some((id, tile)),
            },
        }
    }
    rows.extend(waiting.map(|(id, tile)| Row::One(id, tile)));
    rows
}

#[cfg(test)]
mod tests {
    use mochi_ui::{Node, glyph};

    use super::*;

    #[test]
    fn greets_by_the_hour() {
        let at = [4, 5, 11, 12, 17, 18, 23].map(greeting);
        assert_eq!(
            at.map(|g| &g[5..]),
            ["evening", "morning", "morning", "afternoon", "afternoon", "evening", "evening"]
        );
    }

    #[test]
    fn small_cards_pair_up_between_wide_ones() {
        let tile = |id: &str| (id.to_string(), Glance::Tile(Tile::new(glyph::APP, id)));
        let wide = || ("w".to_string(), Glance::Wide(Node::Spacer(1.0)));
        let shape = |cards: Vec<(String, Glance)>| {
            rows(cards)
                .into_iter()
                .map(|row| match row {
                    Row::Wide(_) => "wide".to_string(),
                    Row::One(id, _) => id,
                    Row::Two([(a, _), (b, _)]) => a + &b,
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(
            shape(vec![wide(), tile("a"), tile("b"), tile("c"), wide(), tile("d")]),
            ["wide", "ab", "c", "wide", "d"]
        );
        assert!(shape(Vec::new()).is_empty());
    }
}
