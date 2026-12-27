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
    Small(Vec<(String, Tile)>),
}

/// With more small cards than this, three share a row, so that all of them fit the Blob's height.
const ROOMY: usize = 6;
/// With at least this many small cards, tall ones are small too.
const CROWDED: usize = 6;

/// Cards in rows, in the order they came: small ones two or three to a row, fewer before a wide one and at the end.
pub fn rows(cards: impl IntoIterator<Item = (String, Glance)>) -> Vec<Row> {
    let cards: Vec<(String, Glance)> = cards.into_iter().collect();
    let small = cards.iter().filter(|(_, card)| !matches!(card, Glance::Wide(_))).count();
    let abreast = if small > ROOMY { 3 } else { 2 };
    let mut rows = Vec::new();
    for (id, card) in cards {
        let tile = match card {
            Glance::Wide(node) => {
                rows.push(Row::Wide(node));
                continue;
            }
            Glance::Tall(node, _) if small < CROWDED => {
                rows.push(Row::Wide(node));
                continue;
            }
            Glance::Tall(_, tile) | Glance::Tile(tile) => tile,
        };
        match rows.last_mut() {
            Some(Row::Small(row)) if row.len() < abreast => row.push((id, tile)),
            _ => rows.push(Row::Small(vec![(id, tile)])),
        }
    }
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
                    Row::Small(row) => row.into_iter().map(|(id, _)| id).collect(),
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(
            shape(vec![wide(), tile("a"), tile("b"), tile("c"), wide(), tile("d")]),
            ["wide", "ab", "c", "wide", "d"]
        );
        assert!(shape(Vec::new()).is_empty());
        let many = ["a", "b", "c", "d", "e", "f", "g"].map(tile);
        assert_eq!(shape(many[..6].to_vec()), ["ab", "cd", "ef"]);
        assert_eq!(shape(many.to_vec()), ["abc", "def", "g"]);
        let tall = || ("t".to_string(), Glance::Tall(Node::Spacer(1.0), Tile::new(glyph::APP, "t")));
        assert_eq!(shape([vec![tall()], many[..4].to_vec()].concat()), ["wide", "ab", "cd"]);
        assert_eq!(shape([vec![tall()], many[..5].to_vec()].concat()), ["ta", "bc", "de"], "no room for a tall one");
    }
}
