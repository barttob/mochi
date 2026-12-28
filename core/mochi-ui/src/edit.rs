//! Text being edited: its caret and selection, what Windows' usual editing keys do to it, undo, and how it is drawn.
//! Every place in Mochi that takes typing uses this. It is one line, or many in a box (`area`).

pub(crate) mod area;

use std::cell::{Cell, RefCell};
use std::ops::{Deref, Range};

use mochi_glaze::{Rgba, Theme};

use crate::{DrawOp, Font, Measure, RectF};

const VK_BACK: u16 = 0x08;
const VK_END: u16 = 0x23;
const VK_HOME: u16 = 0x24;
const VK_LEFT: u16 = 0x25;
const VK_RIGHT: u16 = 0x27;
const VK_INSERT: u16 = 0x2D;
const VK_DELETE: u16 = 0x2E;
const VK_A: u16 = 0x41;
const VK_C: u16 = 0x43;
const VK_V: u16 = 0x56;
const VK_X: u16 = 0x58;
const VK_Y: u16 = 0x59;
const VK_Z: u16 = 0x5A;

/// The most one paste puts in, in characters: these are fields for a line, and every keystroke measures the text.
const MAX_PASTE: usize = 4096;
const MAX_UNDO: usize = 100;
/// Room kept at the right for the caret, DIPs.
const CARET_ROOM: f32 = 3.0;
/// How far beside the text a press still counts as on it, DIPs, so the caret is easy to put at either end.
const REACH: f32 = 10.0;

/// The modifier keys held during a key press.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Modifiers {
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
}

/// How the left mouse button was pressed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Press {
    /// 2 for the second press of a double click, 3 for the third in a row and any after it.
    pub clicks: u8,
    pub shift: bool,
}

/// Where the caret goes, or what is erased up to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum To {
    Left,
    Right,
    WordLeft,
    WordRight,
    Start,
    End,
}

/// What an editing key asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edit {
    Move {
        to: To,
        select: bool,
    },
    /// Erases the selection, or without one what is between the caret and there.
    Erase(To),
    SelectAll,
    Copy,
    Cut,
    Paste,
    Undo,
    Redo,
}

/// The editing key a key press is, if any.
pub fn key(vk: u16, modifiers: Modifiers) -> Option<Edit> {
    let Modifiers { shift, ctrl, alt } = modifiers;
    // Ctrl with Alt is AltGr, which types characters on many layouts.
    if alt {
        return None;
    }
    let go = |to| Edit::Move { to, select: shift };
    Some(match vk {
        VK_LEFT if ctrl => go(To::WordLeft),
        VK_LEFT => go(To::Left),
        VK_RIGHT if ctrl => go(To::WordRight),
        VK_RIGHT => go(To::Right),
        VK_HOME => go(To::Start),
        VK_END => go(To::End),
        VK_BACK if ctrl => Edit::Erase(To::WordLeft),
        VK_BACK => Edit::Erase(To::Left),
        VK_DELETE if shift => Edit::Cut,
        VK_DELETE if ctrl => Edit::Erase(To::WordRight),
        VK_DELETE => Edit::Erase(To::Right),
        VK_INSERT if ctrl => Edit::Copy,
        VK_INSERT if shift => Edit::Paste,
        VK_A if ctrl => Edit::SelectAll,
        VK_C if ctrl => Edit::Copy,
        VK_X if ctrl => Edit::Cut,
        VK_V if ctrl => Edit::Paste,
        VK_Z if ctrl && shift => Edit::Redo,
        VK_Z if ctrl => Edit::Undo,
        VK_Y if ctrl => Edit::Redo,
        _ => return None,
    })
}

/// As `key`, for a field above a list of results: Home and End go through the list, unless Shift selects with them.
pub fn key_above_list(vk: u16, modifiers: Modifiers) -> Option<Edit> {
    if matches!(vk, VK_HOME | VK_END) && !modifiers.shift { None } else { key(vk, modifiers) }
}

/// The clipboard, as far as editing needs it.
pub trait Clipboard {
    fn get(&self) -> Option<String>;
    /// Puts `text` on it; false when that failed.
    fn set(&self, text: &str) -> bool;
}

/// A clipboard of one's own, for tests.
impl Clipboard for RefCell<String> {
    fn get(&self) -> Option<String> {
        Some(self.borrow().clone())
    }

    fn set(&self, text: &str) -> bool {
        self.replace(text.to_string());
        true
    }
}

