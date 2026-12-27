//! What Flip's keys, clicks and typing do to what it shows: the windows, the filter typed and the chosen window,
//! decided without a window so it can be tested.

use mochi_core::command::{Action, Invocation};
use mochi_core::events::FlipWindow;
use mochi_core::flip;
use mochi_ui::edit::{self, Change, Clipboard, Edit, Editor, To};
use mochi_windows::window::Modifiers;

const VK_TAB: u16 = 0x09;
const VK_RETURN: u16 = 0x0D;
const VK_ESCAPE: u16 = 0x1B;
const VK_END: u16 = 0x23;
const VK_HOME: u16 = 0x24;
const VK_LEFT: u16 = 0x25;
const VK_UP: u16 = 0x26;
const VK_RIGHT: u16 = 0x27;
const VK_DOWN: u16 = 0x28;
const VK_DELETE: u16 = 0x2E;
const VK_0: u16 = 0x30;
const VK_9: u16 = 0x39;
const VK_A: u16 = 0x41;
const VK_M: u16 = 0x4D;
const VK_P: u16 = 0x50;
const VK_Z: u16 = 0x5A;

/// A key Flip answers to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Next,
    Previous,
    Up,
    Down,
    First,
    Last,
    /// Switches to the chosen window.
    Enter,
    /// Clears the filter, or closes Flip when there is none.
    Escape,
    /// Delete: closes the chosen window.
    Close,
    /// Ctrl+M: minimises the chosen window.
    Minimise,
    /// Ctrl+P: keeps the chosen window above others, or stops.
    Pin,
}

/// The Flip key a key press is, if any.
pub fn key(vk: u16, modifiers: Modifiers) -> Option<Key> {
    let Modifiers { shift, ctrl, .. } = modifiers;
    Some(match vk {
        VK_TAB if shift => Key::Previous,
        VK_TAB => Key::Next,
        VK_RIGHT => Key::Next,
        VK_LEFT => Key::Previous,
        VK_UP => Key::Up,
        VK_DOWN => Key::Down,
        VK_HOME => Key::First,
        VK_END => Key::Last,
        VK_RETURN => Key::Enter,
        VK_ESCAPE => Key::Escape,
        VK_DELETE => Key::Close,
        VK_M if ctrl => Key::Minimise,
        VK_P if ctrl => Key::Pin,
        _ => return None,
    })
}

/// The character a letter or digit key types into the filter while Alt is held: Windows sends no characters then.
pub fn typed_with_alt(vk: u16, modifiers: Modifiers) -> Option<char> {
    if !modifiers.alt || modifiers.ctrl {
        return None;
    }
    match vk {
        VK_A..=VK_Z => Some(char::from(vk as u8).to_ascii_lowercase()),
        VK_0..=VK_9 => Some(char::from(vk as u8)),
        _ => None,
    }
}

/// What a window's button in Flip does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Close,
    Minimise,
    Pin,
}

/// What the window does after a change of state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Effect {
    None,
    Redraw,
    /// Bring this window to the front and close.
    Switch(isize),
    /// Close without switching.
    Close,
    /// Run this (a `window.*` command) and draw again.
    Run(Action),
}

/// What Flip shows: the windows, the filter typed and the chosen window.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    /// The most recently used first.
    pub windows: Vec<FlipWindow>,
    pub filter: Editor,
    /// The chosen window's index in `windows`; None when nothing matches the filter.
    pub selected: Option<usize>,
    /// Windows per row on show, for Up and Down.
    pub columns: usize,
    /// Stays open after Alt is released.
    pub sticky: bool,
    /// The first window is the one in front, so switching starts at the second.
    pub front: bool,
}

impl State {
    /// Starts an Alt+Tab: the second window chosen (the first when it is not in front), or the last with `reverse`.
    pub fn open(&mut self, windows: Vec<FlipWindow>, reverse: bool, sticky: bool, front: bool) {
        let start = if reverse {
            windows.len().checked_sub(1)
        } else if windows.len() > 1 && front {
            Some(1)
        } else {
            (!windows.is_empty()).then_some(0)
        };
        let columns = self.columns.max(1);
        *self = Self { windows, filter: Editor::default(), selected: start, columns, sticky, front };
    }

