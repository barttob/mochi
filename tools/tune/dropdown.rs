//! A list that drops down from a button, over the rest of the window: typing narrows it, and the wheel, its scroll bar
//! and the keyboard go through it. It scrolls by whole rows, so nothing needs cutting off at its edges.

use mochi_core::command::Action;
use mochi_glaze::{TextSize, Theme};
use mochi_ui::aloud::{Act, Node, Role, Scene, Spot, id_of};
use mochi_ui::edit::{Change, Clipboard, Edit, Editor};
use mochi_ui::{DrawOp, Font, Measure, RectF, glyph};

use crate::kit::{VK_DOWN, VK_ESCAPE, VK_PAGE_DOWN, VK_PAGE_UP, VK_RETURN, VK_TAB, VK_UP};

const VK_END: u16 = 0x23;
const VK_HOME: u16 = 0x24;

/// The least the list is wide, DIPs.
const WIDTH: f32 = 300.0;
const ROW: f32 = 30.0;
/// The line at the top with what is typed.
const FIELD: f32 = 38.0;
const INSET: f32 = 6.0;
/// The strip at the right with the scroll bar.
const BAR: f32 = 14.0;
/// Between the button and the list.
const GAP: f32 = 4.0;
/// Rows shown at once, at most.
const MOST: usize = 10;
/// Rows a notch of the wheel moves.
const NOTCH: i32 = 3;

pub(crate) struct Choice {
    pub text: String,
    /// The font its text is shown in; None for the window's own.
    pub font: Option<String>,
    pub action: Action,
}

/// What an app asks to be dropped down.
pub(crate) struct Menu {
    /// What the button it hangs from does.
    pub anchor: Action,
    /// Shown while nothing is typed.
    pub hint: &'static str,
    pub choices: Vec<Choice>,
    /// The one in use.
    pub chosen: Option<usize>,
}

/// What became of the list after something happened.
#[derive(Debug, PartialEq)]
pub(crate) enum Heard {
    Nothing,
    Changed,
    Close,
    Choose(Action),
}

/// An open list. Positions are in DIPs of the window's content.
pub(crate) struct Dropdown {
    menu: Menu,
    typed: Editor,
    /// The choices that match what is typed.
    found: Vec<usize>,
    /// Among `found`: the highlighted one, and the first one in sight.
    current: usize,
    first: usize,
    area: RectF,
    rows: usize,
    /// The scroll bar is held.
    held: bool,
    /// Wheel movement too small for a row yet, in its own units times `NOTCH`.
    wheel: i32,
}

impl Dropdown {
    pub fn new(menu: Menu) -> Self {
        let mut list = Self {
            menu,
            typed: Editor::default(),
            found: Vec::new(),
            current: 0,
            first: 0,
            area: RectF::default(),
            rows: 1,
            held: false,
            wheel: 0,
        };
        list.find();
        list
    }

    pub fn anchor(&self) -> &Action {
        &self.menu.anchor
    }

    /// Puts the list under `button`, or above it when there is more room, in a window `height` tall.
    pub fn place(&mut self, button: RectF, height: f32) {
        let (below, above) = (height - button.bottom() - GAP, button.y - GAP);
        let fits = |room: f32| ((room - FIELD - INSET) / ROW).max(1.0) as usize;
        let wanted = self.menu.choices.len().clamp(1, MOST);
        let down = fits(below) >= wanted || below >= above;
        self.rows = wanted.min(fits(if down { below } else { above }));
        let (w, h) = (button.w.max(WIDTH), FIELD + self.rows as f32 * ROW + INSET);
        let y = if down { button.bottom() + GAP } else { button.y - GAP - h };
        let opening = self.area == RectF::default();
        self.area = RectF::new((button.right() - w).max(0.0), y, w, h);
        if opening {
            self.centre();
        } else {
            self.reveal();
        }
    }

    /// Shows the highlighted choice with others around it.
    fn centre(&mut self) {
        self.first = self.current.saturating_sub(self.rows / 2).min(self.last_first());
    }

    /// Looks for what is typed. The highlight goes to the first choice that starts with it, or with nothing typed to
    /// the one in use.
    fn find(&mut self) {
        let typed = self.typed.to_lowercase();
        let lower: Vec<String> = self.menu.choices.iter().map(|choice| choice.text.to_lowercase()).collect();
        self.found =
            (0..lower.len()).filter(|&i| typed.split_whitespace().all(|word| lower[i].contains(word))).collect();
        let best =
            |i: &usize| if typed.is_empty() { Some(*i) == self.menu.chosen } else { lower[*i].starts_with(&typed) };
        self.current = self.found.iter().position(best).unwrap_or(0);
        self.centre();
    }

    fn last_first(&self) -> usize {
        self.found.len().saturating_sub(self.rows)
    }

