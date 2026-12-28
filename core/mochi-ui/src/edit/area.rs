//! Text over many lines in a box (`Node::Area`): how it breaks into lines, what the keys that know about lines do, and
//! how the lines around the caret are drawn.

use std::borrow::Cow;
use std::collections::HashMap;

use super::*;

const VK_RETURN: u16 = 0x0D;
const VK_SPACE: u16 = 0x20;
const VK_PRIOR: u16 = 0x21;
const VK_NEXT: u16 = 0x22;
const VK_UP: u16 = 0x26;
const VK_DOWN: u16 = 0x28;

/// Between the box and its text, across and down, DIPs.
const PAD: (f32, f32) = (10.0, 8.0);
/// What a tab shows as.
const TAB: &str = "    ";
/// How much of a selected line break shows, DIPs.
const BREAK: f32 = 4.0;

/// Where the text goes in the box `rect`.
pub(crate) fn inside(rect: RectF) -> RectF {
    RectF::new(rect.x + PAD.0, rect.y + PAD.1, (rect.w - 2.0 * PAD.0).max(1.0), (rect.h - 2.0 * PAD.1).max(1.0))
}

/// `text` as it is drawn.
fn seen(text: &str) -> Cow<'_, str> {
    if text.contains('\t') { text.replace('\t', TAB).into() } else { text.into() }
}

fn width(text: &str, font: &Font, m: &dyn Measure) -> f32 {
    if text.is_empty() { 0.0 } else { m.text(&seen(text), font).0 }
}

fn line_height(font: &Font, m: &dyn Measure) -> f32 {
    m.text("Ag", font).1.max(1.0)
}

/// How many lines fit `height`.
fn rows(height: f32, line: f32) -> usize {
    ((height + 0.5) / line).floor().max(1.0) as usize
}

/// The lines of `text` in a box `room` wide, without the line breaks between them: broken between words, or inside one
/// that is wider than the box. There is always at least one.
fn lines(text: &str, room: f32, font: &Font, m: &dyn Measure) -> Vec<Range<usize>> {
    // Measures are whole DIPs, so one letter alone would come out too wide. Summing letters is quick enough to do for
    // the whole text at every key.
    let mut known: HashMap<char, f32> = HashMap::new();
    let mut of = |ch: char| {
        *known.entry(ch).or_insert_with(|| match ch {
            _ if joins(ch) => 0.0,
            '\t' => width(TAB, font, m),
            _ => m.text(&ch.to_string().repeat(16), font).0 / 16.0,
        })
    };
    let mut out = Vec::new();
    let mut start = 0;
    for paragraph in text.split('\n') {
        let end = start + paragraph.len();
        let (mut from, mut x) = (start, 0.0);
        // The last place to break at, and how wide the line is up to there.
        let mut gap: Option<(usize, f32)> = None;
        for (at, ch) in paragraph.char_indices() {
            let (at, wide) = (start + at, of(ch));
            if ch.is_whitespace() {
                // Spaces hang over the edge instead of starting a line.
                x += wide;
                gap = Some((at + ch.len_utf8(), x));
                continue;
            }
            let joined = joins(ch) || text[..at].ends_with('\u{200d}');
            if x + wide > room && at > from && !joined {
                let (to, taken) = gap.take().unwrap_or((at, x));
                out.push(from..to);
                (from, x) = (to, x - taken);
            }
            x += wide;
        }
        out.push(from..end);
        start = end + 1;
    }
    out
}

/// The line the caret is on; at a break between two, the second.
fn line_of(lines: &[Range<usize>], caret: usize) -> usize {
    lines.partition_point(|line| line.start <= caret).saturating_sub(1)
}

impl Editor {
    /// Says where the text of a box is, as `put` does for a field.
    pub(crate) fn put_area(&self, inside: RectF, font: &Font) {
        self.put(inside, font);
        self.area.set(true);
    }

