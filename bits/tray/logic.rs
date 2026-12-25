//! Which tray icons the Bar shows, what clicks on them do, how a drag on the Bar or in Crumbs maps to the full
//! order, and what the search in Crumbs finds.

use mochi_core::command::{Action, Invocation};
use mochi_core::events::{TrayIcon, TrayRule, TrayState};

use crate::bit::{Click, Response};

/// The chevron item that opens Crumbs.
pub const CRUMBS: &str = "crumbs";
/// The one item shown while Windows has the tray.
pub const WINDOWS_TRAY: &str = "windows-tray";
/// Before an icon's key in Crumbs, so a drag there maps through Crumbs' list rather than the Bar's. Keys are GUIDs
/// or paths, which never hold `|`.
pub const IN_CRUMBS: &str = "crumbs|";

/// On the Bar: always, or for a while after it changed.
pub fn on_bar(icon: &TrayIcon) -> bool {
    match icon.rule {
        TrayRule::Always => true,
        TrayRule::Active => icon.recent,
        TrayRule::Never => false,
    }
}

pub fn bar_icons(state: &TrayState) -> Vec<&TrayIcon> {
    state.icons.iter().filter(|i| on_bar(i)).collect()
}

/// Crumbs' list: every icon whose tip or app holds `search`, ignoring case and signs (`flux` finds f.lux).
pub fn found<'a>(state: &'a TrayState, search: &str) -> impl Iterator<Item = (usize, &'a TrayIcon)> {
    let plain = |text: &str| text.replace(|c: char| !c.is_alphanumeric() && !c.is_whitespace(), "").to_lowercase();
    let typed = search.trim();
    // Signs alone (`+`) still look for themselves.
    let only_signs = plain(typed).is_empty();
    let read = move |text: &str| if only_signs { text.to_string() } else { plain(text) };
    let search = read(typed);
    state
        .icons
        .iter()
        .enumerate()
        .filter(move |(_, i)| search.is_empty() || read(&i.tip).contains(&search) || read(&i.app).contains(&search))
}

/// The tip's first line, else the app's name.
pub fn name(icon: &TrayIcon) -> &str {
    icon.tip.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or(&icon.app)
}

/// `tray.move` for `key` dragged to `to` among `shown` (a part of the full order): it takes the place in the full
/// order of the icon that is `to`-th there. None when it stays where it is.
pub fn moved(state: &TrayState, shown: &[&TrayIcon], key: &str, to: usize) -> Option<Action> {
    let target = shown.get(to.min(shown.len().checked_sub(1)?))?;
    if target.key == key || !state.icons.iter().any(|i| i.key == key) {
        return None;
    }
    let position = state.icons.iter().position(|i| i.key == target.key)?;
    Some(move_to(key, position))
}

/// `tray.move <position> <key>`, the position 1-based; the key last as it may hold spaces.
pub fn move_to(key: &str, index: usize) -> Action {
    Action::Command(Invocation::with_arg("tray.move", format!("{} {key}", index + 1)))
}

/// Left, right and middle clicks go to the icon's app as they are.
pub fn click(key: &str, click: Click) -> Response {
    let button = match click {
        Click::Left => "left",
        Click::Right => "right",
        Click::Middle => "middle",
    };
    Response::Do(Action::Command(Invocation::with_arg("tray.click", format!("{button} {key}"))))
}

pub fn hover(key: &str, resting: bool) -> Action {
    Action::Command(Invocation::with_arg("tray.hover", format!("{} {key}", if resting { "on" } else { "off" })))
}

pub fn rule(key: &str, rule: TrayRule) -> Action {
    let rule = match rule {
        TrayRule::Always => "always",
        TrayRule::Active => "active",
        TrayRule::Never => "never",
    };
    Action::Command(Invocation::with_arg("tray.rule", format!("{rule} {key}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn icon(key: &str, rule: TrayRule, recent: bool) -> TrayIcon {
        TrayIcon {
            key: key.into(),
            icon: None,
            tip: format!("{key} tip\nsecond line"),
            app: format!("{key} App"),
            own_popup: false,
            rule,
            recent,
        }
    }

    fn state() -> TrayState {
        use TrayRule::*;
        let icons = vec![
            icon("a", Always, false),
            icon("b", Never, true),
            icon("c", Active, true),
            icon("d", Active, false),
            icon("e", Always, true),
        ];
        TrayState { icons, windows_tray: false }
    }

    fn command(name: &str, arg: &str) -> Action {
        Action::Command(Invocation::with_arg(name, arg))
    }

    fn keys(icons: &[&TrayIcon]) -> Vec<String> {
        icons.iter().map(|i| i.key.clone()).collect()
    }

    #[test]
    fn the_bar_shows_always_and_recent_active_icons() {
        assert_eq!(keys(&bar_icons(&state())), ["a", "c", "e"]);
    }

    #[test]
    fn moves_map_to_the_full_order() {
        let state = state();
        let shown = bar_icons(&state);
        // e to the front: before a.
        assert_eq!(moved(&state, &shown, "e", 0), Some(command("tray.move", "1 e")));
        // a to the end, or past it: where e is.
        assert_eq!(moved(&state, &shown, "a", 2), Some(command("tray.move", "5 a")));
        assert_eq!(moved(&state, &shown, "a", 9), Some(command("tray.move", "5 a")));
        // a to the middle: where c is, after b which the Bar does not show.
        assert_eq!(moved(&state, &shown, "a", 1), Some(command("tray.move", "3 a")));
        assert_eq!(moved(&state, &shown, "c", 1), None);
        assert_eq!(moved(&state, &shown, "gone", 1), None);
        assert_eq!(moved(&state, &[], "a", 0), None);
    }

    #[test]
    fn search_finds_tips_and_apps_ignoring_case() {
        let state = state();
        let matches =
            |search| found(&state, search).map(|(index, icon)| (index, icon.key.as_str())).collect::<Vec<_>>();
        assert_eq!(matches(" C TIP "), [(2, "c")]);
        assert_eq!(matches("d app"), [(3, "d")]);
        assert_eq!(matches("SECOND"), [(0, "a"), (1, "b"), (2, "c"), (3, "d"), (4, "e")]);
        assert_eq!(matches(""), matches("SECOND"));
        assert!(matches("nothing").is_empty());

        let flux = TrayIcon { tip: "f.lux: 2700K".into(), ..icon("f", TrayRule::Always, false) };
        let state = TrayState { icons: vec![flux], ..TrayState::default() };
        for (search, count) in [("flux", 1), ("F.LUX", 1), ("f.lux: 27", 1), (":", 1), ("+", 0)] {
            assert_eq!(found(&state, search).count(), count, "{search}");
        }
    }

    #[test]
    fn names_clicks_and_rules() {
        let blank = TrayIcon { tip: " \n".into(), ..icon("a", TrayRule::Always, false) };
        assert_eq!((name(&icon("a", TrayRule::Always, false)), name(&blank)), ("a tip", "a App"));
        assert_eq!(click("{1-2} x", Click::Left), Response::Do(command("tray.click", "left {1-2} x")));
        assert_eq!(click("k", Click::Right), Response::Do(command("tray.click", "right k")));
        assert_eq!(click("k", Click::Middle), Response::Do(command("tray.click", "middle k")));
        assert_eq!(hover("k", true), command("tray.hover", "on k"));
        assert_eq!(hover("k", false), command("tray.hover", "off k"));
        assert_eq!(rule("k", TrayRule::Active), command("tray.rule", "active k"));
    }
}
