//! What Pop's keys, clicks, typing and results do to what it shows: the query text, the selected row, the scroll
//! and the action list, decided without a window so it can be tested.

use mochi_core::command::Action;
use mochi_core::events::{PopItem, PopResults};
use mochi_ui::edit::{Change, Clipboard, Edit, Editor};
use mochi_windows::window::Modifiers;

const VK_TAB: u16 = 0x09;
const VK_RETURN: u16 = 0x0D;
const VK_ESCAPE: u16 = 0x1B;
const VK_PRIOR: u16 = 0x21;
const VK_NEXT: u16 = 0x22;
const VK_END: u16 = 0x23;
const VK_HOME: u16 = 0x24;
const VK_UP: u16 = 0x26;
const VK_DOWN: u16 = 0x28;
const VK_1: u16 = 0x31;
const VK_9: u16 = 0x39;
const VK_K: u16 = 0x4B;
const VK_N: u16 = 0x4E;
const VK_P: u16 = 0x50;
const VK_APPS: u16 = 0x5D;
const VK_F10: u16 = 0x79;

/// A key Pop answers to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Up,
    Down,
    PageUp,
    PageDown,
    First,
    Last,
    /// Runs the selected result's first action, or the chosen action in the action list.
    Enter,
    /// Ctrl+Enter: runs the selected result's second action.
    Second,
    /// Ctrl+K: opens the selected result's action list, or goes back to the results.
    Actions,
    Escape,
    /// Alt+1 to Alt+9: runs the row on show at this place, counted from 0.
    Row(usize),
}

/// The Pop key a key press is, if any. Keys that edit the text come first (`mochi_ui::edit::key_above_list`).
pub fn key(vk: u16, modifiers: Modifiers) -> Option<Key> {
    let Modifiers { shift, ctrl, alt } = modifiers;
    let key = match vk {
        VK_UP => Key::Up,
        VK_DOWN => Key::Down,
        VK_TAB if shift => Key::Up,
        VK_TAB => Key::Down,
        VK_PRIOR => Key::PageUp,
        VK_NEXT => Key::PageDown,
        VK_HOME => Key::First,
        VK_END => Key::Last,
        VK_RETURN if ctrl => Key::Second,
        VK_RETURN => Key::Enter,
        VK_ESCAPE => Key::Escape,
        VK_APPS => Key::Actions,
        VK_F10 if shift => Key::Actions,
        // Ctrl with Alt is AltGr, which types characters on many layouts.
        VK_K if ctrl && !alt => Key::Actions,
        VK_N if ctrl && !alt => Key::Down,
        VK_P if ctrl && !alt => Key::Up,
        VK_1..=VK_9 if alt && !ctrl => Key::Row(usize::from(vk - VK_1)),
        _ => return None,
    };
    Some(key)
}

/// What the window does after a change of state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Effect {
    /// Nothing changed.
    None,
    /// Draw again.
    Redraw,
    /// The text changed: draw again and ask the service about the new text.
    Query,
    /// Run `action`, then close. `key` is the picked result's, for the service to learn; empty when nothing is
    /// learned (results without a key, and Pop's own commands).
    Run { action: Action, key: String },
    /// Run `action` and stay open, asking again about the same text so the list shows what it changed
    /// (`pop.forget`).
    Refresh(Action),
    /// Close; `give_back` returns keyboard focus to the window that had it.
    Close { give_back: bool },
}

/// The action list (Ctrl+K) of one result, shown in place of the results.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Menu {
    /// The result's index in `State::items`.
    pub item: usize,
    /// The chosen action's index.
    pub selected: usize,
    /// The first action on show.
    pub scroll: usize,
}

/// What Pop shows: its text, the results for it and where the selection is.
#[derive(Clone, Debug, PartialEq)]
pub struct State {
    /// The query as typed, prefix included.
    pub text: Editor,
    /// Best first; kept on show until the answer to a newer query arrives.
    pub items: Vec<PopItem>,
    /// Files are still being looked for.
    pub searching: bool,
    /// The selected result's index in `items`.
    pub selected: usize,
    /// The first result on show.
    pub scroll: usize,
    pub menu: Option<Menu>,
    /// Rows on show at once, the action list's title included.
    pub rows: usize,
    /// The `seq` of the last query sent.
    pub seq: u64,
    /// The `seq` of the results on show.
    pub shown: u64,
    /// An activation typed ahead of this query's first selectable row.
    pending: Option<Key>,
}

