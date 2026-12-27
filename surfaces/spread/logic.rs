//! What Spread shows and what keys, typing, clicks and dragging do to it, decided without a window so it can be
//! tested. The windows, the filter and the choice are Flip's (`mochi_flip::logic`); this adds the desktops.

use mochi_core::command::{Action, Invocation};
use mochi_core::desktops::Desktops;
use mochi_core::events::SpreadNews;
use mochi_flip::logic::{self as flip, Button};
use mochi_ui::RectF;
use mochi_ui::edit::{Clipboard, Edit};
use mochi_windows::window::Modifiers;

/// The pointer moves this far before a press becomes a drag, DIPs.
const DRAG_AFTER: f32 = 6.0;

/// Something in the strip of desktops.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spot {
    /// A desktop, by index.
    Desktop(usize),
    /// Adds a desktop.
    New,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Effect {
    None,
    Redraw,
    /// Bring this window to the front and close.
    Switch(isize),
    /// Run this and close.
    Leave(Action),
    /// Run this, draw again, and stay.
    Run(Action),
    /// Add a desktop and stay.
    NewDesktop,
    /// Move a window to the desktop with this id.
    Move {
        window: isize,
        desktop: String,
    },
    Close,
}

/// A window being dragged to a desktop.
#[derive(Clone, Debug, PartialEq)]
pub struct Drag {
    /// Its index in the windows.
    pub index: usize,
    /// The desktop under the pointer.
    pub over: Option<usize>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    pub flip: flip::State,
    /// The desktop of each window, by handle.
    pub places: Vec<(isize, usize)>,
    pub desktops: Desktops,
    /// Windows can be dragged to desktops (`[spread] move_windows`).
    pub can_move: bool,
    pub drag: Option<Drag>,
    /// The window pressed and where, until it is let go or dragged.
    pub pressed: Option<(usize, f32, f32)>,
    /// A drag was given up with the button still down: letting go is not a click.
    pub given_up: bool,
}

fn command(name: &str, arg: impl ToString) -> Action {
    Action::Command(Invocation::with_arg(name, arg.to_string()))
}

impl State {
    /// Takes the windows and desktops as Spread opens, or again while it is open: the filter and the chosen window
    /// stay then.
    pub fn take(&mut self, news: SpreadNews, opening: bool) {
        let kept = (!opening).then(|| (self.flip.filter.clone(), self.flip.chosen()));
        self.places = news.windows.iter().map(|w| (w.window.id, w.desktop)).collect();
        self.desktops = news.desktops;
        self.drag = None;
        self.pressed = None;
        let windows = news.windows.into_iter().map(|w| w.window).collect();
        self.flip.open(windows, false, true, false);
        if let Some((filter, chosen)) = kept {
            self.flip.filter = filter;
            let shown = self.flip.shown();
            let same = shown.iter().copied().find(|&i| Some(self.flip.windows[i].id) == chosen);
            self.flip.selected = same.or(shown.first().copied());
        }
    }

    /// The desktop window `id` is on.
    pub fn desktop_of(&self, id: isize) -> usize {
        self.places.iter().find(|(window, _)| *window == id).map_or(self.desktops.current, |(_, desktop)| *desktop)
    }

    pub(crate) fn effect(&self, effect: flip::Effect) -> Effect {
        match effect {
            flip::Effect::None => Effect::None,
            flip::Effect::Redraw => Effect::Redraw,
            flip::Effect::Switch(id) => Effect::Switch(id),
            // Enter with nothing found: Pop may find it.
            flip::Effect::Close if !self.flip.filter.trim().is_empty() => {
                Effect::Leave(command("pop.open", self.flip.filter.trim()))
            }
            flip::Effect::Close => Effect::Close,
            flip::Effect::Run(action) => Effect::Run(action),
        }
    }

    pub fn key(&mut self, vk: u16, modifiers: Modifiers) -> Effect {
        const VK_1: u16 = 0x31;
        const VK_9: u16 = 0x39;
        self.pressed = None;
        if self.drag.take().is_some() {
            self.given_up = true;
            return Effect::Redraw;
        }
        if modifiers.ctrl && !modifiers.alt && (VK_1..=VK_9).contains(&vk) {
            return self.go(usize::from(vk - VK_1));
        }
        match flip::key(vk, modifiers) {
            Some(key) => {
                let effect = self.flip.key(key);
                self.effect(effect)
            }
            None => Effect::None,
        }
    }

