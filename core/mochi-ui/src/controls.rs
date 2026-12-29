//! Hover, keyboard focus, activation and typing for the controls of an open look, shared by popovers and the Blob.

use mochi_core::command::{Action, Invocation};
use mochi_glaze::Theme;

use crate::aloud::is_switch;
use crate::edit::{self, Change, Clipboard, Edit, Editor, Modifiers, Press, area};
use crate::layout::BUTTON_PAD;
use crate::{DrawOp, Hit, HitTarget, Laid, Measure, RectF};

/// How far a slider moves per arrow key.
pub const SLIDER_STEP: f32 = 0.05;

/// `m:ss` for songs, or `h:mm:ss` for longer recordings.
pub fn clock(ms: u64) -> String {
    let seconds = ms / 1000;
    if seconds < 3600 {
        format!("{}:{:02}", seconds / 60, seconds % 60)
    } else {
        format!("{}:{:02}:{:02}", seconds / 3600, seconds / 60 % 60, seconds % 60)
    }
}

fn fraction(track: RectF, x: f32) -> f32 {
    ((x - track.x) / track.w.max(1.0)).clamp(0.0, 1.0)
}

/// Pointer capture owns one slider until release. Keep the preview separate from incoming service values.
pub struct SliderDrag {
    index: usize,
    x: f32,
}

impl SliderDrag {
    pub fn begin(laid: &Laid, index: usize, x: f32) -> Option<Self> {
        matches!(laid.hits.get(index)?.target, HitTarget::Slider { .. }).then_some(Self { index, x })
    }

    pub fn move_to(&mut self, x: f32) -> bool {
        std::mem::replace(&mut self.x, x) != x
    }

    /// Relayout can move rows or replace the current track. Never commit to a different control.
    pub fn remap(&mut self, old: &Laid, new: &Laid) -> bool {
        let Some(index) = remap_focus(old, new, Some(self.index)) else { return false };
        if let (HitTarget::Slider { duration_ms: a, .. }, HitTarget::Slider { duration_ms: b, .. }) =
            (&old.hits[self.index].target, &new.hits[index].target)
            && a != b
        {
            return false;
        }
        self.index = index;
        true
    }

    /// The media Bit takes over the preview on release; don't paint the old timeline in between.
    pub fn is_timeline(&self, laid: &Laid) -> bool {
        matches!(laid.hits[self.index].target, HitTarget::Slider { duration_ms: Some(_), .. })
    }

    pub fn finish(self, laid: &Laid, x: f32) -> Option<Action> {
        action(&laid.hits[self.index], Some(x), 0.0)
    }

    /// Replace the slider in the translated paint list, leaving hit testing and the underlying values intact.
    pub fn preview(&self, laid: &Laid, ops: &mut [DrawOp], offset: (f32, f32), theme: &Theme) {
        let hit = &laid.hits[self.index];
        let HitTarget::Slider { track, duration_ms, .. } = hit.target else { return };
        let value = fraction(track, self.x);
        let thumb = track.x - hit.rect.x;
        let track = track.offset(offset.0, offset.1);
        let Some(start) = ops.iter().position(|op| matches!(op, DrawOp::Fill { rect, .. } if *rect == track)) else {
            return;
        };
        // The filled part has the slider's accent, which may be its own (`Node::Accented`).
        let Some(&DrawOp::Fill { colour, .. }) = ops.get(start + 1) else { return };
        let slider = crate::layout::slider_ops(track, thumb, value, &theme.palette.with_accent(colour));
        let (paint, following) = ops[start..].split_at_mut(slider.len());
        paint.clone_from_slice(&slider);
        if let Some(DrawOp::Text { text, rect, centre, .. }) =
            following.iter_mut().find(|op| matches!(op, DrawOp::Text { .. }))
        {
            if let Some(ms) = duration_ms {
                *text = clock((ms as f64 * f64::from(value)).round() as u64);
                rect.w = rect.w.max(80.0);
            } else {
                *text = format!("{}%", (value * 100.0).round());
                rect.x -= (40.0 - rect.w) / 2.0;
                rect.w = 40.0;
                *centre = true;
            }
        }
    }
}

/// The focus index after moving `step` places among `count` items, wrapping around.
pub fn step_focus(current: Option<usize>, step: i32, count: usize) -> Option<usize> {
    if count == 0 {
        return None;
    }
    let count = count as i32;
    let next = match current {
        Some(i) => (i as i32 + step).rem_euclid(count),
        None if step < 0 => count - 1,
        None => 0,
    };
    Some(next as usize)
}

/// Follow a control through a redraw, never transferring focus to an unrelated action in a reused row.
pub fn remap_focus(old: &Laid, new: &Laid, focus: Option<usize>) -> Option<usize> {
    let index = focus?;
    let target = &old.hits.get(index)?.target;
    let same = |hit: &Hit| match (target, &hit.target) {
        (HitTarget::Action(a), HitTarget::Action(b)) => a == b,
        (HitTarget::Input { on_change: a, .. }, HitTarget::Input { on_change: b, .. }) => a == b,
        (HitTarget::Slider { command: a, .. }, HitTarget::Slider { command: b, .. }) => a == b,
        (HitTarget::Item { key: a }, HitTarget::Item { key: b }) => a == b,
        (HitTarget::Submit, HitTarget::Submit) => old.hits[index].label == hit.label,
        _ => false,
    };
    if new.hits.get(index).is_some_and(same) {
        return Some(index);
    }
    // A switch that was pressed now goes the other way.
    let turned = |hit: &Hit| match (target, &hit.target) {
        (HitTarget::Action(Action::Command(a)), HitTarget::Action(Action::Command(b))) => {
            let switch = |i: &Invocation| i.arg.as_deref().is_some_and(is_switch);
            a.name == b.name && switch(a) && switch(b)
        }
        _ => false,
    };
    new.hits.iter().position(same).or_else(|| new.hits.get(index).is_some_and(turned).then_some(index))
}