/// What an edit did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    None,
    /// Only the caret or the selection.
    Moved,
    Text,
}

/// Edits of one kind in a row are undone together.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Run {
    #[default]
    None,
    Typing,
    Erasing,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Past {
    text: String,
    caret: usize,
    anchor: usize,
}

/// The mouse button is held on the text: moving selects from here on.
#[derive(Clone, Debug, PartialEq)]
struct Grab {
    /// What the press selected, or an empty range at the caret; it stays selected.
    from: Range<usize>,
    /// Selects whole words.
    words: bool,
}

/// The text, readable as a `str`. Positions are bytes, always at character boundaries.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Editor {
    text: String,
    caret: usize,
    /// The selection's other end; at the caret when nothing is selected.
    anchor: usize,
    undo: Vec<Past>,
    redo: Vec<Past>,
    run: Run,
    /// The first position on show when the text is wider than its field. Drawing moves it to keep the caret in sight.
    first: Cell<usize>,
    /// Where and in which font the text was last drawn, for the mouse.
    place: RefCell<Option<(RectF, Font)>>,
    grab: Option<Grab>,
    /// It is in a box, over many lines.
    area: Cell<bool>,
    /// The first line on show in the box.
    top: Cell<usize>,
    /// The caret has moved since the box was last drawn, which then shows it.
    reveal: Cell<bool>,
    /// How far across the caret goes while it moves from line to line.
    goal: Option<f32>,
}

/// The caret at the end, nothing selected.
impl From<&str> for Editor {
    fn from(text: &str) -> Self {
        Self { text: text.into(), caret: text.len(), anchor: text.len(), ..Self::default() }
    }
}

impl Deref for Editor {
    type Target = str;

    fn deref(&self) -> &str {
        &self.text
    }
}

impl PartialEq<&str> for Editor {
    fn eq(&self, other: &&str) -> bool {
        self.text == *other
    }
}

/// Whether `ch` is drawn as part of the character before it.
fn joins(ch: char) -> bool {
    matches!(ch, '\u{300}'..='\u{36f}' | '\u{200d}' | '\u{20e3}' | '\u{fe00}'..='\u{fe0f}' | '\u{1f3fb}'..='\u{1f3ff}')
}

impl Editor {
    pub fn as_str(&self) -> &str {
        &self.text
    }

    /// `text` all selected, so typing replaces it: for a name about to be changed.
    pub fn selected(text: &str) -> Self {
        Self { anchor: 0, ..Self::from(text) }
    }

    pub fn selection(&self) -> Range<usize> {
        self.caret.min(self.anchor)..self.caret.max(self.anchor)
    }

    /// Replaces all of the text, the caret at its end; false when it was that already. Can be undone.
    pub fn set(&mut self, text: &str) -> bool {
        if self.text == text {
            return false;
        }
        self.replace(0..self.text.len(), text, Run::None);
        true
    }

    /// Types `ch` over the selection; false for a control character, which is a key and not text.
    pub fn type_char(&mut self, ch: char) -> bool {
        if ch.is_control() {
            return false;
        }
        if ch.is_whitespace() {
            // Undo goes back word by word.
            self.run = Run::None;
        }
        self.replace(self.selection(), ch.encode_utf8(&mut [0; 4]), Run::Typing);
        true
    }

    pub fn apply(&mut self, edit: Edit, clipboard: &dyn Clipboard) -> Change {
        let selection = self.selection();
        match edit {
            Edit::Move { to, select } => {
                let caret = match to {
                    // Without Shift, the arrows leave a selection at its end on that side.
                    To::Left if !select && !selection.is_empty() => selection.start,
                    To::Right if !select && !selection.is_empty() => selection.end,
                    _ => self.target(to),
                };
                self.select(if select { self.anchor } else { caret }, caret)
            }
            Edit::SelectAll => self.select(0, self.text.len()),
            Edit::Erase(to) => {
                let range = if selection.is_empty() {
                    let target = self.target(to);
                    self.caret.min(target)..self.caret.max(target)
                } else {
                    self.run = Run::None;
                    selection
                };
                if range.is_empty() {
                    return Change::None;
                }
                self.replace(range, "", Run::Erasing);
                Change::Text
            }
            Edit::Copy | Edit::Cut => {
                // Nothing selected leaves the clipboard alone, and a failed copy leaves the text.
                if selection.is_empty() || !clipboard.set(&self.text[selection.clone()]) || edit == Edit::Copy {
                    return Change::None;
                }
                self.replace(selection, "", Run::None);
                Change::Text
            }
            Edit::Paste => {
                let Some(text) = clipboard.get() else { return Change::None };
                let text = one_line(&text);
                if text.is_empty() {
                    return Change::None;
                }
                self.replace(selection, &text, Run::None);
                Change::Text
            }
            Edit::Undo => self.travel(true),
            Edit::Redo => self.travel(false),
        }
    }