    /// The edit of the filter a key press is, if any; during a drag every key gives the drag up instead.
    pub fn edit_key(&self, vk: u16, modifiers: Modifiers) -> Option<Edit> {
        if self.drag.is_some() { None } else { self.flip.edit_key(vk, modifiers) }
    }

    pub fn edit(&mut self, edit: Edit, clipboard: &dyn Clipboard) -> Effect {
        self.pressed = None;
        let effect = self.flip.edit(edit, clipboard);
        self.effect(effect)
    }

    pub fn type_char(&mut self, ch: char) -> Effect {
        // A space filters nothing by itself.
        if ch == ' ' && self.flip.filter.is_empty() {
            return Effect::None;
        }
        let effect = self.flip.type_char(ch);
        self.effect(effect)
    }

    /// Shows desktop `index`, which leaves Spread; the one shown already only closes it.
    fn go(&self, index: usize) -> Effect {
        if index >= self.desktops.list.len() {
            Effect::None
        } else if index == self.desktops.current {
            Effect::Close
        } else {
            Effect::Leave(command("desktops.switch", index + 1))
        }
    }

    pub fn click_spot(&self, spot: Spot) -> Effect {
        match spot {
            Spot::Desktop(index) => self.go(index),
            Spot::New => Effect::NewDesktop,
        }
    }

    pub fn click_window(&self, index: usize) -> Effect {
        self.effect(self.flip.click(index))
    }

    pub fn button(&mut self, button: Button, index: usize) -> Effect {
        let effect = self.flip.press(button, Some(index));
        self.effect(effect)
    }

    pub fn step(&mut self, by: isize) -> Effect {
        let effect = self.flip.step(by);
        self.effect(effect)
    }

    /// The left button went down on window `index`, which may start a drag.
    pub fn press(&mut self, index: Option<usize>, x: f32, y: f32) {
        self.given_up = false;
        self.pressed = index.filter(|_| self.can_move).map(|index| (index, x, y));
    }

    /// The pointer moved, over `spot`; true when a drag is under way.
    pub fn moved(&mut self, x: f32, y: f32, spot: Option<Spot>) -> bool {
        if let Some((index, from_x, from_y)) = self.pressed
            && self.drag.is_none()
            && (x - from_x).hypot(y - from_y) >= DRAG_AFTER
        {
            self.drag = Some(Drag { index, over: None });
        }
        let Some(drag) = &mut self.drag else { return false };
        drag.over = match spot {
            Some(Spot::Desktop(index)) => Some(index),
            _ => None,
        };
        true
    }

    /// Lets go; None when nothing was dragged and this is a click.
    pub fn release(&mut self) -> Option<Effect> {
        self.pressed = None;
        if std::mem::take(&mut self.given_up) {
            return Some(Effect::None);
        }
        let drag = self.drag.take()?;
        let Some(window) = self.flip.windows.get(drag.index).map(|window| window.id) else {
            return Some(Effect::Redraw);
        };
        let to = drag.over.filter(|over| *over != self.desktop_of(window));
        Some(match to.and_then(|over| self.desktops.list.get(over)) {
            Some(desktop) => Effect::Move { window, desktop: desktop.id.clone() },
            None => Effect::Redraw,
        })
    }

    pub fn cancel_drag(&mut self) -> Effect {
        self.pressed = None;
        if self.drag.take().is_none() {
            return Effect::None;
        }
        self.given_up = true;
        Effect::Redraw
    }
}

