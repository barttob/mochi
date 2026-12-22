//! What the launcher Bit does when clicked: opens Box, or Pop with its query when it has one.

use mochi_core::command::{Action, Invocation};

use super::config::LauncherConfig;

/// `box.open`, or `pop.open` with the configured query as its argument.
pub fn open(config: &LauncherConfig) -> Action {
    if config.opens_box {
        return Action::command("box.open");
    }
    let query = config.query.trim();
    if query.is_empty() {
        Action::command("pop.open")
    } else {
        Action::Command(Invocation::with_arg("pop.open", query))
    }
}

pub fn tooltip(config: &LauncherConfig) -> String {
    if config.opens_box {
        "Pinned and all apps".into()
    } else if config.query.trim().is_empty() {
        "Search apps, files and the web".into()
    } else {
        format!("Search, starting with {}", config.query.trim())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opens_pop_with_its_query() {
        let plain = LauncherConfig::default();
        assert_eq!(open(&plain), Action::command("pop.open"));
        assert_eq!(tooltip(&plain), "Search apps, files and the web");
        let commands = LauncherConfig { text: "Commands".into(), query: " > ".into(), ..plain };
        assert_eq!(open(&commands), Action::Command(Invocation::with_arg("pop.open", ">")));
        assert_eq!(tooltip(&commands), "Search, starting with >");
    }
}