/// `laid` drawn at (`dx`, `dy`), with a fill under the hovered or focused button's content and a ring around the
/// focused control. `row` is the row with quiet buttons under the pointer (`Laid::row_at`); those of other rows are
/// left out, unless the focus is there.
pub fn draw(
    laid: &Laid,
    hover: Option<usize>,
    row: Option<RectF>,
    focus: Option<usize>,
    (dx, dy): (f32, f32),
    radius: f32,
    theme: &Theme,
) -> Vec<DrawOp> {
    let palette = &theme.palette;
    let mut ops = Vec::with_capacity(laid.ops.len() + 4);
    ops.extend(laid.ops.iter().cloned().map(|op| op.offset(dx, dy)));
    if !theme.touch {
        settle_quiet(laid, row, focus, (dx, dy), &mut ops);
    }
    let hovered = hover.and_then(|i| laid.hits.get(i));
    for hit in [hovered, focus.filter(|&i| Some(i) != hover).and_then(|i| laid.hits.get(i))].into_iter().flatten() {
        if matches!(hit.target, HitTarget::Action(_) | HitTarget::Item { .. } | HitTarget::Submit) {
            let rect = hit.rect.offset(dx, dy);
            // Under everything, or it would hide what is on the button; but over a fill that would hide it.
            // A button with an accent of its own (`Node::Accented`) is filled exactly.
            let filled = ops.iter().enumerate().rev().find_map(|(i, op)| match op {
                DrawOp::Fill { rect: fill, colour, .. }
                    if (*fill == rect && colour.a == 255)
                        || (*colour == palette.accent
                            && fill.x <= rect.x
                            && fill.y <= rect.y
                            && fill.right() >= rect.right()
                            && fill.bottom() >= rect.bottom()) =>
                {
                    Some((i + 1, palette.with_accent(*colour).on_accent.with_alpha(34)))
                }
                _ => None,
            });
            let (at, colour) = filled.unwrap_or((0, palette.raised));
            ops.insert(at, DrawOp::Fill { rect, radius, colour });
        }
    }
    // With borders, the hovered button's edge shows as well.
    if let Some(hit) = hovered
        && hover != focus
        && !matches!(hit.target, HitTarget::Slider { .. })
    {
        ops.extend(DrawOp::border(hit.rect.offset(dx, dy), radius, theme));
    }
    if let Some(hit) = focus.and_then(|f| laid.hits.get(f)) {
        let rect = hit.rect.offset(dx, dy);
        ops.push(DrawOp::Stroke { rect: rect.inset(-1.0), radius, colour: palette.focus, width: 2.0 });
    }
    ops
}

/// Makes the quiet buttons of rows without the pointer or the focus invisible, except those that are on, and in the
/// other rows the text that shows in their place. Nothing is taken out of `ops`, whose order others count on.
fn settle_quiet(laid: &Laid, row: Option<RectF>, focus: Option<usize>, (dx, dy): (f32, f32), ops: &mut [DrawOp]) {
    let inside = |outer: RectF, r: RectF| {
        r.x >= outer.x - 0.5
            && r.y >= outer.y - 0.5
            && r.right() <= outer.right() + 0.5
            && r.bottom() <= outer.bottom() + 0.5
    };
    let focused = focus.and_then(|i| laid.hits.get(i)).map(|hit| hit.rect);
    let mut last = None;
    for quiet in laid.hits.iter().filter_map(|hit| hit.quiet) {
        // The buttons of a row follow each other.
        if last.replace(quiet) == Some(quiet) {
            continue;
        }
        let placed = quiet.offset(dx, dy);
        let is_rest = |op: &DrawOp| matches!(op, DrawOp::Text { rect, .. } if placed.is_rest(*rect));
        if row == Some(quiet.row) || focused.is_some_and(|rect| inside(quiet.row, rect)) {
            for op in ops.iter_mut().filter(|op| is_rest(op)) {
                if let DrawOp::Text { colour, .. } = op {
                    colour.a = 0;
                }
            }
            continue;
        }
        let on: Vec<RectF> = laid
            .hits
            .iter()
            .filter(|hit| hit.quiet == Some(quiet) && hit.on == Some(true))
            .map(|hit| hit.rect.offset(dx, dy))
            .collect();
        for op in ops.iter_mut() {
            let rect = op.rect();
            if !inside(placed.buttons, rect) || is_rest(op) || on.iter().any(|on| inside(*on, rect)) {
                continue;
            }
            if let DrawOp::Text { colour, .. }
            | DrawOp::Fill { colour, .. }
            | DrawOp::Stroke { colour, .. }
            | DrawOp::Mark { colour, .. } = op
            {
                colour.a = 0;
            }
        }
    }
}

/// What clicking or pressing Enter on a control does: a button's action, or a slider's command with the value
/// under `at_x` (DIPs in the laid-out element) or, from the keyboard, its value moved by `step`. A text field does
/// nothing (clicking it gives it focus; see `submit` for Enter), and neither does an item (its surface asks the
/// item's Bit; see `item_key`) or a field's button (see `enter`).
pub fn action(hit: &Hit, at_x: Option<f32>, step: f32) -> Option<Action> {
    match &hit.target {
        HitTarget::Action(action) => Some(action.clone()),
        HitTarget::Slider { track, command, value, .. } => {
            let value = match at_x {
                Some(x) => fraction(*track, x),
                None => value + step,
            };
            // A command may carry an argument of its own (an app's id); the value comes last.
            Some(Action::Command(Invocation::parse(&format!("{command} {:.3}", value.clamp(0.0, 1.0)))))
        }
        HitTarget::Input { .. } | HitTarget::Item { .. } | HitTarget::Submit => None,
    }
}

/// The key of an item (`Node::Item`) hit, for its Bit's `item_*` methods.
pub fn item_key(hit: &Hit) -> Option<&str> {
    match &hit.target {
        HitTarget::Item { key } => Some(key),
        _ => None,
    }
}

const VK_RETURN: u16 = 0x0D;
const VK_ESCAPE: u16 = 0x1B;
const VK_SPACE: u16 = 0x20;

/// The text field being edited. The Bit or app owns the text; this adds the caret, the selection and undo, and starts
/// afresh when another field has focus or the owner put other text in it. A change is written into the laid-out field
/// at once, so keys arriving before the owner's new look are not lost.
#[derive(Default)]
pub struct Field {
    on_change: String,
    editor: Editor,
    /// The mouse button went down on the field and is still down.
    held: bool,
}

/// The text drawn in the field at `rect`: its value, or its placeholder.
fn words(ops: &[DrawOp], rect: RectF) -> Option<usize> {
    ops.iter().position(|op| match op {
        DrawOp::Text { rect: r, .. } => {
            (r.x - rect.x - BUTTON_PAD.min(rect.w / 2.0)).abs() < 0.5 && (r.y - rect.y).abs() < 0.5
        }
        _ => false,
    })
}

