//! Hover, keyboard focus, activation and typing for the controls of an open look, shared by popovers and the Blob.

use mochi_core::command::{Action, Invocation};
use mochi_glaze::Theme;

use crate::{DrawOp, Hit, HitTarget, Laid, RectF};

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
        let slider = crate::layout::slider_ops(track, thumb, value, theme);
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
        _ => false,
    };
    if new.hits.get(index).is_some_and(same) { Some(index) } else { new.hits.iter().position(same) }
}

/// `laid` drawn at (`dx`, `dy`), with a fill under the hovered or focused button's content and a ring around the
/// focused control.
pub fn draw(
    laid: &Laid,
    hover: Option<usize>,
    focus: Option<usize>,
    (dx, dy): (f32, f32),
    radius: f32,
    theme: &Theme,
) -> Vec<DrawOp> {
    let palette = &theme.palette;
    let mut ops = Vec::with_capacity(laid.ops.len() + 4);
    ops.extend(laid.ops.iter().cloned().map(|op| op.offset(dx, dy)));
    let hovered = hover.and_then(|i| laid.hits.get(i));
    for hit in [hovered, focus.filter(|&i| Some(i) != hover).and_then(|i| laid.hits.get(i))].into_iter().flatten() {
        if matches!(hit.target, HitTarget::Action(_) | HitTarget::Item { .. }) {
            let rect = hit.rect.offset(dx, dy);
            // Under everything, or it would hide what is on the button; but over a fill that would hide it.
            let filled = ops.iter().rposition(|op| {
                matches!(op, DrawOp::Fill { rect: fill, colour, .. } if *colour == palette.accent
                    && fill.x <= rect.x && fill.y <= rect.y
                    && fill.right() >= rect.right() && fill.bottom() >= rect.bottom())
            });
            let (at, colour) = filled.map_or((0, palette.raised), |i| (i + 1, palette.on_accent.with_alpha(34)));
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
        if let HitTarget::Input { caret_x, .. } = hit.target {
            let caret = RectF::new(rect.x + caret_x, rect.y + 5.0, 1.5, (rect.h - 10.0).max(1.0));
            ops.push(DrawOp::Fill { rect: caret, radius: 0.0, colour: palette.text });
        }
    }
    ops
}

/// What clicking or pressing Enter on a control does: a button's action, or a slider's command with the value
/// under `at_x` (DIPs in the laid-out element) or, from the keyboard, its value moved by `step`. A text field does
/// nothing (clicking it gives it focus; see `submit` for Enter), and neither does an item (its surface asks the
/// item's Bit; see `item_key`).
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
        HitTarget::Input { .. } | HitTarget::Item { .. } => None,
    }
}

/// The key of an item (`Node::Item`) hit, for its Bit's `item_*` methods.
pub fn item_key(hit: &Hit) -> Option<&str> {
    match &hit.target {
        HitTarget::Item { key } => Some(key),
        _ => None,
    }
}

const VK_BACK: u16 = 0x08;
const VK_RETURN: u16 = 0x0D;
const VK_ESCAPE: u16 = 0x1B;
const VK_SPACE: u16 = 0x20;