    fn reveal(&mut self) {
        self.first =
            self.first.clamp((self.current + 1).saturating_sub(self.rows), self.current).min(self.last_first());
    }

    fn row(&self, i: usize) -> RectF {
        let y = self.area.y + FIELD + i as f32 * ROW;
        RectF::new(self.area.x + INSET, y, self.area.w - INSET - BAR, ROW)
    }

    /// The place among `found` of the row at (`x`, `y`).
    fn at(&self, x: f32, y: f32) -> Option<usize> {
        let shown = self.rows.min(self.found.len() - self.first);
        (0..shown).find(|&i| self.row(i).contains(x, y)).map(|i| self.first + i)
    }

    /// The scroll bar's track and thumb, when there is more than fits.
    fn bar(&self) -> Option<(RectF, RectF)> {
        let last = self.last_first();
        if last == 0 {
            return None;
        }
        let track = RectF::new(self.area.right() - BAR, self.area.y + FIELD, BAR, self.rows as f32 * ROW);
        let h = (track.h * self.rows as f32 / self.found.len() as f32).max(24.0);
        let y = track.y + (track.h - h) * self.first as f32 / last as f32;
        Some((track, RectF::new(track.x + 5.0, y, 4.0, h)))
    }

    /// Moves the middle of the held scroll bar to `y`.
    fn slide(&mut self, y: f32) -> Heard {
        let Some((track, thumb)) = self.bar() else { return Heard::Nothing };
        let part = ((y - track.y - thumb.h / 2.0) / (track.h - thumb.h).max(1.0)).clamp(0.0, 1.0);
        let first = (part * self.last_first() as f32).round() as usize;
        if std::mem::replace(&mut self.first, first) == first { Heard::Nothing } else { Heard::Changed }
    }

    pub fn pressed(&mut self, x: f32, y: f32) -> Heard {
        if !self.area.contains(x, y) {
            return Heard::Close;
        }
        self.held = self.bar().is_some_and(|(track, _)| track.contains(x, y));
        if self.held { self.slide(y) } else { Heard::Nothing }
    }

    pub fn moved(&mut self, x: f32, y: f32) -> Heard {
        if self.held {
            return self.slide(y);
        }
        match self.at(x, y) {
            Some(i) if i != self.current => {
                self.current = i;
                Heard::Changed
            }
            _ => Heard::Nothing,
        }
    }

    pub fn released(&mut self, x: f32, y: f32) -> Heard {
        if std::mem::take(&mut self.held) {
            return Heard::Nothing;
        }
        self.at(x, y).map_or(Heard::Nothing, |i| self.choose(i))
    }

    pub fn left(&mut self) {
        self.held = false;
    }

    pub fn wheel(&mut self, delta: i32, x: f32, y: f32) -> Heard {
        self.wheel += delta * NOTCH;
        let rows = self.wheel / 120;
        self.wheel %= 120;
        let first = self.first.saturating_add_signed(-rows as isize).min(self.last_first());
        if std::mem::replace(&mut self.first, first) == first {
            return Heard::Nothing;
        }
        self.moved(x, y);
        Heard::Changed
    }

    fn choose(&self, i: usize) -> Heard {
        self.found.get(i).map_or(Heard::Nothing, |&i| Heard::Choose(self.menu.choices[i].action.clone()))
    }

    pub fn key(&mut self, vk: u16) -> Heard {
        let last = self.found.len().saturating_sub(1);
        self.current = match vk {
            VK_ESCAPE | VK_TAB => return Heard::Close,
            VK_RETURN => return self.choose(self.current),
            VK_UP => self.current.saturating_sub(1),
            VK_DOWN => (self.current + 1).min(last),
            VK_PAGE_UP => self.current.saturating_sub(self.rows),
            VK_PAGE_DOWN => (self.current + self.rows).min(last),
            VK_HOME => 0,
            VK_END => last,
            _ => return Heard::Nothing,
        };
        self.reveal();
        Heard::Changed
    }

    pub fn typed(&mut self, ch: char) -> Heard {
        // The Space that pressed the button may arrive as a character once the list is open.
        if (ch == ' ' && self.typed.is_empty()) || !self.typed.type_char(ch) {
            return Heard::Nothing;
        }
        self.find();
        Heard::Changed
    }

    /// What is typed, for the mouse.
    pub fn text(&mut self) -> &mut Editor {
        &mut self.typed
    }

    /// An editing key for what is typed.
    pub fn edit(&mut self, edit: Edit, clipboard: &dyn Clipboard) -> Heard {
        match self.typed.apply(edit, clipboard) {
            Change::None => return Heard::Nothing,
            Change::Moved => {}
            Change::Text => self.find(),
        }
        Heard::Changed
    }