impl Field {
    fn is(&self, hit: &Hit) -> bool {
        matches!(&hit.target, HitTarget::Input { value, on_change, .. }
            if *on_change == self.on_change && *value == self.editor.as_str())
    }

    fn follow(&mut self, hit: &Hit) {
        if let HitTarget::Input { value, on_change, .. } = &hit.target
            && !self.is(hit)
        {
            *self = Self { on_change: on_change.clone(), editor: value.as_str().into(), held: self.held };
        }
    }

    /// The left button went down at `at` (DIPs in the laid-out element) on control `index`. A text field takes focus,
    /// puts its caret there and follows the mouse until `release`: the surface captures the mouse and draws again.
    /// False when that is no text field.
    pub fn press(
        &mut self,
        laid: &Laid,
        focus: &mut Option<usize>,
        index: Option<usize>,
        at: (f32, f32),
        press: Press,
        measure: &dyn Measure,
    ) -> bool {
        let Some((index, hit)) = index.and_then(|i| Some((i, laid.hits.get(i).filter(|hit| is_input(hit))?))) else {
            return false;
        };
        self.follow(hit);
        let focused = focus.replace(index) == Some(index);
        self.put(laid, hit);
        if focused {
            // What `draw` last showed, which this may not know yet.
            self.editor.settle(measure);
        } else {
            self.editor.rewind();
        }
        self.editor.take_hold(at, Press { shift: press.shift && focused, ..press }, measure);
        self.held = true;
        true
    }

    /// The pointer moved to `at` with the button held on the field: whether to draw again; None when it is not held.
    pub fn drag(&mut self, laid: &Laid, focus: Option<usize>, at: (f32, f32), measure: &dyn Measure) -> Option<bool> {
        if !self.held {
            return None;
        }
        // The field may be gone, or have other text by now.
        let Some(hit) = focus.and_then(|i| laid.hits.get(i)).filter(|hit| self.is(hit)) else { return Some(false) };
        self.put(laid, hit);
        Some(self.editor.drag_to(at.0, at.1, measure).unwrap_or(false))
    }

    /// The wheel turned by `lines` (down when positive) over control `index`: moves the text of a field of many lines,
    /// which takes focus. False when it is none or has nothing more that way, and the surface scrolls.
    pub fn wheel(
        &mut self,
        laid: &Laid,
        focus: &mut Option<usize>,
        index: Option<usize>,
        lines: isize,
        measure: &dyn Measure,
    ) -> bool {
        let Some((index, hit)) = index.and_then(|i| Some((i, laid.hits.get(i)?))) else { return false };
        if !matches!(hit.target, HitTarget::Input { area: Some(_), .. }) {
            return false;
        }
        self.follow(hit);
        if *focus != Some(index) {
            self.editor.rewind();
        }
        self.put(laid, hit);
        let moved = self.editor.scroll(lines, measure);
        if moved {
            *focus = Some(index);
        }
        moved
    }

    /// The button went up, or something else took the mouse; false when the field was not held.
    pub fn release(&mut self) -> bool {
        self.editor.release();
        std::mem::take(&mut self.held)
    }

    pub fn is_held(&self) -> bool {
        self.held
    }

    /// Tells the editor where `laid` has the field `hit`.
    fn put(&self, laid: &Laid, hit: &Hit) {
        if matches!(hit.target, HitTarget::Input { area: Some(_), .. }) {
            if let Some(DrawOp::Text { font, .. }) = in_box(&laid.ops, hit.rect).next().map(|at| &laid.ops[at]) {
                self.editor.put_area(area::inside(hit.rect), font);
            }
        } else if let Some(DrawOp::Text { rect, font, .. }) = words(&laid.ops, hit.rect).map(|at| &laid.ops[at]) {
            self.editor.put(*rect, font);
        }
    }

    /// The command that gives the field's owner the new text.
    fn changed(&self, hit: &mut Hit) -> Action {
        if let HitTarget::Input { value, .. } = &mut hit.target {
            self.editor.as_str().clone_into(value);
        }
        typed(&self.on_change, &self.editor)
    }

    /// Types `ch` into text field `index`. Control characters type nothing.
    pub fn type_char(&mut self, laid: &mut Laid, index: usize, ch: char) -> Option<Action> {
        let hit = laid.hits.get_mut(index).filter(|hit| is_input(hit))?;
        self.follow(hit);
        if matches!(hit.target, HitTarget::Input { area: Some(max), .. } if !self.editor.has_room(ch, max)) {
            return None;
        }
        self.editor.type_char(ch).then(|| self.changed(hit))
    }

    /// What a key does in the focused text field: the actions to run when the field takes the key (with none, the
    /// surface only draws again), or None when the key is for the surface: Escape in an empty field closes it, Up,
    /// Down and Tab move focus. Pasting goes to the first field when none has focus, as typing does.
    pub fn key(
        &mut self,
        laid: &mut Laid,
        focus: &mut Option<usize>,
        vk: u16,
        modifiers: Modifiers,
        clipboard: &dyn Clipboard,
        measure: &dyn Measure,
    ) -> Option<Vec<Action>> {
        let edit = edit::key(vk, modifiers);
        let focused = focus.filter(|&i| laid.hits.get(i).is_some_and(is_input));
        let index = match focused {
            None if edit == Some(Edit::Paste) => first_input(laid)?,
            focused => focused?,
        };
        *focus = Some(index);
        self.follow(&laid.hits[index]);
        if let HitTarget::Input { area: Some(max), .. } = laid.hits[index].target {
            self.put(laid, &laid.hits[index]);
            let change = self.editor.key_in_area(vk, modifiers, clipboard, max, measure)?;
            let text = change == Change::Text;
            return Some(if text { vec![self.changed(&mut laid.hits[index])] } else { Vec::new() });
        }
        let hit = &mut laid.hits[index];
        let text = match (edit, vk) {
            // Nothing to move in: the arrows go on to the next control.
            (Some(Edit::Move { .. }), _) if self.editor.is_empty() => return None,
            (Some(edit), _) => {
                let change = self.editor.apply(edit, clipboard);
                if change == Change::None && matches!(edit, Edit::Undo | Edit::Redo) {
                    return None;
                }
                change == Change::Text
            }
            (None, VK_RETURN) => return Some(submit(hit)),
            // Space arrives as a character too.
            (None, VK_SPACE) => false,
            (None, VK_ESCAPE) if self.editor.set("") => true,
            (None, _) => return None,
        };
        Some(if text { vec![self.changed(hit)] } else { Vec::new() })
    }