impl State {
    pub fn new(rows: usize) -> Self {
        Self {
            text: Editor::default(),
            items: Vec::new(),
            searching: false,
            selected: 0,
            scroll: 0,
            menu: None,
            rows: rows.max(2),
            seq: 0,
            shown: 0,
            pending: None,
        }
    }

    /// Starts again with `text` and no results, as Pop opens. Query numbers carry on.
    pub fn reset(&mut self, text: &str) {
        self.pending = None;
        self.text = text.into();
        self.items.clear();
        self.searching = false;
        self.selected = 0;
        self.scroll = 0;
        self.menu = None;
    }

    /// Takes the number of the next query, for the current text.
    pub fn next_query(&mut self) -> u64 {
        self.pending = None;
        self.searching = false;
        self.seq += 1;
        self.seq
    }

    /// Whether the results on show answer the last query.
    pub fn answered(&self) -> bool {
        self.shown == self.seq
    }

    pub fn set_rows(&mut self, rows: usize) {
        self.rows = rows.max(2);
        self.reveal();
    }

    /// Ignores old replies. New queries select the top match; later batches follow a moved selection or menu.
    pub fn results(&mut self, results: PopResults) -> Effect {
        if results.seq != self.seq {
            return Effect::None;
        }
        let fresh = !self.answered();
        let kept = if !fresh && (self.selected != 0 || self.menu.is_some()) {
            self.items.get(self.selected).and_then(|old| results.items.iter().position(|new| same(old, new)))
        } else {
            None
        };
        self.selected = kept.unwrap_or(0);
        self.menu = self.menu.take().zip(kept).map(|(menu, item)| Menu { item, ..menu });
        if fresh {
            self.scroll = 0;
        }
        self.items = results.items;
        self.searching = results.searching;
        self.shown = results.seq;
        self.reveal();
        if let Some(key) = self.pending.take() {
            let effect = self.key(key);
            if effect != Effect::None {
                return effect;
            }
        }
        Effect::Redraw
    }