    /// Says where the text is when `draw` did not: an empty field may show only a hint.
    pub fn put(&self, rect: RectF, font: &Font) {
        self.place.replace(Some((rect, font.clone())));
    }

    /// The text is not on show, so the mouse cannot reach it.
    pub fn take_away(&self) {
        self.place.replace(None);
    }

    /// The left button went down at (`x`, `y`), in the coordinates the text was drawn in. On the text, this puts the
    /// caret there, or selects a word (double click) or everything (triple click), and holds the text until
    /// `release`; false when the press was elsewhere.
    pub fn press(&mut self, x: f32, y: f32, press: Press, m: &dyn Measure) -> bool {
        let over = self.is_over(x, y);
        if over {
            self.take_hold((x, y), press, m);
        }
        over
    }

    /// Whether a press at (`x`, `y`) would be on the text.
    pub fn is_over(&self, x: f32, y: f32) -> bool {
        let on_text =
            |(rect, _): &(RectF, Font)| RectF::new(rect.x - REACH, rect.y, rect.w + 2.0 * REACH, rect.h).contains(x, y);
        self.place.borrow().as_ref().is_some_and(on_text)
    }

    /// As `press`, for a press known to be on the field.
    pub(crate) fn take_hold(&mut self, (x, y): (f32, f32), press: Press, m: &dyn Measure) {
        let x = self.place.borrow().as_ref().map_or(x, |(rect, _)| x.min(rect.right()).max(rect.x));
        let (at, under) = self.position(x, y, m);
        let from = match press.clicks {
            0 | 1 if press.shift => self.anchor..self.anchor,
            0 | 1 => at..at,
            2 => self.word(under),
            _ if self.area.get() => self.paragraph(at),
            _ => 0..self.text.len(),
        };
        self.select(from.start, if press.clicks <= 1 { at } else { from.end });
        self.grab = Some(Grab { from, words: press.clicks == 2 });
    }

    /// The pointer moved to `x` with the text held: selects up to there, going further along a long text the further
    /// beside it the pointer is. Whether that changed anything; None when the text is not held.
    pub fn drag(&mut self, x: f32, m: &dyn Measure) -> Option<bool> {
        self.drag_to(x, 0.0, m)
    }

    /// As `drag`, for text that may be in a box.
    pub(crate) fn drag_to(&mut self, x: f32, y: f32, m: &dyn Measure) -> Option<bool> {
        let Grab { from, words } = self.grab.clone()?;
        let (at, under) = self.position(x, y, m);
        let to = if words { self.word(under) } else { at..at };
        let change = if to.start < from.start {
            self.select(from.end, to.start)
        } else {
            self.select(from.start, to.end.max(from.end))
        };
        Some(change != Change::None)
    }

    /// The button went up, or something else took the mouse; false when the text was not held.
    pub fn release(&mut self) -> bool {
        self.grab.take().is_some()
    }

    /// The caret position nearest to `x` (and `y`, in a box), and the character under it.
    fn position(&self, x: f32, y: f32, m: &dyn Measure) -> (usize, usize) {
        if self.area.get() {
            return self.position_in_area(x, y, m);
        }
        let place = self.place.borrow();
        let Some((rect, font)) = &*place else { return (self.caret, self.caret) };
        let x = x - rect.x;
        let (first, len) = (self.floor(self.first.get()), self.text.len());
        let width = |range: Range<usize>| if range.is_empty() { 0.0 } else { m.text(&self.text[range], font).0 };
        if x < 0.0 {
            let at = self.snap(self.boundary(0, first, |at| width(at..first) <= -x));
            return (at, at);
        }
        let nearest = |at: usize| (width(first..at) + width(first..self.after(at))) / 2.0 > x;
        let at = self.boundary(first, len, nearest);
        let under = self.boundary(first, len, |at| width(first..self.after(at)) > x);
        (self.snap(at), self.snap(under))
    }