    /// The list in words, for screen readers.
    pub fn scene(&self, title: &str, spot: &Spot) -> Scene {
        let mut scene = Scene::window(title);
        scene.push(Node {
            id: id_of("typed"),
            role: Role::Field,
            name: self.menu.hint.into(),
            text: Some(self.typed.to_string()),
            focusable: true,
            ..Node::default()
        });
        let parent =
            scene.push(Node { id: id_of("choices"), role: Role::List, name: "Choices".into(), ..Node::default() });
        for (at, &index) in self.found.iter().enumerate() {
            let row = at.checked_sub(self.first).filter(|row| *row < self.rows);
            scene.push(Node {
                id: id_of(("choice", index)),
                parent,
                role: Role::Item,
                name: self.menu.choices[index].text.clone(),
                help: if self.menu.chosen == Some(index) { "in use".into() } else { String::new() },
                rect: row.and_then(|row| spot.pixels(self.row(row))),
                focusable: true,
                chosen: Some(at == self.current),
                place: Some((at + 1, self.found.len())),
                acts: true,
                ..Node::default()
            });
        }
        scene.enclose(parent);
        let current = self.found.get(self.current).map(|index| id_of(("choice", *index)));
        scene.focus = Some(current.unwrap_or_else(|| id_of("typed")));
        scene
    }

    /// Does what a screen reader wants with a choice or what is typed.
    pub fn act(&mut self, id: u64, act: &Act) -> Heard {
        if id == id_of("typed") {
            return match act {
                Act::Type(text) if self.typed.set(text) => {
                    self.find();
                    Heard::Changed
                }
                _ => Heard::Nothing,
            };
        }
        let Some(at) = self.found.iter().position(|index| id_of(("choice", *index)) == id) else {
            return Heard::Nothing;
        };
        match act {
            Act::Do => self.choose(at),
            Act::Focus | Act::Choose | Act::Show => {
                self.current = at;
                self.reveal();
                Heard::Changed
            }
            _ => Heard::Nothing,
        }
    }