    /// The length of the list on show: the results, or the actions in the action list.
    pub fn len(&self) -> usize {
        match &self.menu {
            Some(menu) => self.items.get(menu.item).map_or(0, |i| i.actions.len()),
            None => self.items.len(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Rows of the list on show at once; the action list's title takes one.
    pub fn visible(&self) -> usize {
        match self.menu {
            Some(_) => self.rows.saturating_sub(1).max(1),
            None => self.rows.max(1),
        }
    }

    /// The selected row and the first row on show, of the list on show.
    pub fn cursor(&self) -> (usize, usize) {
        match &self.menu {
            Some(menu) => (menu.selected, menu.scroll),
            None => (self.selected, self.scroll),
        }
    }

    fn cursor_mut(&mut self) -> (&mut usize, &mut usize) {
        match &mut self.menu {
            Some(menu) => (&mut menu.selected, &mut menu.scroll),
            None => (&mut self.selected, &mut self.scroll),
        }
    }

    /// Scrolls so the selected row is on show.
    fn reveal(&mut self) {
        self.selected = self.selected.min(self.items.len().saturating_sub(1));
        self.scroll = keep_visible(self.selected, self.scroll, self.items.len(), self.rows);
        if self.menu.is_some() {
            let (len, visible) = (self.len(), self.visible());
            let (selected, scroll) = self.cursor_mut();
            *selected = (*selected).min(len.saturating_sub(1));
            *scroll = keep_visible(*selected, *scroll, len, visible);
        }
    }

    /// Replaces the text (closing the action list); `Query` when it changed.
    pub fn set_text(&mut self, text: &str) -> Effect {
        self.menu = None;
        if self.text.set(text) { Effect::Query } else { Effect::Redraw }
    }

    /// A character typed; control characters are keys, not text.
    pub fn type_char(&mut self, ch: char) -> Effect {
        if !self.text.type_char(ch) {
            return Effect::None;
        }
        self.menu = None;
        Effect::Query
    }

    /// The mouse put the caret in the text or selected some, which goes back to it from the action list.
    pub fn text_pointed(&mut self) -> Effect {
        self.pending = None;
        self.menu = None;
        Effect::Redraw
    }

    /// An editing key; one that does something goes back from the action list to the text.
    pub fn edit(&mut self, edit: Edit, clipboard: &dyn Clipboard) -> Effect {
        self.pending = None;
        let effect = match self.text.apply(edit, clipboard) {
            Change::None => return Effect::None,
            Change::Moved => Effect::Redraw,
            Change::Text => Effect::Query,
        };
        self.menu = None;
        effect
    }

    pub fn key(&mut self, key: Key) -> Effect {
        self.pending = None;
        // Never launch the previous query's result. Keep a fast Enter through the empty first reply of a file search.
        if !self.answered() || (self.searching && self.items.is_empty()) {
            match key {
                Key::Enter | Key::Second | Key::Actions => {
                    self.pending = Some(key);
                    return Effect::None;
                }
                Key::Escape => {}
                _ => return Effect::None,
            }
        }
        match key {
            Key::Up => self.step(-1, true),
            Key::Down => self.step(1, true),
            Key::PageUp => self.step(-(self.visible() as i64), false),
            Key::PageDown => self.step(self.visible() as i64, false),
            Key::First => self.step(-(self.len() as i64), false),
            Key::Last => self.step(self.len() as i64, false),
            Key::Enter => match &self.menu {
                Some(menu) => self.pick(menu.item, menu.selected),
                None => self.pick(self.selected, 0),
            },
            Key::Second => match &self.menu {
                Some(menu) => self.pick(menu.item, menu.selected),
                None => self.pick(self.selected, 1),
            },
            Key::Actions => match self.menu.take() {
                Some(_) => Effect::Redraw,
                None => self.open_menu(self.selected),
            },
            Key::Escape => {
                if self.menu.take().is_some() {
                    Effect::Redraw
                } else if self.text.set("") {
                    Effect::Query
                } else {
                    Effect::Close { give_back: true }
                }
            }
            Key::Row(n) if n >= self.visible() => Effect::None,
            Key::Row(n) => match &self.menu {
                Some(menu) => self.pick(menu.item, menu.scroll + n),
                None => self.pick(self.scroll + n, 0),
            },
        }
    }

    /// Row `index` of the list on show was clicked: runs that result's first action, or that action.
    pub fn click(&mut self, index: usize) -> Effect {
        if !self.answered() {
            return Effect::None;
        }
        match &self.menu {
            Some(menu) => self.pick(menu.item, index),
            None => self.pick(index, 0),
        }
    }

    /// Selects row `index` of the list on show.
    pub fn choose(&mut self, index: usize) -> Effect {
        let (selected, _) = self.cursor();
        self.step(index as i64 - selected as i64, false)
    }

    /// Opens the action list of result `index` (selecting it).
    pub fn open_menu(&mut self, index: usize) -> Effect {
        if !self.answered() || self.menu.is_some() || self.items.get(index).is_none_or(|i| i.actions.is_empty()) {
            return Effect::None;
        }
        self.selected = index;
        self.reveal();
        self.menu = Some(Menu { item: index, selected: 0, scroll: 0 });
        Effect::Redraw
    }

    /// Keeps the selection until it would leave the viewport. Enter must always act on a visible row.
    pub fn scroll_by(&mut self, rows: i64) -> bool {
        let visible = self.visible();
        let max = self.len().saturating_sub(visible);
        let (selected, scroll) = self.cursor_mut();
        let next = (*scroll as i64 + rows).clamp(0, max as i64) as usize;
        if next == *scroll {
            return false;
        }
        *scroll = next;
        *selected = (*selected).clamp(next, next + visible - 1);
        true
    }

    /// Moves the selection `delta` rows, wrapping around the ends or stopping at them.
    fn step(&mut self, delta: i64, wrap: bool) -> Effect {
        let len = self.len() as i64;
        if len == 0 {
            return Effect::None;
        }
        let (selected, _) = self.cursor();
        let current = selected as i64;
        let next = if wrap { (current + delta).rem_euclid(len) } else { (current + delta).clamp(0, len - 1) };
        if next == current {
            return Effect::None;
        }
        *self.cursor_mut().0 = next as usize;
        self.reveal();
        Effect::Redraw
    }

    /// Runs action `action` of result `item`. Pop's own `pop.open <text>` replaces the text and `pop.forget`
    /// runs without closing; neither is learned.
    fn pick(&mut self, item: usize, action: usize) -> Effect {
        let Some(result) = self.items.get(item) else { return Effect::None };
        let Some(chosen) = result.actions.get(action) else { return Effect::None };
        let mut key = result.key.clone();
        if let Action::Command(invocation) = &chosen.action {
            match invocation.name.as_str() {
                "pop.open" => {
                    let text = invocation.arg.clone().unwrap_or_default();
                    return self.set_text(&text);
                }
                "pop.close" => return Effect::Close { give_back: true },
                "pop.forget" => {
                    let action = chosen.action.clone();
                    self.menu = None;
                    return Effect::Refresh(action);
                }
                name if name.starts_with("pop.") => key.clear(),
                _ => {}
            }
        }
        Effect::Run { action: chosen.action.clone(), key }
    }
}

/// Whether two results are the same thing, to keep it selected as more results arrive.
fn same(a: &PopItem, b: &PopItem) -> bool {
    a.kind == b.kind && a.key == b.key && a.title == b.title && a.actions.first() == b.actions.first()
}

/// The first row to show so that row `selected` is on show, moving as little as possible from `scroll`.
pub fn keep_visible(selected: usize, scroll: usize, len: usize, visible: usize) -> usize {
    let visible = visible.max(1);
    let scroll = if selected < scroll {
        selected
    } else if selected >= scroll + visible {
        selected + 1 - visible
    } else {
        scroll
    };
    scroll.min(len.saturating_sub(visible))
}

#[cfg(test)]
mod tests {
    use mochi_core::command::Invocation;
    use mochi_core::events::{PopAction, PopIcon, PopKind};
    use mochi_ui::edit::To;
    use std::cell::RefCell;

    use super::*;

    fn item(key: &str, title: &str, actions: &[&str]) -> PopItem {
        PopItem {
            key: key.into(),
            kind: PopKind::App,
            title: title.into(),
            subtitle: String::new(),
            icon: PopIcon::Kind,
            actions: actions.iter().map(|a| PopAction::new(*a, command(a))).collect(),
        }
    }

    fn command(text: &str) -> Action {
        Action::Command(Invocation::parse(text))
    }

    fn items(count: usize) -> Vec<PopItem> {
        (0..count)
            .map(|i| item(&format!("app:{i}"), &format!("App {i}"), &["shell.launch x", "shell.admin x"]))
            .collect()
    }

    /// A state with `count` results answering its first query.
    fn with_items(count: usize, rows: usize) -> State {
        let mut state = State::new(rows);
        let seq = state.next_query();
        state.results(PopResults { seq, items: items(count), searching: false });
        state
    }

    fn run(command: &str, key: &str) -> Effect {
        Effect::Run { action: self::command(command), key: key.into() }
    }

    fn plain(vk: u16) -> Option<Key> {
        key(vk, Modifiers::default())
    }

    #[test]
    fn reads_keys() {
        let ctrl = Modifiers { ctrl: true, ..Modifiers::default() };
        let alt = Modifiers { alt: true, ..Modifiers::default() };
        let shift = Modifiers { shift: true, ..Modifiers::default() };
        assert_eq!(plain(VK_UP), Some(Key::Up));
        assert_eq!(key(VK_TAB, shift), Some(Key::Up));
        assert_eq!(plain(VK_TAB), Some(Key::Down));
        assert_eq!(key(VK_N, ctrl), Some(Key::Down));
        assert_eq!(key(VK_P, ctrl), Some(Key::Up));
        assert_eq!(key(VK_K, ctrl), Some(Key::Actions));
        assert_eq!(key(VK_RETURN, ctrl), Some(Key::Second));
        assert_eq!(key(0x33, alt), Some(Key::Row(2)));
        // AltGr (Ctrl+Alt) types characters; plain letters and digits are typing too.
        assert_eq!(key(VK_K, Modifiers { ctrl: true, alt: true, shift: false }), None);
        assert_eq!(plain(VK_K), None);
        assert_eq!(plain(0x33), None);
    }

    #[test]
    fn selection_wraps_and_pages_stop_at_the_ends() {
        let mut state = with_items(3, 8);
        assert_eq!(state.key(Key::Up), Effect::Redraw);
        assert_eq!(state.selected, 2);
        state.key(Key::Down);
        assert_eq!(state.selected, 0);
        let mut state = with_items(20, 8);
        state.key(Key::PageDown);
        assert_eq!(state.selected, 8);
        state.key(Key::PageDown);
        state.key(Key::PageDown);
        assert_eq!(state.selected, 19);
        assert_eq!(state.key(Key::PageDown), Effect::None);
        state.key(Key::PageUp);
        assert_eq!(state.selected, 11);
        assert_eq!(with_items(0, 8).key(Key::Down), Effect::None);
    }

    #[test]
    fn scroll_keeps_the_selection_on_show() {
        let mut state = with_items(20, 8);
        for _ in 0..9 {
            state.key(Key::Down);
        }
        assert_eq!((state.selected, state.scroll), (9, 2));
        state.key(Key::Up);
        assert_eq!(state.scroll, 2, "moving inside the rows on show does not scroll");
        for _ in 0..8 {
            state.key(Key::Up);
        }
        assert_eq!((state.selected, state.scroll), (0, 0));
        state.key(Key::Up);
        assert_eq!((state.selected, state.scroll), (19, 12), "wrapping to the end shows it");
        assert!(state.scroll_by(-3));
        assert_eq!((state.selected, state.scroll), (16, 9));
        assert_eq!(state.key(Key::Enter), run("shell.launch x", "app:16"));
        assert!(state.scroll_by(100));
        assert_eq!(state.scroll, 12);
        state.key(plain(VK_HOME).unwrap());
        assert_eq!(state.cursor(), (0, 0));
        state.key(plain(VK_END).unwrap());
        assert_eq!(state.cursor(), (19, 12));
        assert_eq!(keep_visible(5, 0, 3, 8), 0);
    }

    #[test]
    fn new_results_reset_the_selection_and_old_ones_are_dropped() {
        let mut state = with_items(10, 4);
        state.key(Key::Down);
        state.key(Key::Down);
        state.type_char('a');
        let seq = state.next_query();
        assert_eq!(state.results(PopResults { seq: seq - 1, items: items(2), searching: false }), Effect::None);
        assert_eq!(state.items.len(), 10, "results stay until the new ones arrive");
        assert_eq!(state.selected, 2);
        assert_eq!(state.results(PopResults { seq, items: items(6), searching: true }), Effect::Redraw);
        assert_eq!((state.selected, state.scroll), (0, 0));
        // More results for the same query keep the selected one, wherever it moves.
        state.key(Key::Down);
        let mut more = items(6);
        more.insert(0, item("file:a", "a.txt", &["shell.launch a.txt"]));
        assert_eq!(state.results(PopResults { seq, items: more, searching: false }), Effect::Redraw);
        assert_eq!(state.items[state.selected].title, "App 1");
        assert!(!state.searching);
    }

    #[test]
    fn fast_enter_waits_for_the_right_query_and_never_uses_old_rows() {
        let mut state = with_items(2, 4);
        state.set_text("/notes");
        let seq = state.next_query();
        assert_eq!(state.click(0), Effect::None);
        assert_eq!(state.open_menu(0), Effect::None);
        assert_eq!(state.key(Key::Enter), Effect::None);
        assert_eq!(state.results(PopResults { seq, items: vec![], searching: true }), Effect::Redraw);
        let notes = item("file:notes", "notes", &["shell.launch notes"]);
        assert_eq!(
            state.results(PopResults { seq, items: vec![notes], searching: false }),
            run("shell.launch notes", "file:notes")
        );
        state.next_query();
        state.key(Key::Enter);
        state.type_char('s');
        let seq = state.next_query();
        assert_eq!(state.results(PopResults { seq, items: items(1), searching: false }), Effect::Redraw);
    }

    #[test]
    fn late_results_preserve_the_menu_target_even_with_identical_titles() {
        let mut state = with_items(1, 2);
        state.items[0] = item("", "Notepad", &["window.focus 1", "window.close 1"]);
        state.open_menu(0);
        state.key(Key::Down);
        let mut more = items(3);
        more.insert(0, item("", "Notepad", &["window.focus 2", "window.close 2"]));
        more.push(state.items[0].clone());
        state.results(PopResults { seq: state.seq, items: more, searching: false });
        assert_eq!(state.key(Key::Enter), run("window.close 1", ""));
        state.key(Key::Escape);
        assert_eq!(state.cursor(), (4, 3));
        assert_eq!(state.key(Key::Enter), run("window.focus 1", ""));
    }

    #[test]
    fn action_list_opens_runs_and_closes() {
        let mut state = with_items(3, 8);
        state.key(Key::Down);
        assert_eq!(state.key(Key::Actions), Effect::Redraw);
        assert_eq!(state.menu, Some(Menu { item: 1, selected: 0, scroll: 0 }));
        assert_eq!(state.len(), 2);
        assert_eq!(state.visible(), 7);
        state.key(Key::Down);
        assert_eq!(state.key(Key::Enter), run("shell.admin x", "app:1"));
        assert_eq!(state.key(Key::Actions), Effect::Redraw);
        assert_eq!(state.menu, None);
        state.key(Key::Actions);
        assert_eq!(state.key(Key::Escape), Effect::Redraw);
        assert!(state.menu.is_none(), "Escape leaves the action list first");
        assert_eq!(state.open_menu(2), Effect::Redraw);
        assert_eq!(state.selected, 2);
        assert_eq!(state.click(1), run("shell.admin x", "app:2"));
        state.type_char('x');
        assert!(state.menu.is_none(), "typing goes back to the results");
    }

    #[test]
    fn enter_second_and_alt_numbers_run_actions() {
        let mut state = with_items(12, 8);
        assert_eq!(state.key(Key::Enter), run("shell.launch x", "app:0"));
        assert_eq!(state.key(Key::Second), run("shell.admin x", "app:0"));
        state.scroll_by(2);
        assert_eq!(state.key(Key::Row(2)), run("shell.launch x", "app:4"));
        assert_eq!(state.key(Key::Row(8)), Effect::None, "Alt+9 with only 8 rows on show");
        assert_eq!(state.click(11), run("shell.launch x", "app:11"));
        state.items[state.selected].actions.truncate(1);
        assert_eq!(state.key(Key::Second), Effect::None);
        assert_eq!(with_items(0, 8).key(Key::Enter), Effect::None);
    }

    #[test]
    fn escape_clears_the_text_then_closes() {
        let mut state = State::new(8);
        state.type_char('h');
        state.type_char('i');
        assert_eq!(state.text, "hi");
        assert_eq!(state.key(Key::Escape), Effect::Query);
        assert_eq!(state.text, "");
        assert_eq!(state.key(Key::Escape), Effect::Close { give_back: true });
    }

    #[test]
    fn edits_text() {
        let mut state = State::new(8);
        assert_eq!(state.type_char('\u{8}'), Effect::None, "control characters are keys");
        let clip = RefCell::new("notes".to_string());
        assert_eq!(state.edit(Edit::Erase(To::Left), &clip), Effect::None);
        for ch in "gh mochi".chars() {
            state.type_char(ch);
        }
        assert_eq!(state.edit(Edit::Erase(To::Left), &clip), Effect::Query);
        assert_eq!(state.text, "gh moch");
        assert_eq!(state.edit(Edit::Erase(To::WordLeft), &clip), Effect::Query);
        assert_eq!(state.text, "gh ");
        assert_eq!(state.edit(Edit::SelectAll, &clip), Effect::Redraw, "the same text asks nothing");
        assert_eq!(state.edit(Edit::Paste, &clip), Effect::Query);
        assert_eq!(state.text, "notes");
    }

    #[test]
    fn editing_leaves_the_action_list() {
        let mut state = with_items(2, 8);
        state.set_text("app");
        let seq = state.next_query();
        state.results(PopResults { seq, items: items(2), searching: false });
        state.open_menu(0);
        assert_eq!(state.edit(Edit::Copy, &RefCell::default()), Effect::None);
        assert!(state.menu.is_some(), "nothing was selected, so nothing happened");
        assert_eq!(state.edit(Edit::SelectAll, &RefCell::default()), Effect::Redraw);
        assert!(state.menu.is_none());
    }

    #[test]
    fn pop_commands_change_the_text_or_refresh_and_are_never_learned() {
        let mut state = with_items(2, 8);
        state.items[0] = item("", "= Calculate", &[]);
        state.items[0].actions = vec![PopAction::new("Use", Action::Command(Invocation::with_arg("pop.open", "= ")))];
        state.items[1].actions.push(PopAction::new("Forget", command("pop.forget app:1")));
        state.items[1].actions.push(PopAction::new("Close", command("pop.close")));
        assert_eq!(state.key(Key::Enter), Effect::Query);
        assert_eq!(state.text, "= ");
        assert_eq!(state.key(Key::Enter), Effect::Redraw, "the same text again asks nothing");
        state.open_menu(1);
        state.key(Key::Up);
        state.key(Key::Up);
        assert_eq!(state.key(Key::Enter), Effect::Refresh(command("pop.forget app:1")));
        assert!(state.menu.is_none());
        state.open_menu(1);
        state.key(Key::Up);
        assert_eq!(state.key(Key::Enter), Effect::Close { give_back: true });
    }
}