    /// The indices in `windows` of the windows matching the filter, in order.
    pub fn shown(&self) -> Vec<usize> {
        (0..self.windows.len()).filter(|&i| flip::matches(&self.windows[i], &self.filter)).collect()
    }

    /// The chosen window's place among those shown.
    pub fn place(&self) -> Option<usize> {
        let selected = self.selected?;
        self.shown().iter().position(|&i| i == selected)
    }

    /// The chosen window's handle.
    pub fn chosen(&self) -> Option<isize> {
        self.selected.and_then(|i| self.windows.get(i)).map(|window| window.id)
    }

    /// Moves the choice by `by` among the windows shown, going round at either end.
    pub fn step(&mut self, by: isize) -> Effect {
        let shown = self.shown();
        if shown.is_empty() {
            return Effect::None;
        }
        let len = shown.len() as isize;
        let at = self.place().map_or(if by > 0 { -1 } else { 0 }, |p| p as isize);
        self.selected = Some(shown[(at + by).rem_euclid(len) as usize]);
        Effect::Redraw
    }

    /// Moves the choice a row up (`by` < 0) or down, staying put at the first or last row.
    fn row(&mut self, by: isize) -> Effect {
        let shown = self.shown();
        let Some(at) = self.place() else { return self.step(by) };
        let target = at as isize + by * self.columns.max(1) as isize;
        match usize::try_from(target).ok().and_then(|t| shown.get(t)) {
            Some(&index) => {
                self.selected = Some(index);
                Effect::Redraw
            }
            None => Effect::None,
        }
    }

    fn select_place(&mut self, place: usize) -> Effect {
        match self.shown().get(place) {
            Some(&index) if self.selected != Some(index) => {
                self.selected = Some(index);
                Effect::Redraw
            }
            _ => Effect::None,
        }
    }

    pub fn key(&mut self, key: Key) -> Effect {
        match key {
            Key::Next => self.step(1),
            Key::Previous => self.step(-1),
            Key::Up => self.row(-1),
            Key::Down => self.row(1),
            Key::First => self.select_place(0),
            Key::Last => self.select_place(self.shown().len().saturating_sub(1)),
            Key::Enter => self.switch(),
            Key::Escape if self.filter.set("") => self.filtered(),
            Key::Escape => Effect::Close,
            Key::Close => self.press(Button::Close, self.selected),
            Key::Minimise => self.press(Button::Minimise, self.selected),
            Key::Pin => self.press(Button::Pin, self.selected),
        }
    }

    /// Switches to the chosen window; closes when nothing matches.
    pub fn switch(&self) -> Effect {
        match self.chosen() {
            Some(id) => Effect::Switch(id),
            None => Effect::Close,
        }
    }

    pub fn type_char(&mut self, ch: char) -> Effect {
        if self.filter.type_char(ch) { self.filtered() } else { Effect::None }
    }

    /// Replaces the filter.
    pub fn set_filter(&mut self, text: &str) -> Effect {
        if self.filter.set(text) { self.filtered() } else { Effect::None }
    }

    /// The edit of the filter a key press is, if any; Alt may be held, as it opened Flip. The arrows, Home, End and
    /// Delete are the windows', unless they select in the filter, move by words or delete what is selected.
    pub fn edit_key(&self, vk: u16, modifiers: Modifiers) -> Option<Edit> {
        if modifiers.ctrl && modifiers.alt {
            return None;
        }
        let edit = edit::key(vk, Modifiers { alt: false, ..modifiers })?;
        let ours = match edit {
            Edit::Move { to: To::WordLeft | To::WordRight, .. } | Edit::Move { select: true, .. } => {
                !self.filter.is_empty()
            }
            Edit::Move { .. } => false,
            Edit::Erase(To::Right | To::WordRight) | Edit::Cut => !self.filter.selection().is_empty(),
            _ => true,
        };
        ours.then_some(edit)
    }

    pub fn edit(&mut self, edit: Edit, clipboard: &dyn Clipboard) -> Effect {
        match self.filter.apply(edit, clipboard) {
            Change::None => Effect::None,
            Change::Moved => Effect::Redraw,
            Change::Text => self.filtered(),
        }
    }