    pub fn ops(&self, theme: &Theme, measure: &dyn Measure) -> Vec<DrawOp> {
        let p = theme.palette;
        let font = Font { family: theme.font.clone(), size: theme.font_size, bold: false };
        let icon = |rect, glyph: char, colour| DrawOp::Text {
            rect,
            text: glyph.to_string(),
            font: Font { family: theme.icon_font.clone(), size: theme.text_size(TextSize::Caption), bold: false },
            colour,
            centre: true,
        };
        let text = |rect, text: &str, font: &Font, colour| DrawOp::Text {
            rect,
            text: text.into(),
            font: font.clone(),
            colour,
            centre: false,
        };
        let edge = p.text_muted.with_alpha(70);
        let mut ops = vec![
            DrawOp::Fill { rect: self.area, radius: 8.0, colour: p.surface.with_alpha(255) },
            DrawOp::Fill { rect: self.area, radius: 8.0, colour: p.raised.with_alpha(14) },
            DrawOp::Stroke { rect: self.area, radius: 8.0, colour: edge, width: 1.0 },
        ];
        let field = RectF::new(self.area.x + 34.0, self.area.y, self.area.w - 46.0, FIELD - INSET);
        ops.push(icon(RectF::new(self.area.x + INSET, field.y, 28.0, field.h), glyph::SEARCH, p.text_muted));
        if self.typed.is_empty() {
            ops.push(text(field, self.menu.hint, &font, p.text_muted));
        }
        ops.extend(self.typed.draw(field, field.h - 16.0, &font, p.text, theme, measure));
        let rule = RectF::new(self.area.x, field.bottom(), self.area.w, 1.0);
        ops.push(DrawOp::Fill { rect: rule, radius: 0.0, colour: edge });
        if self.found.is_empty() {
            let row = self.row(0);
            ops.push(text(
                RectF::new(row.x + 28.0, row.y, row.w - 28.0, row.h),
                "Nothing matches",
                &font,
                p.text_muted,
            ));
        }
        for (i, &choice) in self.found.iter().enumerate().skip(self.first).take(self.rows) {
            let row = self.row(i - self.first);
            if i == self.current {
                ops.push(DrawOp::Fill { rect: row, radius: 5.0, colour: p.raised });
            }
            if self.menu.chosen == Some(choice) {
                ops.push(icon(RectF::new(row.x, row.y, 28.0, row.h), glyph::CHECK, p.accent));
            }
            let choice = &self.menu.choices[choice];
            let own = choice.font.as_ref().map(|family| Font { family: family.clone(), ..font.clone() });
            let rect = RectF::new(row.x + 28.0, row.y, row.w - 34.0, row.h);
            ops.push(text(rect, &choice.text, own.as_ref().unwrap_or(&font), p.text));
        }
        if let Some((_, thumb)) = self.bar() {
            ops.push(DrawOp::Fill { rect: thumb, radius: 2.0, colour: p.text_muted });
        }
        ops
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(names: &[&str], chosen: usize) -> Dropdown {
        let choices = names.iter().map(|name| Choice {
            text: name.to_string(),
            font: None,
            action: Action::command(name.replace(' ', "-")),
        });
        let anchor = Action::command("open");
        let menu = Menu { anchor, hint: "", choices: choices.collect(), chosen: Some(chosen) };
        let mut list = Dropdown::new(menu);
        list.place(RectF::new(400.0, 100.0, 200.0, 30.0), 600.0);
        list
    }

    fn many(chosen: usize) -> Dropdown {
        let names: Vec<String> = (0..50).map(|i| format!("Font {i:02}")).collect();
        list(&names.iter().map(String::as_str).collect::<Vec<_>>(), chosen)
    }

    fn picks(name: &str) -> Heard {
        Heard::Choose(Action::command(name))
    }

    #[test]
    fn typing_narrows_the_list() {
        let mut list = list(&["Comic Sans MS", "Open Sans", "Sans One", "Segoe UI"], 3);
        assert_eq!(list.typed(' '), Heard::Nothing, "the Space that opened it");
        assert_eq!(list.key(VK_RETURN), picks("Segoe-UI"), "starts at the one in use");
        "sans".chars().for_each(|ch| drop(list.typed(ch)));
        assert_eq!(list.found, [0, 1, 2]);
        assert_eq!(list.key(VK_RETURN), picks("Sans-One"), "what starts with it comes first");
        " op".chars().for_each(|ch| drop(list.typed(ch)));
        assert_eq!(list.key(VK_RETURN), picks("Open-Sans"));
        list.typed('x');
        assert_eq!((list.key(VK_DOWN), list.key(VK_RETURN)), (Heard::Changed, Heard::Nothing), "nothing matches");
        assert_eq!(list.pressed(450.0, 180.0), Heard::Nothing);
        assert_eq!(list.released(450.0, 180.0), Heard::Nothing);
        let clip = std::cell::RefCell::default();
        assert_eq!(list.edit(Edit::SelectAll, &clip), Heard::Changed);
        assert_eq!(list.edit(Edit::Cut, &clip), Heard::Changed);
        assert_eq!((list.found.len(), list.key(VK_RETURN)), (4, picks("Segoe-UI")));
        assert_eq!(list.key(VK_ESCAPE), Heard::Close);
    }

    #[test]
    fn keys_keep_the_highlight_in_sight() {
        let mut list = many(20);
        let seen = |list: &Dropdown| (list.first..list.first + list.rows).contains(&list.current);
        assert_eq!((list.first, list.rows), (15, MOST), "opens with the one in use in the middle");
        for (vk, current) in [(VK_PAGE_DOWN, 30), (VK_END, 49), (VK_DOWN, 49), (VK_UP, 48), (VK_HOME, 0), (VK_UP, 0)] {
            list.key(vk);
            assert_eq!(list.current, current);
            assert!(seen(&list), "{current} from {}", list.first);
        }
    }

    #[test]
    fn the_pointer_scrolls_and_chooses() {
        let mut list = many(0);
        let row = list.row(1);
        assert_eq!(list.wheel(-60, row.x, row.y), Heard::Changed);
        assert_eq!(list.first, 1);
        assert_eq!(list.wheel(-60, row.x, row.y), Heard::Changed);
        assert_eq!((list.first, list.current), (3, 4), "half notches add up, and the pointer highlights");
        assert_eq!(list.pressed(row.x, row.y), Heard::Nothing);
        assert_eq!(list.released(row.x, row.y), picks("Font-04"));
        list.wheel(-12000, row.x, row.y);
        assert_eq!(list.first, 40);
        let (track, _) = list.bar().unwrap();
        assert_eq!(list.pressed(track.x + 7.0, track.y), Heard::Changed);
        assert_eq!(list.first, 0);
        list.moved(track.x + 7.0, track.bottom());
        assert_eq!((list.first, list.released(row.x, row.y)), (40, Heard::Nothing), "letting go chooses nothing");
        assert_eq!(list.pressed(410.0, 110.0), Heard::Close, "its button closes it");
    }

    #[test]
    fn it_opens_where_there_is_room() {
        let mut list = many(0);
        for y in [0.0, 100.0, 280.0, 400.0, 560.0] {
            let button = RectF::new(400.0, y, 200.0, 30.0);
            list.place(button, 600.0);
            assert!(list.area.y >= 0.0 && list.area.bottom() <= 600.0, "{:?}", list.area);
            assert!(list.area.y >= button.bottom() || list.area.bottom() <= button.y, "beside its button");
            assert_eq!(list.area.right(), button.right());
            assert!(list.rows >= 7);
        }
    }
}