    /// The word, the other marks or the spaces around the character at `at`; at the end, around the last one.
    fn word(&self, at: usize) -> Range<usize> {
        let at = if at == self.text.len() { self.before(at) } else { at };
        let (before, after) = self.text.split_at(at);
        let Some(ch) = after.chars().next() else { return 0..0 };
        let same = |c: char| joins(c) || alike(c, ch) || (c.is_whitespace() && ch.is_whitespace());
        before.trim_end_matches(same).len()..self.text.len() - after.trim_start_matches(same).len()
    }

    /// The end of the `char` at `at`.
    fn after(&self, at: usize) -> usize {
        at + self.text[at..].chars().next().map_or(0, char::len_utf8)
    }

    /// The start of the whole character before `at`.
    fn before(&self, at: usize) -> usize {
        self.snap(at - self.text[..at].chars().next_back().map_or(0, char::len_utf8))
    }

    /// `at`, or the start of the whole character it is inside of.
    fn snap(&self, mut at: usize) -> usize {
        while let Some(previous) = self.text[..at].chars().next_back()
            && (previous == '\u{200d}' || self.text[at..].chars().next().is_some_and(joins))
        {
            at -= previous.len_utf8();
        }
        at
    }

    /// The last character boundary up to `at`.
    fn floor(&self, at: usize) -> usize {
        let mut at = at.min(self.text.len());
        while !self.text.is_char_boundary(at) {
            at -= 1;
        }
        at
    }

    /// Shows the text from its start again, as a field without the keyboard does.
    pub(crate) fn rewind(&self) {
        self.first.set(0);
        self.top.set(0);
        self.reveal.set(false);
    }

    fn select(&mut self, anchor: usize, caret: usize) -> Change {
        self.run = Run::None;
        self.goal = None;
        self.reveal.set(true);
        if (self.anchor, self.caret) == (anchor, caret) {
            return Change::None;
        }
        (self.anchor, self.caret) = (anchor, caret);
        Change::Moved
    }

    fn past(&self) -> Past {
        Past { text: self.text.clone(), caret: self.caret, anchor: self.anchor }
    }

    fn replace(&mut self, range: Range<usize>, with: &str, run: Run) {
        if run == Run::None || run != self.run {
            if self.undo.len() == MAX_UNDO {
                self.undo.remove(0);
            }
            self.undo.push(self.past());
        }
        self.run = run;
        self.redo.clear();
        self.caret = range.start + with.len();
        self.anchor = self.caret;
        self.text.replace_range(range, with);
        self.goal = None;
        self.reveal.set(true);
        self.hold_again();
    }

    /// After a change of the text with the mouse button held: selecting goes on from the caret.
    fn hold_again(&mut self) {
        if let Some(grab) = &mut self.grab {
            *grab = Grab { from: self.caret..self.caret, words: false };
        }
    }

    fn travel(&mut self, back: bool) -> Change {
        let from = if back { &mut self.undo } else { &mut self.redo };
        let Some(past) = from.pop() else { return Change::None };
        let now = self.past();
        if back { &mut self.redo } else { &mut self.undo }.push(now);
        self.run = Run::None;
        Past { text: self.text, caret: self.caret, anchor: self.anchor } = past;
        self.goal = None;
        self.reveal.set(true);
        self.hold_again();
        Change::Text
    }

    fn target(&self, to: To) -> usize {
        let (before, after) = self.text.split_at(self.caret);
        match to {
            To::Start => 0,
            To::End => self.text.len(),
            To::Left => self.before(self.caret),
            To::Right => {
                let mut previous = None;
                let same = |ch: &char| {
                    let joined = previous.is_none() || joins(*ch) || previous == Some('\u{200d}');
                    previous = Some(*ch);
                    joined
                };
                self.caret + after.chars().take_while(same).map(char::len_utf8).sum::<usize>()
            }
            // Over spaces, then a run of letters and digits, or of other marks.
            To::WordLeft => {
                let word = before.trim_end();
                let Some(last) = word.chars().next_back() else { return 0 };
                word.trim_end_matches(|ch| alike(ch, last)).len()
            }
            // Over the rest of the run, then spaces: to where the next word starts.
            To::WordRight => {
                let Some(next) = after.chars().next() else { return self.caret };
                self.text.len() - after.trim_start_matches(|ch| alike(ch, next)).trim_start().len()
            }
        }
    }