    /// Where the text was last put, and its lines there.
    fn laid(&self, m: &dyn Measure) -> Option<(RectF, Font, Vec<Range<usize>>)> {
        let (rect, font) = self.place.borrow().clone()?;
        let lines = lines(&self.text, rect.w, &font, m);
        Some((rect, font, lines))
    }

    /// The last place on `line` the caret can be: where a long line goes on below, that is before its last character.
    fn last_on(&self, line: &Range<usize>) -> usize {
        let goes_on = line.end < self.text.len() && !self.text[line.end..].starts_with('\n');
        if goes_on { self.before(line.end) } else { line.end }
    }

    /// The caret position nearest to `x` on `line`, and the character under it.
    fn on_line(&self, line: &Range<usize>, x: f32, font: &Font, m: &dyn Measure) -> (usize, usize) {
        let to = |at: usize| width(&self.text[line.start..at], font, m);
        let end = self.last_on(line);
        let at = self.boundary(line.start, end, |at| (to(at) + to(self.after(at))) / 2.0 > x);
        let under = self.boundary(line.start, end, |at| to(self.after(at)) > x);
        (self.snap(at), self.snap(under))
    }

    /// As `position`, in a box.
    pub(super) fn position_in_area(&self, x: f32, y: f32, m: &dyn Measure) -> (usize, usize) {
        let Some((rect, font, lines)) = self.laid(m) else { return (self.caret, self.caret) };
        let row = ((y - rect.y) / line_height(&font, m)).floor() as isize;
        // Beside the box, one line at a time.
        let row = row.clamp(-1, rows(rect.h, line_height(&font, m)) as isize);
        let row = (self.top.get() as isize + row).clamp(0, lines.len() as isize - 1);
        self.on_line(&lines[row as usize], x - rect.x, &font, m)
    }

    /// The paragraph around `at`, with its line break.
    pub(super) fn paragraph(&self, at: usize) -> Range<usize> {
        let start = self.text[..at].rfind('\n').map_or(0, |at| at + 1);
        start..self.text[at..].find('\n').map_or(self.text.len(), |end| at + end + 1)
    }

    /// Moves the caret `by` lines, to where it was across before it came by shorter lines.
    fn step(&mut self, by: isize, select: bool, m: &dyn Measure) -> Change {
        let Some((_, font, lines)) = self.laid(m) else { return Change::None };
        let row = line_of(&lines, self.caret);
        let x = self.goal.unwrap_or_else(|| width(&self.text[lines[row].start..self.caret], &font, m));
        let to = match row.checked_add_signed(by) {
            None => 0,
            Some(row) => lines.get(row).map_or(self.text.len(), |line| self.on_line(line, x, &font, m).0),
        };
        let change = self.select(if select { self.anchor } else { to }, to);
        self.goal = Some(x);
        change
    }

    /// Puts `text` over the selection, as much of it as keeps the whole within `max` bytes.
    fn insert(&mut self, text: &str, max: usize) -> Change {
        let selection = self.selection();
        let mut room = max.saturating_sub(self.text.len() - selection.len()).min(text.len());
        while !text.is_char_boundary(room) {
            room -= 1;
        }
        if room == 0 {
            return Change::None;
        }
        self.replace(selection, &text[..room], Run::None);
        Change::Text
    }

    /// Whether `ch` typed now keeps the text within `max` bytes.
    pub(crate) fn has_room(&self, ch: char, max: usize) -> bool {
        self.text.len() - self.selection().len() + ch.len_utf8() <= max
    }

