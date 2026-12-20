//! The launcher Bit's look: a search icon, and its words when it has some.

use mochi_glaze::TextSize;
use mochi_ui::{Node, Tone, glyph};

use super::config::LauncherConfig;

pub fn closed(config: &LauncherConfig) -> Node {
    let icon = Node::icon_sized(glyph::SEARCH, TextSize::Body, Tone::Accent);
    if config.text.is_empty() { icon } else { Node::row([icon, Node::text(&config.text).bold().into()]) }
}