    /// After a change of the filter: chooses the first window it shows, passing over the window in front when another
    /// matches too.
    fn filtered(&mut self) -> Effect {
        let shown = self.shown();
        let skip_front = self.front && shown.first() == Some(&0) && shown.len() > 1;
        self.selected = shown.get(usize::from(skip_front)).copied();
        Effect::Redraw
    }

    /// A click on the window at `index` in `windows`.
    pub fn click(&self, index: usize) -> Effect {
        self.windows.get(index).map_or(Effect::None, |window| Effect::Switch(window.id))
    }

    /// One of a window's buttons, by click or key: asks the window to close, minimise or stay on top, and shows
    /// the change at once.
    pub fn press(&mut self, button: Button, index: Option<usize>) -> Effect {
        let Some(index) = index.filter(|&i| i < self.windows.len()) else { return Effect::None };
        let id = self.windows[index].id;
        let name = match button {
            Button::Close => {
                // The choice stays at the same place among those shown, now on the next window.
                let place = self.place();
                self.windows.remove(index);
                self.selected = match self.selected {
                    Some(s) if s > index => Some(s - 1),
                    other => other,
                };
                if self.selected.is_none_or(|s| s >= self.windows.len() || s == index && place.is_some()) {
                    let shown = self.shown();
                    self.selected = place.and_then(|p| shown.get(p.min(shown.len().saturating_sub(1)))).copied();
                }
                "window.close"
            }
            Button::Minimise => {
                self.windows[index].minimised = true;
                "window.minimise"
            }
            Button::Pin => {
                let window = &mut self.windows[index];
                window.topmost = !window.topmost;
                "window.pin"
            }
        };
        Effect::Run(Action::Command(Invocation::with_arg(name, id.to_string())))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn window(id: isize, title: &str) -> FlipWindow {
        FlipWindow {
            id,
            title: title.into(),
            app: String::new(),
            icon: None,
            minimised: false,
            topmost: false,
            elsewhere: false,
            workspace: None,
        }
    }

    fn opened(titles: &[&str], reverse: bool, front: bool) -> State {
        let mut state = State::default();
        let windows = titles.iter().enumerate().map(|(i, t)| window(i as isize + 10, t)).collect();
        state.open(windows, reverse, false, front);
        state
    }

    #[test]
    fn opens_on_the_second_window_or_the_last_in_reverse() {
        assert_eq!(opened(&["a", "b", "c"], false, true).selected, Some(1));
        assert_eq!(opened(&["a", "b", "c"], true, true).selected, Some(2));
        // The desktop was in front: the most recent window is the one to go back to.
        assert_eq!(opened(&["a", "b", "c"], false, false).selected, Some(0));
        assert_eq!(opened(&["a"], false, true).selected, Some(0));
        assert_eq!(opened(&[], false, true).selected, None);
        assert_eq!(opened(&[], false, true).switch(), Effect::Close);
    }

    #[test]
    fn tab_goes_round_and_rows_stay_inside() {
        let mut s = opened(&["a", "b", "c", "d", "e"], false, true);
        s.columns = 2;
        assert_eq!(s.key(Key::Next), Effect::Redraw);
        assert_eq!(s.selected, Some(2));
        s.step(3);
        assert_eq!(s.selected, Some(0), "wraps past the end");
        s.key(Key::Previous);
        assert_eq!(s.selected, Some(4), "wraps past the start");
        assert_eq!(s.key(Key::Down), Effect::None, "no row below the last");
        assert_eq!(s.key(Key::Up), Effect::Redraw);
        assert_eq!(s.selected, Some(2));
        s.key(Key::First);
        assert_eq!(s.selected, Some(0));
        s.key(Key::Last);
        assert_eq!(s.selected, Some(4));
        assert_eq!(s.key(Key::Enter), Effect::Switch(14));
    }

    #[test]
    fn typing_filters_and_chooses_the_first_match_past_the_front_window() {
        let mut s = opened(&["Mail – Outlook", "notes.txt – Notepad", "Inbox – Mail", "Music"], false, true);
        s.type_char('m');
        assert_eq!(s.shown(), [0, 2, 3]);
        assert_eq!(s.selected, Some(2), "the window in front is passed over");
        s.type_char('u');
        assert_eq!(s.shown(), [3]);
        assert_eq!(s.chosen(), Some(13));
        s.type_char('x');
        assert_eq!(s.selected, None);
        assert_eq!(s.key(Key::Enter), Effect::Close);
        assert_eq!(s.key(Key::Next), Effect::None);
        s.edit(Edit::Erase(To::Left), &std::cell::RefCell::default());
        assert_eq!(s.chosen(), Some(13));
        assert_eq!(s.key(Key::Escape), Effect::Redraw, "Escape clears the filter first");
        assert!(s.filter.is_empty() && s.shown().len() == 4);
        assert_eq!(s.key(Key::Escape), Effect::Close);
        assert_eq!(s.type_char('\u{8}'), Effect::None);
    }

    #[test]
    fn buttons_change_the_window_shown_and_ask_for_the_change() {
        let mut s = opened(&["a", "b", "c"], false, true);
        let run = |name: &str, id: isize| Effect::Run(Action::Command(Invocation::with_arg(name, id.to_string())));
        assert_eq!(s.key(Key::Pin), run("window.pin", 11));
        assert!(s.windows[1].topmost);
        assert_eq!(s.key(Key::Minimise), run("window.minimise", 11));
        assert!(s.windows[1].minimised);
        assert_eq!(s.key(Key::Close), run("window.close", 11));
        assert_eq!(s.windows.len(), 2);
        assert_eq!(s.chosen(), Some(12), "the next window takes the closed one's place");
        assert_eq!(s.key(Key::Close), run("window.close", 12));
        assert_eq!(s.chosen(), Some(10), "the last closed: the one before is chosen");
        // Closing a window before the chosen one keeps the choice.
        let mut s = opened(&["a", "b", "c"], true, true);
        assert_eq!(s.press(Button::Close, Some(0)), run("window.close", 10));
        assert_eq!(s.chosen(), Some(12));
        assert_eq!(s.press(Button::Close, Some(7)), Effect::None);
    }

    #[test]
    fn editing_keys_reach_the_filter_and_never_close_a_window_by_mistake() {
        let mut s = opened(&["a", "b"], false, true);
        let none = Modifiers::default();
        let (ctrl, shift, alt) =
            (Modifiers { ctrl: true, ..none }, Modifiers { shift: true, ..none }, Modifiers { alt: true, ..none });
        assert_eq!(s.edit_key(VK_LEFT, shift), None, "no filter: the arrows choose windows");
        s.type_char('a');
        assert_eq!(s.edit_key(VK_LEFT, none), None);
        assert_eq!(s.edit_key(VK_DELETE, none), None, "Delete closes the chosen window");
        assert_eq!(s.edit_key(0x08, alt), Some(Edit::Erase(To::Left)), "Alt is still down from Alt+Tab");
        let all = s.edit_key(VK_A, ctrl).unwrap();
        assert_eq!(s.edit(all, &std::cell::RefCell::default()), Effect::Redraw);
        let delete = s.edit_key(VK_DELETE, none).expect("deletes what is selected");
        s.edit(delete, &std::cell::RefCell::default());
        assert_eq!((s.filter.as_str(), s.windows.len()), ("", 2));
    }

    #[test]
    fn keys_and_alt_letters() {
        let none = Modifiers::default();
        let alt = Modifiers { alt: true, ..none };
        let ctrl = Modifiers { ctrl: true, ..none };
        assert_eq!(key(VK_TAB, Modifiers { shift: true, ..none }), Some(Key::Previous));
        assert_eq!(key(VK_DELETE, alt), Some(Key::Close));
        assert_eq!(key(VK_M, ctrl), Some(Key::Minimise));
        assert_eq!(key(VK_M, none), None);
        assert_eq!(typed_with_alt(0x46, alt), Some('f'));
        assert_eq!(typed_with_alt(0x37, alt), Some('7'));
        assert_eq!(typed_with_alt(0x46, none), None, "without Alt, Windows sends the character");
        assert_eq!(typed_with_alt(0x46, Modifiers { ctrl: true, alt: true, shift: false }), None, "AltGr");
    }
}