    /// What a key does in a box that takes `max` bytes; None when it is not for the text.
    pub(crate) fn key_in_area(
        &mut self,
        vk: u16,
        held: Modifiers,
        clipboard: &dyn Clipboard,
        max: usize,
        m: &dyn Measure,
    ) -> Option<Change> {
        let page = || {
            let place = self.place.borrow();
            let shown = place.as_ref().map_or(1, |(rect, font)| rows(rect.h, line_height(font, m)));
            (shown as isize - 1).max(1)
        };
        if !held.alt {
            match vk {
                VK_UP if !held.ctrl => return Some(self.step(-1, held.shift, m)),
                VK_DOWN if !held.ctrl => return Some(self.step(1, held.shift, m)),
                VK_PRIOR if !held.ctrl => return Some(self.step(-page(), held.shift, m)),
                VK_NEXT if !held.ctrl => return Some(self.step(page(), held.shift, m)),
                VK_HOME | VK_END if !held.ctrl => {
                    let (.., lines) = self.laid(m)?;
                    let line = &lines[line_of(&lines, self.caret)];
                    let to = if vk == VK_HOME { line.start } else { self.last_on(line) };
                    return Some(self.select(if held.shift { self.anchor } else { to }, to));
                }
                VK_RETURN if !held.ctrl => return Some(self.insert("\n", max)),
                // Arrives as a character too.
                VK_SPACE => return Some(Change::None),
                _ => {}
            }
        }
        let edit = key(vk, held)?;
        if edit == Edit::Paste {
            let text = clipboard.get().unwrap_or_default().replace("\r\n", "\n").replace('\r', "\n");
            let text: String = text.chars().filter(|ch| !ch.is_control() || matches!(ch, '\n' | '\t')).collect();
            return Some(self.insert(&text, max));
        }
        Some(self.apply(edit, clipboard))
    }

    /// Moves the lines on show by `by` without the caret; false when they were at that end, or all fit.
    pub(crate) fn scroll(&self, by: isize, m: &dyn Measure) -> bool {
        let Some((rect, font, lines)) = self.laid(m) else { return false };
        let last = lines.len().saturating_sub(rows(rect.h, line_height(&font, m)));
        let top = self.top.get().min(last);
        let next = top.saturating_add_signed(by).min(last);
        self.top.set(next);
        self.reveal.set(false);
        next != top
    }