    /// Puts the caret, the selection and the part of the text around them into `ops`, `laid` as `draw` drew it at
    /// `offset`, when a text field has focus.
    pub fn draw(
        &self,
        laid: &Laid,
        focus: Option<usize>,
        ops: &mut Vec<DrawOp>,
        (dx, dy): (f32, f32),
        theme: &Theme,
        measure: &dyn Measure,
    ) {
        let Some(hit) = focus.and_then(|i| laid.hits.get(i)) else { return };
        let HitTarget::Input { value, area, .. } = &hit.target else { return };
        let rect = hit.rect.offset(dx, dy);
        if area.is_some() {
            return self.draw_area(hit, value, ops, rect, theme, measure);
        }
        let Some(at) = words(ops, rect) else { return };
        let DrawOp::Text { rect: inner, font, .. } = &ops[at] else { return };
        let fresh;
        let editor = if self.is(hit) {
            &self.editor
        } else {
            fresh = Editor::from(value.as_str());
            &fresh
        };
        let caret = (rect.h - 10.0).max(1.0);
        let edited = editor.draw(*inner, caret, font, theme.palette.text, theme, measure);
        // The placeholder of an empty field stays.
        let replaced = at..at + usize::from(!value.is_empty());
        ops.splice(replaced, edited);
    }

    /// Puts the lines around the caret of the box `hit`, drawn at `rect`, in place of its first ones.
    fn draw_area(
        &self,
        hit: &Hit,
        value: &str,
        ops: &mut Vec<DrawOp>,
        rect: RectF,
        theme: &Theme,
        measure: &dyn Measure,
    ) {
        let written: Vec<usize> = in_box(ops, rect).collect();
        let Some(&at) = written.first() else { return };
        let DrawOp::Text { font, .. } = &ops[at] else { return };
        let fresh;
        let editor = if self.is(hit) {
            &self.editor
        } else {
            fresh = Editor::from(value);
            &fresh
        };
        let mut edited = editor.draw_area(area::inside(rect), font, theme, true, measure);
        if value.is_empty() {
            // The placeholder stays, under the caret.
            edited.remove(0);
            ops.splice(at + 1..at + 1, edited);
            return;
        }
        for &old in written.iter().rev() {
            ops.remove(old);
        }
        ops.splice(at..at, edited);
    }
}

/// The ops of what is written in the box at `rect`: its own fill and outline are as big as it is.
fn in_box(ops: &[DrawOp], rect: RectF) -> impl DoubleEndedIterator<Item = usize> {
    let within =
        move |r: RectF| r.x > rect.x && r.y > rect.y && r.right() < rect.right() + 0.5 && r.bottom() < rect.bottom();
    ops.iter().enumerate().filter(move |(_, op)| within(op.rect())).map(|(at, _)| at)
}

/// The command that gives a text field's owner its `text`. `on_change` may carry an argument of its own, which goes
/// first.
pub(crate) fn typed(on_change: &str, text: &str) -> Action {
    Action::Command(match on_change.split_once(' ') {
        Some((name, first)) => Invocation::with_arg(name, format!("{first} {text}")),
        None => Invocation::with_arg(on_change, text),
    })
}

/// Windows delivers characters after key presses. Navigation and Space on a button must not start a search.
pub fn character_target(laid: &Laid, focus: Option<usize>, ch: char) -> Option<usize> {
    if ch.is_control() {
        return None;
    }
    if let Some(hit) = focus.and_then(|i| laid.hits.get(i)) {
        if is_input(hit) {
            return focus;
        }
        if ch == ' ' {
            return None;
        }
    }
    first_input(laid)
}

/// How many lines of text a wheel turn moves.
pub fn wheel_lines(delta: i32) -> isize {
    let lines = -delta as f32 * 3.0 / 120.0;
    // A touchpad sends small turns; each moves something.
    if lines == 0.0 { 0 } else { (lines.abs().max(1.0).round() * lines.signum()) as isize }
}

/// Whether `hit` is a text field.
pub fn is_input(hit: &Hit) -> bool {
    matches!(hit.target, HitTarget::Input { .. })
}

/// The first text field, where typing goes when no field has focus.
pub fn first_input(laid: &Laid) -> Option<usize> {
    laid.hits.iter().position(is_input)
}

/// Enter in a text field: its `on_submit` with the text, then the field emptied. Nothing for an empty field.
pub fn submit(hit: &Hit) -> Vec<Action> {
    let HitTarget::Input { value, on_change, on_submit: Some(submit), .. } = &hit.target else { return Vec::new() };
    if value.trim().is_empty() {
        return Vec::new();
    }
    vec![Action::Command(Invocation::with_arg(submit.clone(), value.trim())), typed(on_change, "")]
}

/// What pressing control `index` does when it is a text field's button (`Node::Submit`): the field, which takes focus,
/// and what Enter runs there, which is nothing while it is empty.
pub fn enter(laid: &Laid, index: usize) -> Option<(usize, Vec<Action>)> {
    let field = index + 1;
    let hit = laid.hits.get(field).filter(|hit| is_input(hit) && laid.hits[index].target == HitTarget::Submit)?;
    Some((field, submit(hit)))
}

