//! Flip's rules that need no window: the order of last use, which windows a typed filter keeps, and the layouts.

use crate::events::FlipWindow;

/// The most windows `Recent` remembers; older ones fall back to the order Windows stacks them in.
const REMEMBERED: usize = 256;

/// Windows by last use, the most recent first. Ids of windows that closed stay until pushed out by newer ones;
/// they match nothing.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Recent(Vec<isize>);

impl Recent {
    /// Starts from the order Windows stacks windows in, front to back: the best guess for what came before.
    pub fn seeded(front_to_back: impl IntoIterator<Item = isize>) -> Self {
        let mut ids: Vec<isize> = Vec::new();
        for id in front_to_back {
            if !ids.contains(&id) && ids.len() < REMEMBERED {
                ids.push(id);
            }
        }
        Self(ids)
    }

    /// `id` was used just now.
    pub fn touch(&mut self, id: isize) {
        if self.0.first() == Some(&id) {
            return;
        }
        self.0.retain(|&known| known != id);
        self.0.insert(0, id);
        self.0.truncate(REMEMBERED);
    }

    fn rank(&self, id: isize) -> Option<usize> {
        self.0.iter().position(|&known| known == id)
    }
}

/// `windows` (front to back, as Windows stacks them) in order of last use: the remembered ones first, the rest
/// after them in stacking order.
pub fn order<T>(mut windows: Vec<T>, id: impl Fn(&T) -> isize, recent: &Recent) -> Vec<T> {
    // Stable: windows `recent` does not know keep their stacking order.
    windows.sort_by_key(|window| recent.rank(id(window)).unwrap_or(usize::MAX));
    windows
}

/// Whether a window shows for `filter`: every word typed appears in its title or its app's name, ignoring case.
pub fn matches(window: &FlipWindow, filter: &str) -> bool {
    let title = window.title.to_lowercase();
    let app = window.app.to_lowercase();
    filter.to_lowercase().split_whitespace().all(|word| title.contains(word) || app.contains(word))
}

/// How Flip lays out the windows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Layout {
    /// Live previews in rows, as many rows as fit.
    #[default]
    Grid,
    /// Live previews in one row that scrolls.
    Strip,
    /// One window per line, with its icon, title and app.
    List,
    /// Icons only in rows; the chosen window's title underneath.
    Icons,
}

impl Layout {
    pub const NAMES: [&'static str; 4] = ["grid", "strip", "list", "icons"];

    pub fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "grid" => Self::Grid,
            "strip" => Self::Strip,
            "list" => Self::List,
            "icons" => Self::Icons,
            _ => return None,
        })
    }

    /// Whether this layout shows live previews.
    pub fn previews(self) -> bool {
        matches!(self, Self::Grid | Self::Strip)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn window(id: isize, title: &str, app: &str) -> FlipWindow {
        FlipWindow {
            id,
            title: title.into(),
            app: app.into(),
            icon: None,
            minimised: false,
            topmost: false,
            elsewhere: false,
            workspace: None,
        }
    }

    #[test]
    fn last_used_come_first_and_the_rest_keep_their_stacking_order() {
        let mut recent = Recent::seeded([1, 2, 3]);
        recent.touch(3);
        recent.touch(2);
        // Windows stacks 5 (new, never activated) in front and 4 behind.
        let ordered = order(vec![5, 1, 2, 3, 4], |&id| id, &recent);
        assert_eq!(ordered, [2, 3, 1, 5, 4]);
        // Touching the first again changes nothing.
        recent.touch(2);
        assert_eq!(order(vec![1, 2, 3], |&id| id, &recent), [2, 3, 1]);
    }

    #[test]
    fn recent_stays_bounded() {
        let mut recent = Recent::seeded(0..1000);
        for id in 1000..1400 {
            recent.touch(id);
        }
        assert_eq!(recent.0.len(), REMEMBERED);
        assert_eq!(recent.rank(1399), Some(0));
        assert_eq!(recent.rank(0), None);
    }

    #[test]
    fn filter_needs_every_word_in_the_title_or_app() {
        let code = window(1, "mochi – lib.rs", "Visual Studio Code");
        assert!(matches(&code, ""));
        assert!(matches(&code, "  "));
        assert!(matches(&code, "MOCHI"));
        assert!(matches(&code, "studio lib"));
        assert!(!matches(&code, "studio firefox"));
        let polish = window(2, "Zażółć gęślą jaźń", "Notatnik");
        assert!(matches(&polish, "ŻÓŁĆ"));
    }

    #[test]
    fn layouts_parse_by_name() {
        for name in Layout::NAMES {
            assert!(Layout::parse(name).is_some(), "{name}");
        }
        assert_eq!(Layout::parse("Grid"), None);
        assert!(Layout::Grid.previews() && Layout::Strip.previews());
        assert!(!Layout::List.previews() && !Layout::Icons.previews());
    }
}