    /// The lines on show in `inside`, with the selection and the caret when it has the keyboard, and how far down they
    /// are when there are more. The first op is the first line, even when that is empty.
    pub(crate) fn draw_area(
        &self,
        inside: RectF,
        font: &Font,
        theme: &Theme,
        active: bool,
        m: &dyn Measure,
    ) -> Vec<DrawOp> {
        self.put_area(inside, font);
        let p = &theme.palette;
        let high = line_height(font, m);
        let (lines, fit) = (lines(&self.text, inside.w, font, m), rows(inside.h, high));
        let mut top = self.top.get();
        if active && self.reveal.take() {
            let row = line_of(&lines, self.caret);
            top = top.clamp((row + 1).saturating_sub(fit), row);
        }
        top = top.min(lines.len().saturating_sub(fit));
        self.top.set(top);

        let selection = self.selection();
        let (mut words, mut marks) = (Vec::new(), Vec::new());
        for (row, line) in lines.iter().enumerate().skip(top).take(fit) {
            let y = inside.y + (row - top) as f32 * high;
            let to = |at: usize| width(&self.text[line.start..at], font, m);
            // Measured widths are not quite the sum of the letters', so there is some room to spare.
            let rect = RectF::new(inside.x, y, inside.w + PAD.0, high);
            let text = seen(&self.text[line.clone()]).into_owned();
            words.push(DrawOp::Text { rect, text, font: font.clone(), colour: p.text, centre: false });
            if !active {
                continue;
            }
            let (from, end) = (selection.start.max(line.start), selection.end.min(line.end));
            let broken = selection.contains(&line.end) && self.text[line.end..].starts_with('\n');
            if from < end || (broken && from <= line.end) {
                let left = to(from);
                let right = to(end.max(from)) + if broken { BREAK } else { 0.0 };
                let rect = RectF::new(inside.x + left, y, (right - left).min(inside.w + PAD.0 - left), high);
                marks.push(DrawOp::Fill { rect, radius: 2.0, colour: p.accent.with_alpha(90) });
            }
            if row == line_of(&lines, self.caret) {
                let x = inside.x + to(self.caret).min(inside.w + PAD.0 / 2.0);
                marks.push(DrawOp::Fill { rect: RectF::new(x, y, 1.5, high), radius: 0.75, colour: p.text });
            }
        }
        if lines.len() > fit {
            let thumb = (inside.h * fit as f32 / lines.len() as f32).max(16.0).min(inside.h);
            let y = inside.y + (inside.h - thumb) * top as f32 / (lines.len() - fit) as f32;
            let rect = RectF::new(inside.right() + PAD.0 - 5.0, y, 3.0, thumb);
            marks.push(DrawOp::Fill { rect, radius: 1.5, colour: p.text_muted.with_alpha(160) });
        }
        words.extend(marks);
        words
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::tests::FixedMeasure;

    const NONE: Modifiers = Modifiers { shift: false, ctrl: false, alt: false };
    const SHIFT: Modifiers = Modifiers { shift: true, ..NONE };
    const CTRL: Modifiers = Modifiers { ctrl: true, ..NONE };

    /// Letters are 5 wide and lines 13 high.
    fn font() -> Font {
        Font { family: String::new(), size: 10.0, bold: false }
    }

    fn broken(text: &str) -> Vec<&str> {
        lines(text, 50.0, &font(), &FixedMeasure).into_iter().map(|line| &text[line]).collect()
    }

    /// Ten letters wide and three lines high, at 20, 10.
    fn boxed(text: &str) -> Editor {
        let e = Editor::from(text);
        draw(&e);
        e
    }

    fn draw(e: &Editor) -> Vec<DrawOp> {
        e.draw_area(RectF::new(20.0, 10.0, 50.0, 39.0), &font(), &Theme::default(), true, &FixedMeasure)
    }

    fn shown(e: &Editor) -> Vec<String> {
        let text = |op| if let DrawOp::Text { text, .. } = op { Some(text) } else { None };
        draw(e).into_iter().filter_map(text).collect()
    }

    fn press(e: &mut Editor, vk: u16, held: Modifiers) -> Option<Change> {
        e.key_in_area(vk, held, &RefCell::new("a\r\nb\u{7}\tc".to_string()), 1000, &FixedMeasure)
    }

    #[test]
    fn lines_break_between_words_and_at_line_breaks() {
        assert_eq!(broken(""), [""]);
        assert_eq!(broken("one two three\n\nfour\n"), ["one two ", "three", "", "four", ""]);
        assert_eq!(broken("0123456789 x"), ["0123456789 ", "x"], "a space hangs over the edge");
        assert_eq!(broken("0123456789abc de"), ["0123456789", "abc de"], "a long word breaks anywhere");
        assert_eq!(broken("żółw żaba żuk"), ["żółw żaba ", "żuk"]);
        assert_eq!(broken("\tab cdef"), ["\tab ", "cdef"], "a tab is four wide");
        assert_eq!(broken("012345678e\u{301}x"), ["012345678e\u{301}", "x"], "an accent stays with its letter");
    }

    #[test]
    fn arrows_keep_their_place_across_short_lines() {
        let mut e = boxed("abcdef\nxy\nabcdef");
        press(&mut e, VK_UP, NONE);
        assert_eq!(e.caret, 9, "the end of the short line");
        press(&mut e, VK_UP, NONE);
        assert_eq!(e.caret, 6);
        press(&mut e, VK_LEFT, NONE);
        press(&mut e, VK_DOWN, SHIFT);
        assert_eq!(e.selection(), 5..9);
        press(&mut e, VK_DOWN, NONE);
        assert_eq!(e.caret, 15);
        press(&mut e, VK_DOWN, NONE);
        assert_eq!(e.caret, 16, "below the last line is its end");
        press(&mut e, VK_HOME, CTRL);
        assert_eq!((e.caret, press(&mut e, VK_UP, NONE)), (0, Some(Change::None)));
    }

    #[test]
    fn home_and_end_stay_on_the_line_shown() {
        let mut e = boxed("one two three\nfour");
        press(&mut e, VK_HOME, CTRL);
        press(&mut e, VK_END, NONE);
        assert_eq!(e.caret, 7, "before the space that hangs at the break");
        press(&mut e, VK_DOWN, NONE);
        press(&mut e, VK_END, NONE);
        assert_eq!(e.caret, 13);
        press(&mut e, VK_HOME, SHIFT);
        assert_eq!(e.selection(), 8..13);
        press(&mut e, VK_END, CTRL);
        assert_eq!(e.caret, 18);
    }

    #[test]
    fn enter_and_paste_keep_line_breaks_within_the_limit() {
        let mut e = boxed("x");
        assert_eq!(press(&mut e, VK_RETURN, NONE), Some(Change::Text));
        assert_eq!(press(&mut e, VK_V, CTRL), Some(Change::Text));
        assert_eq!(e, "x\na\nb\tc");
        press(&mut e, VK_Z, CTRL);
        press(&mut e, VK_Z, CTRL);
        assert_eq!(e, "x");
        let clip = RefCell::new("żżż".to_string());
        assert_eq!(e.key_in_area(VK_V, CTRL, &clip, 4, &FixedMeasure), Some(Change::Text));
        assert_eq!(e, "xż", "no half characters");
        assert_eq!(e.key_in_area(VK_RETURN, NONE, &clip, 3, &FixedMeasure), Some(Change::None), "full");
        assert!(!e.has_room('a', 3) && e.has_room('a', 4));
        assert_eq!(press(&mut e, 0x1B, NONE), None, "Escape is for the surface");
        assert_eq!(press(&mut e, 0x09, NONE), None, "and Tab");
    }

    #[test]
    fn the_caret_stays_in_sight_and_the_wheel_leaves_it() {
        let mut e = boxed("1\n2\n3\n4\n5");
        assert_eq!(shown(&e), ["1", "2", "3"], "from the start until something is done");
        e.type_char('!');
        assert_eq!(shown(&e), ["3", "4", "5!"]);
        assert!(e.scroll(-1, &FixedMeasure));
        assert_eq!(shown(&e), ["2", "3", "4"]);
        assert!(e.scroll(-9, &FixedMeasure) && !e.scroll(-1, &FixedMeasure));
        press(&mut e, VK_UP, NONE);
        assert_eq!(shown(&e), ["2", "3", "4"], "moved no more than it takes");
        press(&mut e, VK_A, CTRL);
        press(&mut e, VK_DELETE, NONE);
        assert_eq!(shown(&e), [""]);
    }

    #[test]
    fn the_mouse_reaches_every_line() {
        let click = |clicks| Press { clicks, shift: false };
        let mut e = boxed("one two three\nfour\n5\n6");
        for (x, y, at) in [(20.0, 12.0, 0), (36.0, 12.0, 3), (75.0, 12.0, 7), (27.0, 25.0, 9), (75.0, 40.0, 18)] {
            assert!(e.press(x, y, click(1), &FixedMeasure), "{x} {y}");
            assert_eq!(e.caret, at, "{x} {y}");
        }
        e.press(20.0, 12.0, click(1), &FixedMeasure);
        e.drag_to(24.0, 60.0, &FixedMeasure);
        assert_eq!(e.selection(), 0..20, "one line further below the box");
        assert_eq!(shown(&e), ["three", "four", "5"]);
        e.release();
        e.press(20.0, 25.0, click(3), &FixedMeasure);
        assert_eq!(&e[e.selection()], "four\n");
        e.press(20.0, 25.0, click(2), &FixedMeasure);
        assert_eq!(&e[e.selection()], "four");
    }

    #[test]
    fn everything_drawn_stays_in_the_box() {
        let mut e = boxed("some words that wrap\n\nand\tothers 0123456789012345\nlast");
        press(&mut e, VK_A, CTRL);
        for _ in 0..8 {
            for op in draw(&e) {
                let r = op.rect();
                assert!(r.x >= 20.0 && r.y >= 10.0 && r.right() <= 70.0 + PAD.0 && r.bottom() <= 49.5, "{op:?}");
            }
            e.scroll(1, &FixedMeasure);
        }
    }
}