    /// The text (none while empty: a hint goes there), its selection and its caret (`caret` high) in `rect`, which
    /// shows the part around the caret when the whole does not fit.
    pub fn draw(
        &self,
        rect: RectF,
        caret: f32,
        font: &Font,
        colour: Rgba,
        theme: &Theme,
        m: &dyn Measure,
    ) -> Vec<DrawOp> {
        self.put(rect, font);
        let p = &theme.palette;
        let width = |range: Range<usize>| if range.is_empty() { 0.0 } else { m.text(&self.text[range], font).0 };
        let shown = self.shown((rect.w - CARET_ROOM).max(0.0), &width);
        let y = rect.y + (rect.h - caret) / 2.0;
        let mut ops = Vec::with_capacity(3);
        let selection = self.selection();
        let (from, to) = (selection.start.max(shown.start), selection.end.min(shown.end));
        if from < to {
            let (left, right) = (width(shown.start..from), width(shown.start..to));
            let rect = RectF::new(rect.x + left, y, right - left, caret);
            ops.push(DrawOp::Fill { rect, radius: 2.0, colour: p.accent.with_alpha(90) });
        }
        if !shown.is_empty() {
            let text = self.text[shown.clone()].to_string();
            ops.push(DrawOp::Text { rect, text, font: font.clone(), colour: p.text, centre: false });
        }
        let x = rect.x + width(shown.start..self.caret) + 1.0;
        ops.push(DrawOp::Fill { rect: RectF::new(x, y, 1.5, caret), radius: 0.75, colour });
        ops
    }

    /// Shows the part of the text that drawing it now would.
    pub(crate) fn settle(&self, m: &dyn Measure) {
        if let Some((rect, font)) = &*self.place.borrow() {
            let width = |range: Range<usize>| if range.is_empty() { 0.0 } else { m.text(&self.text[range], font).0 };
            self.shown((rect.w - CARET_ROOM).max(0.0), &width);
        }
    }

    /// The part of the text that fits `room` with the caret in it, moved as little as possible since last time.
    fn shown(&self, room: f32, width: &dyn Fn(Range<usize>) -> f32) -> Range<usize> {
        let len = self.text.len();
        let fits_before = |end: usize| self.boundary(0, end, |at| width(at..end) <= room);
        let mut first = self.floor(self.first.get().min(self.caret));
        if first > 0 {
            // No empty space at the right while there is more text at the left.
            first = first.min(fits_before(len));
        }
        if width(first..self.caret) > room {
            first = fits_before(self.caret);
        }
        self.first.set(first);
        let end = self.boundary(self.caret, len, |at| width(first..self.after(at)) > room);
        first..end
    }

    /// The first character boundary in `lo..hi` where `is` holds, else `hi`; `is` must hold from there on.
    fn boundary(&self, mut lo: usize, mut hi: usize, is: impl Fn(usize) -> bool) -> usize {
        while lo < hi {
            let mut mid = lo + (hi - lo) / 2;
            while !self.text.is_char_boundary(mid) {
                mid -= 1;
            }
            if is(mid) {
                hi = mid;
            } else {
                lo = mid + self.text[mid..].chars().next().map_or(1, char::len_utf8);
            }
        }
        hi
    }
}

/// Whether `ch` belongs to a word made of characters like `other`.
fn alike(ch: char, other: char) -> bool {
    !ch.is_whitespace() && !other.is_whitespace() && ch.is_alphanumeric() == other.is_alphanumeric()
}

