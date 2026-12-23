//! The launcher Bit's look: Mochi's character, and its words when it has some.

use mochi_glaze::TextSize;
use mochi_ui::{Mark, Node};

use super::config::LauncherConfig;

pub fn closed(config: &LauncherConfig) -> Node {
    // A size up from other icons, so that its eyes can be told apart.
    let icon = Node::Mark { mark: Mark::Mochi, size: TextSize::Subtitle };
    if config.text.is_empty() { icon } else { Node::row([icon, Node::text(&config.text).bold().into()]) }
}