/// What key `vk` does in text field `hit`: the actions to run when the field takes the key, or None when the key
/// is for the surface (Escape in an empty field closes it, arrows and Tab move focus).
pub fn field_key(hit: &Hit, vk: u16) -> Option<Vec<Action>> {
    if !is_input(hit) {
        return None;
    }
    match vk {
        VK_BACK => Some(erased(hit).into_iter().collect()),
        VK_RETURN => Some(submit(hit)),
        // Space arrives as a character too.
        VK_SPACE => Some(Vec::new()),
        VK_ESCAPE => cleared(hit).map(|clear| vec![clear]),
        _ => None,
    }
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

/// Whether `hit` is a text field.
pub fn is_input(hit: &Hit) -> bool {
    matches!(hit.target, HitTarget::Input { .. })
}

/// The first text field, where typing goes when no field has focus.
pub fn first_input(laid: &Laid) -> Option<usize> {
    laid.hits.iter().position(is_input)
}

fn change(hit: &Hit, edit: impl FnOnce(&str) -> String) -> Option<Action> {
    let HitTarget::Input { value, on_change, .. } = &hit.target else { return None };
    let next = edit(value);
    (next != *value).then(|| Action::Command(Invocation::with_arg(on_change.clone(), next)))
}

/// Typing `ch` into a text field. Control characters type nothing.
pub fn typed(hit: &Hit, ch: char) -> Option<Action> {
    if ch.is_control() {
        return None;
    }
    change(hit, |value| format!("{value}{ch}"))
}

/// Backspace in a text field: the last character goes.
pub fn erased(hit: &Hit) -> Option<Action> {
    change(hit, |value| {
        let mut value = value.to_string();
        value.pop();
        value
    })
}

/// Escape in a text field with text in it: the text goes. None when it is already empty.
pub fn cleared(hit: &Hit) -> Option<Action> {
    change(hit, |_| String::new())
}

/// Enter in a text field: its `on_submit` with the text, then the field emptied. Nothing for an empty field.
pub fn submit(hit: &Hit) -> Vec<Action> {
    let HitTarget::Input { value, on_change, on_submit: Some(submit), .. } = &hit.target else { return Vec::new() };
    if value.trim().is_empty() {
        return Vec::new();
    }
    vec![
        Action::Command(Invocation::with_arg(submit.clone(), value.trim())),
        Action::Command(Invocation::with_arg(on_change.clone(), "")),
    ]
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

    #[test]
    fn hovering_shows_on_plain_and_on_filled_buttons() {
        use crate::{Node, layout, layout::tests::FixedMeasure};
        let theme = Theme::default();
        let button = |filled| Node::Button {
            content: Box::new(Node::text("Go").into()),
            action: Action::command("blob.close"),
            label: "Go".into(),
            filled,
        };
        for (filled, at) in [(false, 0), (true, 1)] {
            let laid = layout(&button(filled), 200.0, &theme, &FixedMeasure);
            let ops = draw(&laid, Some(0), None, (3.0, 4.0), 5.0, &theme);
            assert_eq!(ops.len(), laid.ops.len() + 1);
            let DrawOp::Fill { rect, colour, .. } = ops[at] else { panic!("{ops:?}") };
            assert_eq!(rect, laid.hits[0].rect.offset(3.0, 4.0));
            assert_ne!(colour, theme.palette.accent);
            assert!(matches!(ops.last(), Some(DrawOp::Text { .. })), "never over the words");
        }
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
    fn sliders_follow_the_pointer_or_step() {
        let hit = Hit {
            drag: None,
            rect: RectF::new(10.0, 0.0, 100.0, 20.0),
            target: HitTarget::Slider {
                track: RectF::new(10.0, 8.0, 100.0, 4.0),
                duration_ms: Some(120_000),
                command: "media.seek".into(),
                value: 0.5,
            },
            label: "Position".into(),
        };
        let seek = |arg: &str| Some(Action::Command(Invocation::with_arg("media.seek", arg)));
        assert_eq!(action(&hit, Some(35.0), 0.0), seek("0.250"));
        assert_eq!(action(&hit, None, SLIDER_STEP), seek("0.550"));
        assert_eq!(action(&hit, None, 1.0), seek("1.000"));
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
            };
            layout(&Node::column([slider, Node::text("0:00").into()]), 200.0, &theme, &FixedMeasure)
        };
        let first = panel(Some(120_000), 0.0);
        let tick = panel(Some(120_000), 0.1);
        let mut drag = SliderDrag::begin(&first, 0, 7.0).unwrap();
        assert!(drag.move_to(82.0));
        assert!(drag.remap(&first, &tick));
        let offset = (14.0, -21.0);
        let mut ops = draw(&tick, None, None, offset, 4.0, &theme);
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
    fn typing_in_a_text_field() {
        let field = |value: &str, submit: Option<&str>| Hit {
            drag: None,
            rect: RectF::new(0.0, 0.0, 200.0, 28.0),
            target: HitTarget::Input {
                value: value.into(),
                on_change: "bit.clip.search".into(),
                on_submit: submit.map(String::from),
                caret_x: 8.0,
            },
            label: "Search".into(),
        };
        let search = |arg: &str| Action::Command(Invocation::with_arg("bit.clip.search", arg));
        assert_eq!(typed(&field("ca", None), 't'), Some(search("cat")));
        assert_eq!(typed(&field("ca", None), '\r'), None, "control characters type nothing");
        assert_eq!(erased(&field("cat", None)), Some(search("ca")));
        assert_eq!(erased(&field("", None)), None);
        assert_eq!((cleared(&field("cat", None)), cleared(&field("", None))), (Some(search("")), None));
        assert_eq!(action(&field("cat", None), Some(3.0), 0.0), None, "clicking only focuses");
        assert_eq!(
            submit(&field(" call Ana at 5pm ", Some("reminders.add"))),
            [Action::Command(Invocation::with_arg("reminders.add", "call Ana at 5pm")), search("")]
        );
        assert!(submit(&field("  ", Some("reminders.add"))).is_empty());
        assert!(submit(&field("cat", None)).is_empty());
        assert_eq!(field_key(&field("cat", None), VK_BACK), Some(vec![search("ca")]));
        assert_eq!(field_key(&field("cat", None), VK_ESCAPE), Some(vec![search("")]));
        assert_eq!(field_key(&field("", None), VK_ESCAPE), None, "an empty field lets Escape close");
        assert_eq!(field_key(&field("cat", None), VK_SPACE), Some(vec![]));
        assert_eq!(field_key(&field("cat", None), 0x28), None);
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