/// Whether an open look stays open after `action`: ones that change what it shows keep it; ones that leave for
/// another program, act on a window or on the PC, or put something on the clipboard to paste elsewhere close it.
pub fn keeps_open(action: &Action) -> bool {
    match action {
        Action::Command(invocation) => {
            let name = invocation.name.as_str();
            // Power mode and keep awake are switches in the Panel, not session actions.
            !((name.starts_with("power.") && name != "power.mode" && name != "power.keep_awake")
                || name.starts_with("window.")
                || name.starts_with("shell.")
                || name.starts_with("text.")
                || name.starts_with("pop.")
                || name.starts_with("box.")
                || name.starts_with("spread.")
                || name.starts_with("capture.")
                || name == "notes.edit"
                || name == "snap.open"
                || name == "clipboard.copy"
                || name == "pocket.copy"
                || name == "tune.open"
                || name == "config.open")
        }
        Action::Open(_) | Action::Run(_) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Tone;

    #[test]
    fn hovering_shows_on_plain_and_on_filled_buttons() {
        use crate::{Node, layout, layout::tests::FixedMeasure};
        let theme = Theme::default();
        let button = |filled| Node::Button {
            content: Box::new(Node::text("Go").into()),
            action: Action::command("blob.close"),
            label: "Go".into(),
            filled,
            on: None,
        };
        for (filled, at) in [(false, 0), (true, 1)] {
            let laid = layout(&button(filled), 200.0, &theme, &FixedMeasure);
            let ops = draw(&laid, Some(0), None, None, (3.0, 4.0), 5.0, &theme);
            assert_eq!(ops.len(), laid.ops.len() + 1);
            let DrawOp::Fill { rect, colour, .. } = ops[at] else { panic!("{ops:?}") };
            assert_eq!(rect, laid.hits[0].rect.offset(3.0, 4.0));
            assert_ne!(colour, theme.palette.accent);
            assert!(matches!(ops.last(), Some(DrawOp::Text { .. })), "never over the words");
        }
    }

    #[test]
    fn a_control_with_its_own_accent_keeps_it_under_the_pointer_and_while_dragged() {
        use mochi_glaze::Rgba;

        use crate::{Node, layout, layout::tests::FixedMeasure};
        let theme = Theme::default();
        let own = theme.palette.with_accent(Rgba::rgb(235, 110, 160));
        assert_ne!(own.accent, theme.palette.accent);
        let laid = |content| {
            let node = Node::Accented { content: Box::new(content), colour: own.accent };
            layout(&node, 200.0, &theme, &FixedMeasure)
        };
        let fills = |ops: &[DrawOp]| -> Vec<Rgba> {
            ops.iter()
                .filter_map(|op| if let DrawOp::Fill { colour, .. } = op { Some(*colour) } else { None })
                .collect()
        };

        let button = laid(Node::Button {
            content: Box::new(Node::text("Go").into()),
            action: Action::command("media.play_pause"),
            label: "Go".into(),
            filled: true,
            on: None,
        });
        let ops = draw(&button, Some(0), None, None, (3.0, 4.0), 5.0, &theme);
        assert_eq!(fills(&ops), [own.accent, own.on_accent.with_alpha(34)]);
        assert!(matches!(ops.last(), Some(DrawOp::Text { colour, .. }) if *colour == own.on_accent));

        let slider = laid(Node::Slider {
            value: 0.1,
            command: "media.seek".into(),
            label: "Position".into(),
            width: 100.0,
            duration_ms: Some(1000),
            tone: Tone::Normal,
        });
        let mut ops = draw(&slider, None, None, None, (3.0, 4.0), 5.0, &theme);
        let before = ops.clone();
        SliderDrag::begin(&slider, 0, 60.0).unwrap().preview(&slider, &mut ops, (3.0, 4.0), &theme);
        assert_ne!(ops, before);
        assert_eq!(fills(&ops), fills(&before));
        assert_eq!(fills(&ops)[1], own.accent);
    }

    #[test]
    fn focus_wraps() {
        assert_eq!(step_focus(None, 1, 3), Some(0));
        assert_eq!(step_focus(None, -1, 3), Some(2));
        assert_eq!(step_focus(Some(2), 1, 3), Some(0));
        assert_eq!(step_focus(Some(0), -1, 3), Some(2));
        assert_eq!(step_focus(Some(0), 1, 0), None);
    }

    #[test]
    fn navigation_does_not_type_into_search_or_switch_to_another_action() {
        use crate::{Node, layout, layout::tests::FixedMeasure};
        let list = |ids: &[&str]| {
            let input = Node::input("", "Search", "search", 100.0);
            let rows = ids.iter().map(|id| Node::button(Node::text(*id).into(), "Remove", Action::command(*id)));
            layout(&Node::column(std::iter::once(input).chain(rows)), 200.0, &Default::default(), &FixedMeasure)
        };
        let old = list(&["one", "two"]);
        let new = list(&["two", "three"]);
        assert_eq!(remap_focus(&old, &new, Some(2)), Some(1));
        assert_eq!(remap_focus(&old, &new, Some(1)), None);
        assert_eq!(character_target(&new, Some(1), '\t'), None);
        assert_eq!(character_target(&new, Some(1), ' '), None);
        assert_eq!(character_target(&new, Some(0), ' '), Some(0));
        assert_eq!(character_target(&new, Some(1), 'a'), Some(0));
    }

    #[test]
    fn a_pressed_switch_keeps_the_keyboard_and_a_reused_row_does_not() {
        use crate::{Node, layout, layout::tests::FixedMeasure};
        let laid = |commands: &[&str]| {
            let button = |line: &&str| Node::button(Node::text("x").into(), "x", Action::parse(line));
            let look =
                Node::Column { children: commands.iter().map(button).collect(), gap: None, align: crate::Align::Start };
            layout(&look, 200.0, &Theme::default(), &FixedMeasure)
        };
        let before = laid(&["network.wifi off", "clipboard.copy 3"]);
        let after = laid(&["network.wifi on", "clipboard.copy 4"]);
        assert_eq!(remap_focus(&before, &after, Some(0)), Some(0));
        assert_eq!(remap_focus(&before, &after, Some(1)), None);
    }

    #[test]
    fn a_muted_slider_stays_grey_while_dragged() {
        use crate::{Node, layout, layout::tests::FixedMeasure};
        let theme = Theme::default();
        let slider = Node::Slider {
            value: 0.8,
            command: "audio.app_volume 7".into(),
            label: "Volume".into(),
            width: 100.0,
            duration_ms: None,
            tone: Tone::Muted,
        };
        let laid = layout(&slider, 200.0, &theme, &FixedMeasure);
        let blue = |ops: &[DrawOp]| {
            ops.iter().any(|op| matches!(op, DrawOp::Fill { colour, .. } if *colour == theme.palette.accent))
        };
        assert!(!blue(&laid.ops));
        let mut ops = laid.ops.clone();
        SliderDrag::begin(&laid, 0, 30.0).unwrap().preview(&laid, &mut ops, (0.0, 0.0), &theme);
        assert!(ops != laid.ops && !blue(&ops));
    }

    #[test]
    fn sliders_follow_the_pointer_or_step() {
        let hit = Hit {
            drag: None,
            quiet: None,
            rect: RectF::new(10.0, 0.0, 100.0, 20.0),
            target: HitTarget::Slider {
                track: RectF::new(10.0, 8.0, 100.0, 4.0),
                duration_ms: Some(120_000),
                command: "media.seek".into(),
                value: 0.5,
            },
            label: "Position".into(),
            on: None,
        };
        let seek = |arg: &str| Some(Action::Command(Invocation::with_arg("media.seek", arg)));
        assert_eq!(action(&hit, Some(35.0), 0.0), seek("0.250"));
        assert_eq!(action(&hit, None, SLIDER_STEP), seek("0.550"));
        assert_eq!(action(&hit, None, 1.0), seek("1.000"));
    }

    #[test]
    fn quiet_buttons_show_with_the_pointer_or_focus_in_their_row_or_while_on() {
        use crate::{Node, layout, layout::tests::FixedMeasure};
        let button = |name: &str, on| Node::Button {
            content: Box::new(Node::text(name).into()),
            action: Action::command(name),
            label: name.into(),
            filled: false,
            on,
        };
        let row = |n: usize, on| {
            let buttons = Node::Row {
                children: vec![button(&format!("mute{n}"), on), button(&format!("drop{n}"), None)],
                gap: Some(0.0),
            };
            Node::quiet(button(&format!("open{n}"), None), buttons, 4.0)
        };
        let theme = Theme::default();
        let node = Node::column([row(1, Some(false)), row(2, Some(true))]);
        for width in [300.0, 90.0] {
            let laid = layout(&node, width, &theme, &FixedMeasure);
            let shown = |row, focus, theme: &Theme| -> Vec<String> {
                let ops = draw(&laid, None, row, focus, (14.0, -5.0), 4.0, theme);
                let seen = ops.into_iter().filter_map(|op| match op {
                    DrawOp::Text { text, colour, .. } if colour.a > 0 => Some(text),
                    _ => None,
                });
                seen.collect()
            };
            let rows: Vec<RectF> = laid.rows().collect();
            assert_eq!(rows.len(), 4, "every quiet button knows its row");
            assert_eq!(shown(None, None, &theme), ["open1", "open2", "mute2"], "{width}");
            // Between the row and its buttons there is no control, and still the row.
            let (open, first) = (laid.hits[0].rect, laid.hits[1].rect);
            let (x, y) = if first.y > open.y { (1.0, open.bottom() + 2.0) } else { (open.right() + 2.0, 1.0) };
            assert!(laid.hit_at(x, y).is_none());
            assert_eq!(laid.row_at(x, y), Some(rows[0]));
            assert_eq!(shown(laid.row_at(x, y), None, &theme), ["open1", "mute1", "drop1", "open2", "mute2"]);
            assert_eq!(shown(None, Some(5), &theme), ["open1", "open2", "mute2", "drop2"], "with the keyboard");
            let touch = Theme { touch: true, ..theme.clone() };
            assert_eq!(shown(None, None, &touch).len(), 6, "nothing hovers on a touch screen");
        }
    }

    #[test]
    fn a_resting_text_ends_where_the_buttons_do_and_makes_way_for_them() {
        use crate::{Node, layout, layout::tests::FixedMeasure};
        let button = |name: &str| Node::button(Node::text(name).into(), name, Action::command(name));
        let row = |name: &str, time: &str| {
            Node::quiet(button(name), button("x"), 4.0).across(250.0).resting(Node::text(time))
        };
        let theme = Theme::default();
        let node = Node::column([row("a", "16:42"), row("a longer one", "9:00")]);
        let laid = layout(&node, 300.0, &theme, &FixedMeasure);
        let shown = |row: Option<RectF>| -> Vec<(String, f32)> {
            let ops = draw(&laid, None, row, None, (14.0, 14.0), 4.0, &theme);
            let seen = ops.into_iter().filter_map(|op| match op {
                DrawOp::Text { text, colour, rect, .. } if colour.a > 0 => Some((text, rect.right() - 14.0)),
                _ => None,
            });
            seen.filter(|(text, _)| !text.starts_with('a')).collect()
        };
        assert_eq!(shown(None), [("16:42".to_string(), 250.0), ("9:00".to_string(), 250.0)]);
        let first = laid.rows().next();
        let pointed = shown(first);
        assert_eq!(pointed.iter().map(|(text, _)| text.as_str()).collect::<Vec<_>>(), ["x", "9:00"]);
        assert!(laid.hits.iter().filter(|hit| hit.quiet.is_some()).all(|hit| hit.rect.right() == 250.0));
        // On a touch screen both show, side by side.
        let touch = Theme { touch: true, ..theme };
        let laid = layout(&node, 300.0, &touch, &FixedMeasure);
        let quiet = laid.hits[1].quiet.unwrap();
        assert!(quiet.rest.unwrap().right() < quiet.buttons.x && quiet.buttons.right() == 250.0, "{quiet:?}");
        assert!(quiet.rest.unwrap().x >= laid.hits[0].rect.right());
    }

    #[test]
    fn preview_survives_ticks_and_commits_only_the_captured_slider() {
        use crate::{Node, layout, layout::tests::FixedMeasure};
        let theme = Theme::default();
        let panel = |duration_ms, value| {
            let slider = Node::Slider {
                command: "media.seek".into(),
                label: "Position".into(),
                width: 114.0,
                value,
                duration_ms,
                tone: Tone::Normal,
            };
            layout(&Node::column([slider, Node::text("0:00").into()]), 200.0, &theme, &FixedMeasure)
        };
        let first = panel(Some(120_000), 0.0);
        let tick = panel(Some(120_000), 0.1);
        let mut drag = SliderDrag::begin(&first, 0, 7.0).unwrap();
        assert!(drag.move_to(82.0));
        assert!(drag.remap(&first, &tick));
        let offset = (14.0, -21.0);
        let mut ops = draw(&tick, None, None, None, offset, 4.0, &theme);
        drag.preview(&tick, &mut ops, offset, &theme);
        assert!(matches!(&ops[1], DrawOp::Fill { rect, .. } if rect.w == 75.0));
        assert!(matches!(&ops[5], DrawOp::Text { text, .. } if text == "1:30"));
        assert!(matches!(&tick.ops[1], DrawOp::Fill { rect, .. } if rect.w == 10.0));
        assert!(!drag.remap(&tick, &panel(Some(90_000), 0.0)));
        assert_eq!(drag.finish(&tick, 200.0), Some(Action::Command(Invocation::parse("media.seek 1.000"))));
        assert_eq!(clock(125_400), "2:05");
        assert_eq!(clock(3_725_400), "1:02:05");
    }

    #[test]
    fn a_box_of_text_takes_lines_and_scrolls_by_itself() {
        use std::cell::RefCell;

        use crate::{Node, layout, layout::tests::FixedMeasure};
        let m = &FixedMeasure;
        let theme = Theme::default();
        let laid = |value: &str| {
            let (value, on_change) = (value.to_string(), "notes.write 3".to_string());
            let (placeholder, label) = ("Write".into(), "Note".into());
            let area = Node::Area { value, placeholder, on_change, label, width: 200.0, height: 60.0, max: 40 };
            layout(&Node::column([Node::text("Title").into(), area]), 400.0, &theme, m)
        };
        let wrote = |text: &str| Action::Command(Invocation::with_arg("notes.write", format!("3 {text}")));
        let look = |field: &Field, laid: &Laid| {
            let mut ops = draw(laid, None, None, Some(0), (5.0, 5.0), 4.0, &theme);
            field.draw(laid, Some(0), &mut ops, (5.0, 5.0), &theme, m);
            let text = |op| if let DrawOp::Text { text, .. } = op { Some(text) } else { None };
            ops.into_iter().filter_map(text).collect::<Vec<_>>()
        };
        let (mut field, clip) = (Field::default(), RefCell::new(String::new()));
        let none = Modifiers::default();
        let mut empty = laid("");
        assert_eq!(look(&field, &empty), ["Title", "Write"], "the placeholder stays with the keyboard there");
        assert_eq!(field.type_char(&mut empty, 0, 'a'), Some(wrote("a")));
        assert_eq!(field.key(&mut empty, &mut Some(0), VK_RETURN, none, &clip, m), Some(vec![wrote("a\n")]));
        let mut at = laid("a\n");
        assert_eq!(field.type_char(&mut at, 0, 'b'), Some(wrote("a\nb")), "the line break is kept");
        assert_eq!(field.key(&mut laid("a\nb"), &mut Some(0), VK_ESCAPE, none, &clip, m), None, "nothing is cleared");

        let at = laid("1\n2\n3\n4\n5\n6");
        let mut focus = None;
        assert!(!field.wheel(&at, &mut focus, None, 1, m) && focus.is_none());
        assert!(field.wheel(&at, &mut focus, Some(0), 1, m));
        assert_eq!(focus, Some(0));
        let shown = look(&field, &at);
        assert_eq!(shown[..2], ["Title", "2"], "{shown:?}");
        assert!(!field.wheel(&at, &mut focus, Some(0), -9, m) || !field.wheel(&at, &mut focus, Some(0), -1, m));
        let mut full = laid(&"x".repeat(40));
        assert_eq!(field.type_char(&mut full, 0, 'y'), None, "no more than it takes");
    }

    #[test]
    fn a_fields_button_does_what_enter_does_there() {
        use crate::{Node, layout, layout::tests::FixedMeasure};
        let laid = |draft: &str| {
            let add = Node::Submit { content: Box::new(Node::icon('+')), label: "Add".into() };
            let field = Node::input(draft, "To do", "bit.todo.draft", 200.0).on_submit("todo.add");
            layout(&Node::row([add, field]), 400.0, &Theme::default(), &FixedMeasure)
        };
        let run = |name: &str, arg: &str| Action::Command(Invocation::with_arg(name, arg));
        assert_eq!(enter(&laid(" milk "), 0), Some((1, vec![run("todo.add", "milk"), run("bit.todo.draft", "")])));
        assert_eq!(enter(&laid(" "), 0), Some((1, vec![])), "an empty field only takes the keyboard");
        assert_eq!(enter(&laid("milk"), 1), None, "the field itself is no button");
        assert_eq!(remap_focus(&laid("milk"), &laid(""), Some(0)), Some(0));
    }

    #[test]
    fn typing_in_a_text_field() {
        use std::cell::RefCell;
        const VK_BACK: u16 = 0x08;
        const VK_LEFT: u16 = 0x25;
        const VK_A: u16 = 0x41;
        const VK_V: u16 = 0x56;
        const VK_Z: u16 = 0x5A;
        let field = |value: &str, submit: Option<&str>| Hit {
            drag: None,
            quiet: None,
            rect: RectF::new(0.0, 0.0, 200.0, 28.0),
            target: HitTarget::Input {
                value: value.into(),
                on_change: "bit.clip.search".into(),
                on_submit: submit.map(String::from),
                area: None,
            },
            label: "Search".into(),
            on: None,
        };
        let search = |arg: &str| Action::Command(Invocation::with_arg("bit.clip.search", arg));
        let laid = |value: &str| Laid { hits: vec![field(value, None)], ..Laid::default() };
        let clip = RefCell::new("dog".to_string());
        let (none, ctrl) = (Modifiers::default(), Modifiers { ctrl: true, ..Modifiers::default() });
        let mut edited = Field::default();
        let mut at = laid("ca");
        let m = &crate::layout::tests::FixedMeasure;
        let press = |edited: &mut Field, laid: &mut Laid, vk, held| edited.key(laid, &mut Some(0), vk, held, &clip, m);
        assert_eq!(edited.type_char(&mut at, 0, 't'), Some(search("cat")));
        assert_eq!(edited.type_char(&mut at, 0, 's'), Some(search("cats")), "before the owner's new look");
        assert_eq!(edited.type_char(&mut at, 0, '\r'), None, "control characters type nothing");
        assert_eq!(press(&mut edited, &mut at, VK_LEFT, none), Some(vec![]));
        assert_eq!(press(&mut edited, &mut at, VK_BACK, none), Some(vec![search("cas")]));
        assert_eq!(press(&mut edited, &mut laid("cas"), VK_BACK, none), Some(vec![search("cs")]), "the caret stays");
        assert_eq!(press(&mut edited, &mut laid("new"), VK_BACK, none), Some(vec![search("ne")]), "other text");
        let mut at = laid("cat");
        assert_eq!(press(&mut edited, &mut at, VK_A, ctrl), Some(vec![]));
        assert_eq!(press(&mut edited, &mut at, VK_V, ctrl), Some(vec![search("dog")]));
        assert_eq!(press(&mut edited, &mut at, VK_Z, ctrl), Some(vec![search("cat")]));
        assert_eq!(press(&mut edited, &mut at, VK_Z, ctrl), None, "nothing left to undo here");
        assert_eq!(press(&mut edited, &mut at, VK_ESCAPE, none), Some(vec![search("")]));
        assert_eq!(press(&mut edited, &mut at, VK_ESCAPE, none), None, "an empty field lets Escape close");
        assert_eq!(press(&mut edited, &mut at, VK_LEFT, none), None, "and the arrows move focus");
        assert_eq!(press(&mut edited, &mut at, VK_SPACE, none), Some(vec![]));
        assert_eq!(press(&mut edited, &mut at, 0x28, none), None);
        let mut focus = None;
        assert_eq!(edited.key(&mut at, &mut focus, VK_A, ctrl, &clip, m), None);
        assert_eq!(edited.key(&mut at, &mut focus, VK_V, ctrl, &clip, m), Some(vec![search("dog")]));
        assert_eq!(focus, Some(0), "pasting finds the field");
        assert_eq!(action(&field("cat", None), Some(3.0), 0.0), None, "clicking only focuses");
        assert_eq!(
            submit(&field(" call Ana at 5pm ", Some("reminders.add"))),
            [Action::Command(Invocation::with_arg("reminders.add", "call Ana at 5pm")), search("")]
        );
        assert!(submit(&field("  ", Some("reminders.add"))).is_empty());
        assert!(submit(&field("cat", None)).is_empty());
    }

    #[test]
    fn the_mouse_edits_a_field() {
        use crate::{Node, layout, layout::tests::FixedMeasure as M};
        const CLICK: Press = Press { clicks: 1, shift: false };
        let theme = Theme::default();
        let fields = |value: &str| {
            let input = |name| Node::input(value, "Search", name, 100.0);
            layout(&Node::column([input("one"), input("two")]), 100.0, &theme, &M)
        };
        let laid = fields("cat dog");
        let Some(DrawOp::Text { rect, font, .. }) = words(&laid.ops, laid.hits[1].rect).map(|at| &laid.ops[at]) else {
            panic!("{:?}", laid.ops)
        };
        let at = |chars: f32| (rect.x + chars * M.text("a", font).0, rect.y);
        let (mut field, mut focus) = (Field::default(), Some(0));
        assert!(!field.press(&laid, &mut focus, None, at(1.0), CLICK, &M));
        assert_eq!((focus, field.drag(&laid, focus, at(2.0), &M), field.release()), (Some(0), None, false));
        let shift = Press { shift: true, ..CLICK };
        assert!(field.press(&laid, &mut focus, Some(1), at(1.0), shift, &M));
        assert_eq!((focus, field.editor.selection()), (Some(1), 1..1), "there was no caret here to select from");
        assert_eq!(field.drag(&laid, focus, at(3.0), &M), Some(true));
        assert_eq!(field.editor.selection(), 1..3);
        assert_eq!(field.drag(&fields("new"), focus, at(5.0), &M), Some(false), "other text by now");
        assert!(field.release());
        let mut laid = laid.clone();
        let cut = Some(Action::Command(Invocation::with_arg("two", "cX dog")));
        assert_eq!(field.type_char(&mut laid, 1, 'X'), cut);
        assert!(field.press(&laid, &mut focus, Some(1), at(4.0), Press { clicks: 2, shift: false }, &M));
        assert_eq!(field.editor.selection(), 3..6);
    }

    #[test]
    fn a_long_field_is_clicked_where_it_shows() {
        use crate::{Node, layout, layout::tests::FixedMeasure as M};
        const CLICK: Press = Press { clicks: 1, shift: false };
        let text = "0123456789".repeat(5);
        let laid = layout(&Node::input(text.as_str(), "", "one", 100.0), 100.0, &Theme::default(), &M);
        let left = (laid.hits[0].rect.x, 0.0);
        let mut field = Field::default();
        field.press(&laid, &mut None, Some(0), left, CLICK, &M);
        assert_eq!(field.editor.selection(), 0..0, "without the keyboard it shows its start");
        let mut field = Field::default();
        field.press(&laid, &mut Some(0), Some(0), left, CLICK, &M);
        assert!(field.editor.selection().start > 20, "with it, the end, where the caret is");
    }

    #[test]
    fn the_focused_field_shows_its_selection_and_caret() {
        use crate::{Node, layout, layout::tests::FixedMeasure};
        let theme = Theme::default();
        let look = |value: &str| {
            let mut laid = layout(&Node::input(value, "Search", "search", 100.0), 100.0, &theme, &FixedMeasure);
            let mut field = Field::default();
            let ctrl = Modifiers { ctrl: true, ..Modifiers::default() };
            field.key(&mut laid, &mut Some(0), 0x41, ctrl, &std::cell::RefCell::default(), &FixedMeasure);
            let mut ops = draw(&laid, None, None, Some(0), (3.3, 7.7), 5.0, &theme);
            let before = ops.len();
            field.draw(&laid, Some(0), &mut ops, (3.3, 7.7), &theme, &FixedMeasure);
            let texts = ops.iter().filter(|op| matches!(op, DrawOp::Text { .. })).count();
            (ops.len() - before, texts)
        };
        assert_eq!(look("cat"), (2, 1), "a selection and a caret");
        assert_eq!(look(""), (1, 1), "only a caret beside the placeholder");
    }

    #[test]
    fn leaving_actions_close() {
        assert!(keeps_open(&Action::command("bit.clock.next_month")));
        assert!(keeps_open(&Action::command("media.next")));
        assert!(keeps_open(&Action::command("blob.tab")));
        assert!(keeps_open(&Action::command("bit.window.refresh")));
        assert!(!keeps_open(&Action::command("power.lock")));
        assert!(keeps_open(&Action::Command(Invocation::with_arg("power.keep_awake", "on"))));
        assert!(!keeps_open(&Action::command("window.close")));
        assert!(!keeps_open(&Action::Open("ms-settings:".into())));
        assert!(!keeps_open(&Action::Run("notepad".into())));
        assert!(!keeps_open(&Action::command("clipboard.copy")), "copying closes, to paste elsewhere");
        assert!(keeps_open(&Action::command("clipboard.pin")));
        assert!(!keeps_open(&Action::command("pocket.copy")), "copying closes, to paste elsewhere");
        assert!(keeps_open(&Action::command("pocket.remove")));
        assert!(!keeps_open(&Action::command("tune.open")), "Tune is another window");
    }
}
