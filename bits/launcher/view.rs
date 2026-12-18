//! The launcher Bit's look: a search icon, and its words when it has some.

use mochi_ui::{Node, glyph};

use super::config::LauncherConfig;

pub fn closed(config: &LauncherConfig) -> Node {
    if config.text.is_empty() {
        Node::icon(glyph::SEARCH)
    } else {
        Node::row([Node::icon(glyph::SEARCH), Node::text(config.text.clone()).into()])
    }
}
