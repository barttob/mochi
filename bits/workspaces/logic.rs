//! What a click on a workspace and the wheel ask Mochi Tiles for, and what is on a workspace in words.

use mochi_core::command::{Action, Invocation};
use mochi_core::tiles::{Tiles, Workspace};

/// Has Mochi Tiles do one of its own commands.
pub fn tiles(command: &str) -> Action {
    Action::Command(Invocation::with_arg("tiles.run", command))
}

/// Goes to a workspace; to the picture of all of them from the one in use.
pub fn go(state: &Tiles, name: &str) -> Action {
    match state.in_use() {
        Some(here) if here.name == name => tiles("workspace.overview"),
        _ => tiles(&format!("workspace.show {name}")),
    }
}

/// A place in the row: a workspace, or the number of one that there is not yet.
#[derive(Debug, PartialEq)]
pub struct Slot<'a> {
    pub name: String,
    pub workspace: Option<&'a Workspace>,
}

impl Slot<'_> {
    pub fn has_windows(&self) -> bool {
        self.workspace.is_some_and(|workspace| !workspace.programs.is_empty())
    }
}

/// The screen and the number in a name such as `2:3`, for which Mochi Tiles has separate numbers for each screen; without them `3`.
fn numbered(name: &str) -> Option<(Option<u32>, u32)> {
    match name.split_once(':') {
        Some((screen, number)) => Some((Some(screen.parse().ok()?), number.parse().ok()?)),
        None => Some((None, name.parse().ok()?)),
    }
}

/// What a workspace is called where its screen is clear: `3` for `2:3`.
pub fn short(name: &str) -> &str {
    numbered(name).and_then(|_| name.split_once(':')).map_or(name, |(_, number)| number)
}

/// The places of each row: numbers up to `slots` and those above that there are, then names. All screens share one row, unless
/// each has its own numbers.
pub fn rows(state: &Tiles, slots: u32) -> Vec<Vec<Slot<'_>>> {
    let all = || state.workspaces.iter().map(|workspace| (numbered(&workspace.name), workspace));
    let mut screens: Vec<Option<u32>> = all().filter_map(|(number, _)| number?.0).map(Some).collect();
    if screens.is_empty() {
        screens.push(None);
    } else {
        // A screen may show only one with a name.
        let shows_name = |(number, workspace): &(Option<_>, &Workspace)| number.is_none() && workspace.shown;
        screens.extend(all().filter(shows_name).map(|(_, workspace)| Some(workspace.screen)));
        screens.sort_unstable();
        screens.dedup();
    }
    let last = screens.len() - 1;
    let row = |(at, screen): (usize, &Option<u32>)| {
        let own = || all().filter_map(|(number, workspace)| Some((number?, workspace)));
        let own = || own().filter(|((of, _), _)| of == screen).map(|((_, number), workspace)| (number, workspace));
        // Those of a screen that is gone wait elsewhere, and there cannot be more of them.
        let named = |workspace: &Workspace| screen.is_none() || Some(workspace.screen) == *screen;
        let is_there = screen.is_none()
            || own().any(|(_, workspace)| workspace.shown)
            || all().any(|(number, workspace)| number.is_none() && workspace.shown && named(workspace));
        let mut numbers: Vec<u32> = own().map(|(number, _)| number).collect();
        numbers.extend(1..=if is_there { slots } else { 0 });
        numbers.sort_unstable();
        numbers.dedup();
        let slot = |number: u32| Slot {
            name: screen.map_or(number.to_string(), |screen| format!("{screen}:{number}")),
            workspace: own().find(|(other, _)| *other == number).map(|(_, workspace)| workspace),
        };
        let mut row: Vec<Slot> = numbers.into_iter().map(slot).collect();
        let homeless = |workspace: &Workspace| at == last && !screens.contains(&Some(workspace.screen));
        let names = all().filter(|(number, workspace)| number.is_none() && (named(workspace) || homeless(workspace)));
        row.extend(names.map(|(_, own)| Slot { name: own.name.clone(), workspace: Some(own) }));
        row
    };
    screens.iter().enumerate().map(row).collect()
}

/// Away from the user goes back, as it goes up a list.
pub fn wheel(steps: i32) -> Option<Action> {
    (steps != 0).then(|| tiles(if steps > 0 { "workspace.previous" } else { "workspace.next" }))
}

/// `Code, firefox (2)`: the programs on a workspace, in the order of their windows.
pub fn programs(workspace: &Workspace) -> String {
    let mut counted: Vec<(&str, usize)> = Vec::new();
    for program in &workspace.programs {
        let name = match program.len().checked_sub(4).and_then(|at| program.split_at_checked(at)) {
            Some((name, end)) if end.eq_ignore_ascii_case(".exe") => name,
            _ => program,
        };
        match counted.iter_mut().find(|(seen, _)| *seen == name) {
            Some((_, count)) => *count += 1,
            None if !name.is_empty() => counted.push((name, 1)),
            None => {}
        }
    }
    let words = |(name, count): (&str, usize)| match count {
        1 => name.to_string(),
        _ => format!("{name} ({count})"),
    };
    counted.into_iter().map(words).collect::<Vec<_>>().join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_have_their_places_and_screens_their_rows() {
        let state = |list: &[(&str, u32, bool)]| Tiles {
            paused: false,
            workspaces: list
                .iter()
                .map(|(name, screen, shown)| Workspace {
                    name: name.to_string(),
                    screen: *screen,
                    shown: *shown,
                    ..Default::default()
                })
                .collect(),
        };
        let rows = |state: &Tiles| -> Vec<String> {
            let word = |slot: &Slot| format!("{}{}", slot.name, if slot.workspace.is_some() { "!" } else { "" });
            super::rows(state, 3).iter().map(|row| row.iter().map(word).collect::<Vec<_>>().join(" ")).collect()
        };
        let shared = state(&[("2", 1, true), ("6", 2, true), ("mail", 2, false)]);
        assert_eq!(rows(&shared), ["1 2! 3 6! mail!"]);
        let separate = state(&[("1:2", 1, true), ("2:1", 2, true), ("2:5", 2, false), ("mail", 1, false)]);
        assert_eq!(rows(&separate), ["1:1 1:2! 1:3 mail!", "2:1! 2:2 2:3 2:5!"]);
        // The second screen is unplugged, then only the first shows one with a name.
        assert_eq!(rows(&state(&[("1:1", 1, true), ("2:4", 1, false)])), ["1:1! 1:2 1:3", "2:4!"]);
        let named = state(&[("mail", 1, true), ("2:1", 2, true)]);
        assert_eq!(rows(&named), ["1:1 1:2 1:3 mail!", "2:1! 2:2 2:3"]);
        assert_eq!(rows(&Tiles::default()), ["1 2 3"]);
        assert_eq!([short("2:5"), short("7"), short("a:b")], ["5", "7", "a:b"]);
    }

    #[test]
    fn programs_are_named_once() {
        let programs = |list: &[&str]| {
            let programs = list.iter().map(|name| name.to_string()).collect();
            super::programs(&Workspace { programs, ..Default::default() })
        };
        assert_eq!(programs(&["Code.exe", "firefox.EXE", "", "Code.exe", "żół"]), "Code (2), firefox, żół");
        assert_eq!(programs(&[]), "");
    }
}