/// Something in the strip and where it is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpotHit {
    pub rect: RectF,
    pub spot: Spot,
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use mochi_core::desktops::Desktop;
    use mochi_core::events::{FlipWindow, SpreadWindow};

    pub(crate) fn news(windows: &[(isize, &str, usize)], desktops: usize) -> SpreadNews {
        let window = |&(id, title, desktop): &(isize, &str, usize)| SpreadWindow {
            window: FlipWindow {
                id,
                title: title.into(),
                app: String::new(),
                icon: None,
                minimised: false,
                topmost: false,
                elsewhere: desktop != 0,
                workspace: None,
            },
            desktop,
        };
        let desktop = |i: usize| Desktop { id: format!("id{i}"), name: format!("Desktop {}", i + 1) };
        SpreadNews {
            windows: windows.iter().map(window).collect(),
            desktops: Desktops { list: (0..desktops).map(desktop).collect(), current: 0 },
        }
    }

    fn opened() -> State {
        let mut state = State { can_move: true, ..State::default() };
        state.take(news(&[(1, "mail"), (2, "code"), (3, "music")].map(|(i, t)| (i, t, usize::from(i == 3))), 2), true);
        state
    }

    const NONE: Modifiers = Modifiers { shift: false, ctrl: false, alt: false };
    const CTRL: Modifiers = Modifiers { ctrl: true, ..NONE };
    const ENTER: u16 = 0x0D;
    const ESCAPE: u16 = 0x1B;

    #[test]
    fn enter_switches_or_asks_pop() {
        let mut s = opened();
        assert_eq!(s.key(ENTER, NONE), Effect::Switch(1), "the window in front is chosen first");
        s.type_char(' ');
        for ch in "mus".chars() {
            assert_eq!(s.type_char(ch), Effect::Redraw);
        }
        assert_eq!(s.key(ENTER, NONE), Effect::Switch(3));
        s.type_char('x');
        assert_eq!(s.key(ENTER, NONE), Effect::Leave(command("pop.open", "musx")));
        assert_eq!(s.key(ESCAPE, NONE), Effect::Redraw, "Escape clears the filter");
        assert_eq!(s.key(ESCAPE, NONE), Effect::Close);
    }

    #[test]
    fn desktops_are_a_key_or_a_click_away() {
        let mut s = opened();
        assert_eq!(s.key(0x32, CTRL), Effect::Leave(command("desktops.switch", 2)));
        assert_eq!(s.key(0x31, CTRL), Effect::Close, "it is shown already");
        assert_eq!(s.key(0x35, CTRL), Effect::None);
        assert_eq!(s.click_spot(Spot::Desktop(1)), Effect::Leave(command("desktops.switch", 2)));
        assert_eq!(s.click_spot(Spot::New), Effect::NewDesktop);
    }

    #[test]
    fn dragging_onto_a_desktop_moves_the_window_there() {
        let mut s = opened();
        s.press(Some(1), 10.0, 10.0);
        assert!(!s.moved(12.0, 10.0, None), "a twitch is still a click");
        assert_eq!(s.release(), None);
        s.press(Some(1), 10.0, 10.0);
        assert!(s.moved(60.0, 10.0, Some(Spot::Desktop(1))));
        assert_eq!(s.release(), Some(Effect::Move { window: 2, desktop: "id1".into() }));
        // Onto its own desktop, or nowhere: nothing moves.
        for spot in [Some(Spot::Desktop(0)), Some(Spot::New), None] {
            s.press(Some(1), 10.0, 10.0);
            s.moved(60.0, 10.0, spot);
            assert_eq!(s.release(), Some(Effect::Redraw));
        }
        s.press(Some(1), 10.0, 10.0);
        s.moved(60.0, 10.0, Some(Spot::Desktop(1)));
        assert_eq!(s.key(ESCAPE, NONE), Effect::Redraw);
        assert_eq!(s.release(), Some(Effect::None), "letting go after Escape is no click");
        s.press(Some(1), 10.0, 10.0);
        assert_eq!(s.release(), None);
        s.can_move = false;
        s.press(Some(1), 10.0, 10.0);
        assert!(!s.moved(60.0, 10.0, Some(Spot::Desktop(1))), "only when asked for");
    }

    #[test]
    fn a_new_list_keeps_the_filter_and_the_choice() {
        let mut s = opened();
        s.type_char('m');
        s.step(1);
        assert_eq!(s.flip.chosen(), Some(3));
        s.take(news(&[(3, "music", 0), (1, "mail", 0), (4, "maps", 1)], 3), false);
        assert_eq!((s.flip.filter.as_str(), s.flip.chosen()), ("m", Some(3)));
        assert_eq!((s.desktop_of(3), s.desktop_of(4)), (0, 1));
        s.take(news(&[(1, "mail", 0)], 1), false);
        assert_eq!(s.flip.chosen(), Some(1));
        s.take(news(&[(1, "mail", 0)], 1), true);
        assert!(s.flip.filter.is_empty());
    }
}