/// `text` as one line: line breaks and tabs become spaces, other control characters go.
fn one_line(text: &str) -> String {
    let text = text.trim_matches(['\r', '\n']).replace("\r\n", "\n");
    let spaced = text.chars().map(|ch| if matches!(ch, '\r' | '\n' | '\t') { ' ' } else { ch });
    spaced.filter(|ch| !ch.is_control()).take(MAX_PASTE).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::tests::FixedMeasure;

    const CTRL: Modifiers = Modifiers { ctrl: true, shift: false, alt: false };
    const SHIFT: Modifiers = Modifiers { shift: true, ctrl: false, alt: false };
    const BOTH: Modifiers = Modifiers { shift: true, ctrl: true, alt: false };
    const NONE: Modifiers = Modifiers { shift: false, ctrl: false, alt: false };

    /// Presses the keys in order on `editor`, with `clipboard`.
    fn press(editor: &mut Editor, clipboard: &RefCell<String>, keys: &[(u16, Modifiers)]) -> Change {
        keys.iter().fold(Change::None, |_, &(vk, held)| editor.apply(key(vk, held).unwrap(), clipboard))
    }

    #[test]
    fn select_all_copy_cut_and_paste() {
        let clip = RefCell::new("kept".to_string());
        let mut e = Editor::from("hello world");
        assert_eq!(press(&mut e, &clip, &[(VK_C, CTRL)]), Change::None);
        assert_eq!(press(&mut e, &clip, &[(VK_X, CTRL)]), Change::None);
        assert_eq!(*clip.borrow(), "kept", "nothing selected leaves the clipboard alone");
        assert_eq!(press(&mut e, &clip, &[(VK_A, CTRL)]), Change::Moved);
        assert_eq!(e.selection(), 0..11);
        assert_eq!(press(&mut e, &clip, &[(VK_C, CTRL)]), Change::None);
        assert_eq!((clip.borrow().as_str(), e.as_str()), ("hello world", "hello world"));
        assert!(e.type_char('x'));
        assert_eq!(e, "x", "typing replaces the selection");
        press(&mut e, &clip, &[(VK_V, CTRL), (VK_LEFT, BOTH), (VK_X, CTRL)]);
        assert_eq!((clip.borrow().as_str(), e.as_str()), ("world", "xhello "));
        clip.replace("two\r\nlines\tand\u{7}\r\n".into());
        press(&mut e, &clip, &[(VK_A, CTRL), (VK_V, CTRL)]);
        assert_eq!(e, "two lines and");
        clip.replace(String::new());
        assert_eq!(press(&mut e, &clip, &[(VK_A, CTRL), (VK_V, CTRL)]), Change::None, "nothing to paste keeps all");
    }

    #[test]
    fn a_failed_copy_does_not_cut() {
        struct Busy;
        impl Clipboard for Busy {
            fn get(&self) -> Option<String> {
                None
            }
            fn set(&self, _: &str) -> bool {
                false
            }
        }
        let mut e = Editor::from("text");
        e.apply(Edit::SelectAll, &Busy);
        assert_eq!((e.apply(Edit::Cut, &Busy), e.apply(Edit::Paste, &Busy)), (Change::None, Change::None));
        assert_eq!(e, "text");
    }

    #[test]
    fn moves_and_erases_in_the_middle() {
        let clip = RefCell::default();
        let mut e = Editor::from("one two  three");
        press(&mut e, &clip, &[(VK_LEFT, CTRL), (VK_LEFT, CTRL)]);
        assert_eq!(e.selection(), 4..4);
        press(&mut e, &clip, &[(VK_RIGHT, CTRL)]);
        assert_eq!(e.selection(), 9..9, "over the spaces, to the next word");
        press(&mut e, &clip, &[(VK_BACK, CTRL)]);
        assert_eq!(e, "one three");
        e.type_char('X');
        press(&mut e, &clip, &[(VK_DELETE, NONE), (VK_HOME, NONE), (VK_DELETE, CTRL)]);
        assert_eq!(e, "Xhree");
        assert_eq!(press(&mut e, &clip, &[(VK_BACK, NONE)]), Change::None, "nothing before the caret");
        press(&mut e, &clip, &[(VK_RIGHT, SHIFT), (VK_RIGHT, SHIFT), (VK_LEFT, NONE)]);
        assert_eq!(e.selection(), 0..0, "an arrow leaves the selection at its end");
        press(&mut e, &clip, &[(VK_END, SHIFT), (VK_BACK, NONE)]);
        assert_eq!(e, "");
        assert_eq!(press(&mut e, &clip, &[(VK_A, CTRL)]), Change::None);
    }

    #[test]
    fn erases_words_as_ctrl_backspace_does() {
        for (text, left) in [
            ("12*7 + 3", "12*7 + "),
            ("12*7 +  ", "12*7 "),
            ("C:\\Users\\b", "C:\\Users\\"),
            ("héllo wörld", "héllo "),
            ("   ", ""),
        ] {
            let mut e = Editor::from(text);
            e.apply(Edit::Erase(To::WordLeft), &RefCell::default());
            assert_eq!(e, left, "{text:?}");
        }
    }

    #[test]
    fn steps_over_whole_characters() {
        // A family joined of three people, a letter with a combining accent, a thumb with a skin tone.
        for whole in ["👨\u{200d}👩\u{200d}👧", "e\u{301}", "👍\u{1f3fd}", "日"] {
            let mut e = Editor::from(format!("a{whole}b").as_str());
            let clip = RefCell::default();
            press(&mut e, &clip, &[(VK_LEFT, NONE), (VK_LEFT, NONE)]);
            assert_eq!(e.selection(), 1..1, "{whole}");
            press(&mut e, &clip, &[(VK_RIGHT, NONE)]);
            assert_eq!(e.selection().start, 1 + whole.len(), "{whole}");
            press(&mut e, &clip, &[(VK_BACK, NONE)]);
            assert_eq!(e, "ab");
        }
    }

    #[test]
    fn undo_goes_back_by_words_and_redo_forward() {
        let clip = RefCell::default();
        let mut e = Editor::default();
        "one two".chars().for_each(|ch| assert!(e.type_char(ch)));
        press(&mut e, &clip, &[(VK_A, CTRL), (VK_BACK, NONE)]);
        assert_eq!(e, "");
        press(&mut e, &clip, &[(VK_Z, CTRL)]);
        assert_eq!((e.as_str(), e.selection()), ("one two", 0..7));
        press(&mut e, &clip, &[(VK_Z, CTRL)]);
        assert_eq!(e, "one");
        press(&mut e, &clip, &[(VK_Z, CTRL)]);
        assert_eq!(press(&mut e, &clip, &[(VK_Z, CTRL)]), Change::None);
        press(&mut e, &clip, &[(VK_Y, CTRL), (VK_Z, BOTH)]);
        assert_eq!(e, "one two");
        press(&mut e, &clip, &[(VK_Z, CTRL)]);
        e.type_char('!');
        assert_eq!(press(&mut e, &clip, &[(VK_Y, CTRL)]), Change::None, "a new edit ends what could be redone");
    }

    #[test]
    fn keys_leave_altgr_and_lists_alone() {
        assert_eq!(key(VK_A, Modifiers { ctrl: true, alt: true, shift: false }), None);
        assert_eq!(key(VK_A, NONE), None);
        assert_eq!(key_above_list(VK_HOME, NONE), None);
        assert_eq!(key_above_list(VK_HOME, SHIFT), Some(Edit::Move { to: To::Start, select: true }));
        assert_eq!(key_above_list(VK_A, CTRL), Some(Edit::SelectAll));
    }

    const CLICK: Press = Press { clicks: 1, shift: false };
    const DOUBLE: Press = Press { clicks: 2, shift: false };

    /// `text` drawn from x 20 in a field ten characters of 5 wide, y 0 to 20.
    fn drawn(text: &str) -> Editor {
        let e = Editor::from(text);
        redraw(&e);
        e
    }

    fn redraw(e: &Editor) {
        let theme = Theme::default();
        let font = Font { family: String::new(), size: 10.0, bold: false };
        let rect = RectF::new(20.0, 0.0, 50.0 + CARET_ROOM, 20.0);
        e.draw(rect, 16.0, &font, theme.palette.text, &theme, &FixedMeasure);
    }

    #[test]
    fn a_click_puts_the_caret_at_the_nearest_gap() {
        let mut e = drawn("one two");
        for (x, at) in [(20.0, 0), (22.0, 0), (23.0, 1), (32.0, 2), (33.0, 3), (60.0, 7), (12.0, 0)] {
            assert!(e.press(x, 10.0, CLICK, &FixedMeasure));
            assert_eq!(e.selection(), at..at, "{x}");
            assert!(e.release());
        }
        assert!(!e.press(30.0, 25.0, CLICK, &FixedMeasure), "below the text");
        assert!(!e.press(5.0, 10.0, CLICK, &FixedMeasure), "too far beside it");
        assert_eq!((e.release(), e.drag(30.0, &FixedMeasure)), (false, None));
        assert!(!Editor::from("never drawn").press(20.0, 10.0, CLICK, &FixedMeasure));
        let mut empty = drawn("");
        assert!(empty.press(40.0, 10.0, DOUBLE, &FixedMeasure));
        assert_eq!((empty.selection(), empty.drag(0.0, &FixedMeasure)), (0..0, Some(false)));
    }

    #[test]
    fn dragging_selects_both_ways_and_typing_replaces_it() {
        let mut e = drawn("one two");
        e.press(35.0, 10.0, CLICK, &FixedMeasure);
        assert_eq!(e.drag(50.0, &FixedMeasure), Some(true));
        assert_eq!(e.selection(), 3..6);
        assert_eq!(e.drag(50.5, &FixedMeasure), Some(false), "nothing to draw again");
        e.drag(-100.0, &FixedMeasure);
        assert_eq!((e.selection(), e.caret), (0..3, 0));
        e.type_char('x');
        assert_eq!(e, "x two");
        e.drag(500.0, &FixedMeasure);
        assert_eq!(e.selection(), 1..5, "goes on from the caret");
        e.release();
        e.press(20.0, 10.0, Press { clicks: 1, shift: true }, &FixedMeasure);
        assert_eq!((e.selection(), e.caret), (0..1, 0), "Shift keeps the other end");
        e.apply(Edit::Undo, &RefCell::default());
        e.drag(500.0, &FixedMeasure);
        assert_eq!(e, "one two");
    }

    #[test]
    fn double_click_selects_words_and_a_third_click_all() {
        let mut e = drawn("one, twó  x");
        e.apply(Edit::Move { to: To::Start, select: false }, &RefCell::default());
        redraw(&e);
        // The right half of a word's last letter is still that word.
        for (x, word) in [(20.0, "one"), (34.0, "one"), (36.0, ","), (41.0, " "), (46.0, "twó"), (62.0, "  ")] {
            e.press(x, 10.0, DOUBLE, &FixedMeasure);
            assert_eq!(&e[e.selection()], word, "{x}");
        }
        e.press(46.0, 10.0, DOUBLE, &FixedMeasure);
        e.drag(22.0, &FixedMeasure);
        assert_eq!(&e[e.selection()], "one, twó", "whole words, the first one kept");
        e.drag(46.0, &FixedMeasure);
        assert_eq!(&e[e.selection()], "twó");
        e.press(46.0, 10.0, Press { clicks: 3, shift: false }, &FixedMeasure);
        e.drag(22.0, &FixedMeasure);
        assert_eq!(&e[e.selection()], "one, twó  x");
        let mut end = drawn("ab cd");
        end.press(60.0, 10.0, DOUBLE, &FixedMeasure);
        assert_eq!(&end[end.selection()], "cd", "past the end, the last word");
    }

    #[test]
    fn the_mouse_never_splits_a_character() {
        let family = "👨\u{200d}👩\u{200d}👧";
        let mut e = drawn(&format!("a{family}b"));
        for x in 20..=60 {
            e.press(x as f32, 10.0, CLICK, &FixedMeasure);
            assert!([0, 1, 1 + family.len(), e.len()].contains(&e.caret), "{x}: {}", e.caret);
        }
    }

    #[test]
    fn dragging_past_the_ends_goes_along_a_long_text() {
        // Shows "6789abcdef" of the sixteen.
        let mut e = drawn("0123456789abcdef");
        e.press(20.0, 10.0, CLICK, &FixedMeasure);
        assert_eq!(e.selection(), 6..6, "on what is shown, not on the text's start");
        e.drag(8.0, &FixedMeasure);
        assert_eq!(e.selection(), 4..6);
        redraw(&e);
        e.drag(8.0, &FixedMeasure);
        assert_eq!(e.selection(), 2..6, "and on from there");
        redraw(&e);
        e.drag(85.0, &FixedMeasure);
        assert_eq!(e.selection(), 6..15);
    }

    #[test]
    fn long_text_shows_the_part_around_the_caret() {
        let theme = Theme::default();
        // Each character is 5 wide: ten fit beside the caret's room.
        let font = Font { family: String::new(), size: 10.0, bold: false };
        let rect = RectF::new(20.0, 0.0, 50.0 + CARET_ROOM, 20.0);
        let look = |e: &Editor| {
            let ops = e.draw(rect, 16.0, &font, theme.palette.text, &theme, &FixedMeasure);
            let text =
                ops.iter().find_map(|op| if let DrawOp::Text { text, .. } = op { Some(text.clone()) } else { None });
            let caret = ops.last().unwrap().rect().x;
            assert!(ops.iter().all(|op| op.rect().x >= rect.x && op.rect().right() <= rect.right()), "{ops:?}");
            (text.unwrap_or_default(), caret - rect.x - 1.0)
        };
        let clip = RefCell::default();
        let mut e = Editor::from("0123456789日本語abc");
        assert_eq!(look(&e), ("6789日本語abc".into(), 50.0));
        press(&mut e, &clip, &[(VK_LEFT, NONE)]);
        assert_eq!(look(&e), ("6789日本語abc".into(), 45.0), "the caret moves, not the text");
        press(&mut e, &clip, &[(VK_HOME, SHIFT)]);
        assert_eq!(look(&e), ("0123456789".into(), 0.0));
        press(&mut e, &clip, &[(VK_END, NONE), (VK_A, CTRL)]);
        assert_eq!(look(&e), ("6789日本語abc".into(), 50.0));
        press(&mut e, &clip, &[(VK_BACK, NONE)]);
        assert_eq!(look(&e), (String::new(), 0.0));
    }
}
