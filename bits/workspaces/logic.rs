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
    fn programs_are_named_once() {
        let programs = |list: &[&str]| {
            let programs = list.iter().map(|name| name.to_string()).collect();
            super::programs(&Workspace { programs, ..Default::default() })
        };
        assert_eq!(programs(&["Code.exe", "firefox.EXE", "", "Code.exe", "żół"]), "Code (2), firefox, żół");
        assert_eq!(programs(&[]), "");
    }
}
