//! The launcher Bit's look: a search icon (an apps icon for Box), and its words when it has some.

use mochi_glaze::TextSize;
use mochi_ui::{Node, Tone, glyph};

use super::config::LauncherConfig;

pub fn closed(config: &LauncherConfig) -> Node {
    let icon = if config.opens_box { glyph::ALL_APPS } else { glyph::SEARCH };
    let icon = Node::icon_sized(icon, TextSize::Body, Tone::Accent);
    if config.text.is_empty() { icon } else { Node::row([icon, Node::text(&config.text).bold().into()]) }
}
