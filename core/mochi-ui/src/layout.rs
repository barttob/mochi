//! Layout: turns a `Node` tree into a draw list and hit regions, in DIPs, given a theme and a text measurer.
//!
//! Every element takes its natural size, never wider than the width it is offered. Rows centre their children
//! vertically; text that does not fit is cut with an ellipsis by the painter. `layout_upright` is for places that are
//! high and narrow, where rows stack and text breaks or turns instead.

use mochi_glaze::{Palette, Rgba, Scheme, TextSize, Theme};

use crate::draw::{DrawOp, Font, Hit, HitTarget, Laid, Measure, Quiet, RectF};
use crate::edit::{Editor, area};
use crate::mark::Mark;
use crate::node::{Align, GroupStyle, ItemState, ListItem, Node, Text, Tone};

/// Between a row's, column's or wrap's children that asks for no gap of its own, DIPs. `Theme::gap` is not for this: it
/// is the space between a Bar's pills, which may be 0.
pub const GAP: f32 = 6.0;
/// Padding inside buttons and list items, DIPs.
pub const BUTTON_PAD: f32 = 8.0;
/// Padding around an item's content, DIPs: small, so a row of icons stays inside a Bar.
pub const ITEM_PAD: f32 = 3.0;
pub const SLIDER_HEIGHT: f32 = 20.0;
pub const PROGRESS_HEIGHT: f32 = 4.0;
/// How small upright text gets to fit across, as a share of its size, before it breaks or turns.
const LEAST_SHRINK: f32 = 0.7;
/// The most words upright text breaks into, one under the other.
const MOST_WORDS: usize = 5;
/// How long turned text with no `max_width` of its own gets, DIPs.
const MOST_TURNED: f32 = 280.0;

/// How strong the edge around a pale emoji is on a light panel, out of 255.
const SHADE: u8 = 44;

struct Ctx<'a> {
    theme: &'a Theme,
    measure: &'a dyn Measure,
    /// Text colour override inside accent-filled buttons.
    on_fill: Option<Rgba>,
    /// For a high and narrow place (`layout_upright`).
    upright: bool,
}

/// Lays `node` out at its natural size, never wider than `max_width`.
pub fn layout(node: &Node, max_width: f32, theme: &Theme, measure: &dyn Measure) -> Laid {
    finished(lay(node, max_width.max(0.0), &Ctx { theme, measure, on_fill: None, upright: false }))
}

/// Lays a look made as a row out for a place only `max_width` wide, such as a Bar at the side of the screen, with all
/// that is in it. Its parts go under each other, and so do those of every row in it that is too wide. Text a little too
/// wide gets smaller. Else a value breaks between its words, and other text, which is what has a `max_width` of its own
/// (a title), is turned to read downwards.
pub fn layout_upright(node: &Node, max_width: f32, theme: &Theme, measure: &dyn Measure) -> Laid {
    let (width, ctx) = (max_width.max(0.0), Ctx { theme, measure, on_fill: None, upright: true });
    finished(match node {
        Node::Row { children, gap } => {
            let laid = children.iter().map(|child| lay(child, width, &ctx)).collect();
            stack(laid, gap.unwrap_or(GAP))
        }
        node => lay(node, width, &ctx),
    })
}

fn finished(mut laid: Laid) -> Laid {
    // Light goes behind everything, whatever came before it in the tree.
    laid.ops.sort_by_key(|op| !matches!(op, DrawOp::Glow { .. }));
    laid
}

/// `colour` as light behind text: never so bright on a dark surface, or so dark on a light one, that words get lost.
pub(crate) fn soft(colour: Rgba, scheme: Scheme) -> Rgba {
    const BRIGHTEST: f32 = 160.0;
    match scheme {
        Scheme::Dark => {
            let by = (BRIGHTEST / f32::from(colour.r.max(colour.g).max(colour.b))).min(1.0);
            let dim = |v: u8| (f32::from(v) * by).round() as u8;
            Rgba { r: dim(colour.r), g: dim(colour.g), b: dim(colour.b), a: colour.a }
        }
        Scheme::Light => colour.mix(Rgba::rgb(255, 255, 255), 0.45),
    }
}

impl Ctx<'_> {
    fn colour(&self, tone: Tone) -> Rgba {
        if let Some(colour) = self.on_fill {
            return colour;
        }
        let p = &self.theme.palette;
        match tone {
            Tone::Normal => p.text,
            Tone::Muted => p.text_muted,
            Tone::Accent => p.accent,
            Tone::Warning => p.warning,
            Tone::Success => p.success,
            Tone::Danger => p.danger,
        }
    }

    /// The colour of a bar or ring as far as it is filled.
    fn level_colour(&self, tone: Tone) -> Rgba {
        if tone == Tone::Normal { self.theme.palette.accent } else { self.colour(tone) }
    }

    fn text_font(&self, size: TextSize, bold: bool) -> Font {
        Font { family: self.theme.font.clone(), size: self.theme.text_size(size), bold }
    }

    fn icon_font(&self, size: TextSize) -> Font {
        // Icon glyphs sit a little larger than the text beside them.
        Font { family: self.theme.icon_font.clone(), size: (self.theme.text_size(size) * 1.15).round(), bold: false }
    }
}

fn lay(node: &Node, max_width: f32, ctx: &Ctx) -> Laid {
    match node {
        Node::Text(text) => lay_text(text, max_width, ctx),
        Node::Icon { glyph, size, tone } => {
            let mut font = ctx.icon_font(*size);
            let side = (font.size * 1.25).round().min(max_width);
            if ctx.upright {
                font.size = font.size.min(side / 1.25);
            }
            let rect = RectF::new(0.0, 0.0, side, side);
            let op = DrawOp::Text { rect, text: glyph.to_string(), font, colour: ctx.colour(*tone), centre: true };
            Laid { width: side, height: side, ops: vec![op], hits: Vec::new() }
        }
        Node::Mark { mark, size } => {
            let side = ctx.icon_font(*size).size.min(max_width);
            let rect = RectF::new(0.0, 0.0, side, side);
            let op = |mark, tone| DrawOp::Mark { rect, mark, colour: ctx.colour(tone) };
            let mut ops = Vec::with_capacity(2);
            if *mark == Mark::Mochi {
                ops.push(op(Mark::MochiGlow, Tone::Accent));
            }
            ops.push(op(*mark, Tone::Normal));
            Laid { width: side, height: side, ops, hits: Vec::new() }
        }
        Node::AppIcon { icon, size } => {
            let side = size.min(max_width);
            let rect = RectF::new(0.0, 0.0, side, side);
            Laid { width: side, height: side, ops: vec![DrawOp::AppIcon { rect, icon: *icon }], hits: Vec::new() }
        }
        Node::Picture { picture, size, radius } => {
            let side = size.min(max_width);
            let rect = RectF::new(0.0, 0.0, side, side);
            let op = DrawOp::Picture { rect, radius: *radius, picture: picture.clone() };
            Laid { width: side, height: side, ops: vec![op], hits: Vec::new() }
        }
        Node::Ring { value, size, tone, content } => {
            let side = size.min(max_width);
            let width = (side / 10.0).round().clamp(2.0, 8.0);
            let ring = DrawOp::Ring {
                rect: RectF::new(0.0, 0.0, side, side),
                width,
                value: value.clamp(0.0, 1.0),
                colour: ctx.level_colour(*tone),
                track: ctx.theme.palette.text_muted.with_alpha(70),
            };
            let mut out = Laid { width: side, height: side, ops: vec![ring], hits: Vec::new() };
            // What is too wide gets smaller: a time must not lose its last digits.
            let room = (side - 4.0 * width).max(0.0);
            let mut inner = lay(content, f32::INFINITY, ctx);
            if inner.width > room {
                let font_size = ctx.theme.font_size * room / inner.width * 0.97;
                let theme = Theme { font_size, ..ctx.theme.clone() };
                inner = lay(content, room, &Ctx { theme: &theme, ..*ctx });
            }
            let (dx, dy) = ((side - inner.width) / 2.0, (side - inner.height) / 2.0);
            place(&mut out, inner, dx, dy);
            out
        }
        Node::Bars { size, playing, colour } => {
            let side = size.min(max_width);
            let rect = RectF::new(0.0, 0.0, side, side);
            let colour = match colour {
                Some(colour) if ctx.on_fill.is_none() => ctx.theme.palette.on_surface(*colour),
                _ => ctx.colour(if *playing { Tone::Accent } else { Tone::Muted }),
            };
            let op = DrawOp::Bars { rect, colour, moving: *playing && ctx.theme.motion };
            Laid { width: side, height: side, ops: vec![op], hits: Vec::new() }
        }
        Node::Glow { content, colour, centre: (x, y), reach } => {
            let mut out = lay(content, max_width, ctx);
            let rect = RectF::new(x - reach, y - reach, 2.0 * reach, 2.0 * reach);
            out.ops.push(DrawOp::Glow { rect, colour: soft(*colour, ctx.theme.palette.scheme), within: None });
            out
        }
        Node::Accented { content, colour } => {
            let theme = Theme { palette: ctx.theme.palette.with_accent(*colour), ..ctx.theme.clone() };
            lay(content, max_width, &Ctx { theme: &theme, ..*ctx })
        }
        Node::Row { children, gap } if ctx.upright => lay_row_or_stack(children, gap.unwrap_or(GAP), max_width, ctx),
        Node::Row { children, gap } => lay_row(children, gap.unwrap_or(GAP), max_width, ctx),
        Node::Wrap { children, gap } => lay_wrap(children, gap.unwrap_or(GAP), max_width, ctx),
        Node::Quiet { row, buttons, gap, rest, width } => {
            lay_quiet(row, buttons, rest.as_deref(), (*gap, *width), max_width, ctx)
        }
        Node::LeaveRoom { content, room } => lay(content, (max_width - room).max(0.0), ctx),
        Node::Column { children, gap, align } => {
            let align = if ctx.upright { Align::Centre } else { *align };
            lay_column(children, gap.unwrap_or(GAP), align, max_width, ctx)
        }
        Node::Group { content, style } => {
            let pad = group_pad(*style, max_width);
            let on_fill = match style {
                GroupStyle::Filled | GroupStyle::Disc(Tone::Accent) => Some(ctx.theme.palette.on_accent),
                _ => ctx.on_fill,
            };
            let inner = lay(content, max_width - 2.0 * pad, &Ctx { on_fill, ..*ctx });
            let width = inner.width + 2.0 * pad;
            let height = inner.height + 2.0 * pad;
            let mut out = Laid { width, height, ops: Vec::with_capacity(inner.ops.len() + 2), hits: Vec::new() };
            frame(&mut out, RectF::new(0.0, 0.0, width, height), *style, ctx);
            place(&mut out, inner, pad, pad);
            out
        }
        Node::Button { content, action, label, filled, on } => {
            let theme = ctx.theme;
            let inner_ctx = Ctx { on_fill: filled.then_some(theme.palette.on_accent).or(ctx.on_fill), ..*ctx };
            let inner = lay(content, (max_width - 2.0 * BUTTON_PAD).max(0.0), &inner_ctx);
            let width = (inner.width + 2.0 * BUTTON_PAD).min(max_width);
            let height = inner.height + BUTTON_PAD;
            let rect = RectF::new(0.0, 0.0, width, height);
            let mut ops = Vec::new();
            if *filled {
                ops.push(DrawOp::Fill { rect, radius: button_radius(theme), colour: theme.palette.accent });
            }
            let dx = (width - inner.width) / 2.0;
            let dy = (height - inner.height) / 2.0;
            ops.extend(inner.ops.into_iter().map(|op| op.offset(dx, dy)));
            let mut hits = vec![Hit {
                rect,
                target: HitTarget::Action(action.clone()),
                label: label.clone(),
                on: *on,
                drag: None,
                quiet: None,
            }];
            hits.extend(inner.hits.into_iter().map(|h| offset_hit(h, dx, dy)));
            Laid { width, height, ops, hits }
        }
        Node::Switch { on, action, label } => {
            let p = &ctx.theme.palette;
            let rect = RectF::new(0.0, 0.0, 38.0, 20.0);
            let (track, knob, x) =
                if *on { (p.accent, p.on_accent, rect.w - 17.0) } else { (p.text_muted.with_alpha(70), p.text, 3.0) };
            let knob = DrawOp::Fill { rect: RectF::new(x, 3.0, 14.0, 14.0), radius: 7.0, colour: knob };
            let ops = vec![DrawOp::Fill { rect, radius: 10.0, colour: track }, knob];
            let target = HitTarget::Action(action.clone());
            let hits = vec![Hit { rect, target, label: label.clone(), on: Some(*on), drag: None, quiet: None }];
            Laid { width: rect.w, height: rect.h, ops, hits }
        }
        Node::Slider { value, command, label, width, duration_ms, tone } => {
            let width = width.min(max_width);
            let value = value.clamp(0.0, 1.0);
            let thumb = (width / 2.0).min(7.0);
            let track = RectF::new(thumb, SLIDER_HEIGHT / 2.0 - 2.0, (width - 2.0 * thumb).max(0.0), 4.0);
            let palette = Palette { accent: ctx.level_colour(*tone), ..ctx.theme.palette };
            let ops = Vec::from(slider_ops(track, thumb, value, &palette));
            let rect = RectF::new(0.0, 0.0, width, SLIDER_HEIGHT);
            let target = HitTarget::Slider { track, command: command.clone(), value, duration_ms: *duration_ms };
            Laid {
                width,
                height: SLIDER_HEIGHT,
                ops,
                hits: vec![Hit { rect, target, label: label.clone(), on: None, drag: None, quiet: None }],
            }
        }
        Node::Input { value, placeholder, on_change, on_submit, label, width } => {
            let p = &ctx.theme.palette;
            let width = width.min(max_width);
            let font = ctx.text_font(TextSize::Body, false);
            let pad = BUTTON_PAD.min(width / 2.0);
            let inner = width - 2.0 * pad;
            let (shown, colour) = if value.is_empty() {
                (placeholder.clone(), p.text_muted)
            } else {
                (tail_that_fits(value, inner, &font, ctx.measure), p.text)
            };
            let (_, line) = ctx.measure.text(&shown, &font);
            let height = (line + BUTTON_PAD).ceil();
            let rect = RectF::new(0.0, 0.0, width, height);
            let radius = button_radius(ctx.theme);
            let mut ops = Vec::with_capacity(3);
            ops.push(DrawOp::Fill { rect, radius, colour: p.raised });
            ops.extend(DrawOp::border(rect, radius, ctx.theme));
            ops.push(DrawOp::Text {
                rect: RectF::new(pad, 0.0, inner, height),
                text: shown,
                font,
                colour,
                centre: false,
            });
            let target = HitTarget::Input {
                value: value.clone(),
                on_change: on_change.clone(),
                on_submit: on_submit.clone(),
                area: None,
            };
            let hit = Hit { rect, target, label: label.clone(), on: None, drag: None, quiet: None };
            Laid { width, height, ops, hits: vec![hit] }
        }
        Node::Area { value, placeholder, on_change, label, width, height, max } => {
            let p = &ctx.theme.palette;
            let rect = RectF::new(0.0, 0.0, width.min(max_width), *height);
            let radius = button_radius(ctx.theme);
            let mut ops = vec![DrawOp::Fill { rect, radius, colour: p.raised.with_alpha(20) }];
            ops.extend(DrawOp::border(rect, radius, ctx.theme));
            let shown = Editor::from(if value.is_empty() { placeholder.as_str() } else { value.as_str() });
            let font = ctx.text_font(TextSize::Body, false);
            let mut words = shown.draw_area(area::inside(rect), &font, ctx.theme, false, ctx.measure);
            if value.is_empty() {
                words.iter_mut().for_each(|op| {
                    if let DrawOp::Text { colour, .. } = op {
                        *colour = p.text_muted;
                    }
                });
            }
            ops.extend(words);
            let (value, on_change) = (value.clone(), on_change.clone());
            let target = HitTarget::Input { value, on_change, on_submit: None, area: Some(*max) };
            let hit = Hit { rect, target, label: label.clone(), on: None, drag: None, quiet: None };
            Laid { width: rect.w, height: rect.h, ops, hits: vec![hit] }
        }
        Node::Submit { content, label } => {
            let mut laid = lay(content, max_width, ctx);
            let rect = RectF::new(0.0, 0.0, laid.width, laid.height);
            let target = HitTarget::Submit;
            laid.hits = vec![Hit { rect, target, label: label.clone(), on: None, drag: None, quiet: None }];
            laid
        }
        Node::List(items) => lay_list(items, max_width, ctx),
        Node::Grid { columns, cells } => lay_grid(usize::from((*columns).max(1)), cells, max_width, ctx),
        Node::Drag { content, drag } => {
            let mut laid = lay(content, max_width, ctx);
            // The content's own hit (a button's comes first) is what the pointer drags.
            if let Some(hit) = laid.hits.first_mut() {
                hit.drag = Some(drag.clone());
            }
            laid
        }
        Node::Progress { value, width, tone } => {
            let p = &ctx.theme.palette;
            let width = width.min(max_width);
            let track = RectF::new(0.0, 0.0, width, PROGRESS_HEIGHT);
            let colour = ctx.level_colour(*tone);
            let ops = vec![
                DrawOp::Fill { rect: track, radius: 2.0, colour: p.text_muted.with_alpha(70) },
                DrawOp::Fill { rect: RectF { w: width * value.clamp(0.0, 1.0), ..track }, radius: 2.0, colour },
            ];
            Laid { width, height: PROGRESS_HEIGHT, ops, hits: Vec::new() }
        }
        Node::Item { content, key, label, state } => {
            let p = &ctx.theme.palette;
            let inner = lay(content, (max_width - 2.0 * ITEM_PAD).max(0.0), ctx);
            let width = (inner.width + 2.0 * ITEM_PAD).min(max_width);
            let height = inner.height + 2.0 * ITEM_PAD;
            let rect = RectF::new(0.0, 0.0, width, height);
            let mut ops = Vec::new();
            match state {
                ItemState::Plain => {}
                ItemState::Active => ops.push(DrawOp::Fill {
                    rect: rect.inset(1.0),
                    radius: button_radius(ctx.theme),
                    colour: p.accent.with_alpha(42),
                }),
                ItemState::Attention => {
                    ops.push(DrawOp::Fill { rect, radius: button_radius(ctx.theme), colour: p.warning.with_alpha(110) })
                }
            }
            let dx = ((width - inner.width) / 2.0).round();
            ops.extend(inner.ops.into_iter().map(|op| op.offset(dx, ITEM_PAD)));
            let mut hits = vec![Hit {
                rect,
                target: HitTarget::Item { key: key.clone() },
                label: label.clone(),
                on: None,
                drag: None,
                quiet: None,
            }];
            hits.extend(inner.hits.into_iter().map(|h| offset_hit(h, dx, ITEM_PAD)));
            Laid { width, height, ops, hits }
        }
        Node::Thumbnail { window, width, height } => {
            let width = width.min(max_width);
            let rect = RectF::new(0.0, 0.0, width, *height);
            Laid { width, height: *height, ops: vec![DrawOp::Thumbnail { rect, window: *window }], hits: Vec::new() }
        }
        Node::Badged { base, badge } => {
            let mut out = lay(base, max_width, ctx);
            let badge = lay(badge, max_width, ctx);
            // The badge's bottom-right corner sits on the base's; the size stays the base's.
            let (dx, dy) = ((out.width - badge.width).max(0.0), (out.height - badge.height).max(0.0));
            place(&mut out, badge, dx.round(), dy.round());
            out
        }
        Node::Spacer(size) => Laid { width: size.min(max_width), height: *size, ..Laid::default() },
    }
}

pub(crate) fn slider_ops(track: RectF, thumb: f32, value: f32, p: &Palette) -> [DrawOp; 5] {
    let filled = RectF { w: track.w * value, ..track };
    let knob = RectF::new(filled.right() - thumb, track.y + track.h / 2.0 - thumb, 2.0 * thumb, 2.0 * thumb);
    [
        DrawOp::Fill { rect: track, radius: 2.0, colour: p.text_muted.with_alpha(90) },
        DrawOp::Fill { rect: filled, radius: 2.0, colour: p.accent },
        DrawOp::Fill { rect: knob, radius: thumb, colour: p.text },
        DrawOp::Fill { rect: knob.inset(thumb * 0.3), radius: thumb * 0.7, colour: p.surface.with_alpha(255) },
        DrawOp::Fill { rect: knob.inset(thumb * 0.45), radius: thumb * 0.55, colour: p.accent },
    ]
}

fn button_radius(theme: &Theme) -> f32 {
    (theme.radius * 0.6).round()
}

/// The end of `text` that fits `width`, after an ellipsis when cut: a text field shows where typing happens.
fn tail_that_fits(text: &str, width: f32, font: &Font, measure: &dyn Measure) -> String {
    if measure.text(text, font).0 <= width {
        return text.to_string();
    }
    // Search UTF-8 boundaries instead of shaping every suffix of a long paste.
    let mut shown = String::from("…");
    let (mut lo, mut hi) = (0, text.len());
    while lo < hi {
        let mut mid = lo + (hi - lo) / 2;
        while !text.is_char_boundary(mid) {
            mid -= 1;
        }
        shown.truncate('…'.len_utf8());
        shown.push_str(&text[mid..]);
        if measure.text(&shown, font).0 <= width {
            hi = mid;
        } else {
            lo = mid + text[mid..].chars().next().unwrap().len_utf8();
        }
    }
    shown.truncate('…'.len_utf8());
    shown.push_str(&text[lo..]);
    shown
}

fn lay_text(text: &Text, max_width: f32, ctx: &Ctx) -> Laid {
    let font = if text.heading { Font::heading(ctx.theme, text.size) } else { ctx.text_font(text.size, text.bold) };
    let (natural, height) = ctx.measure.text(&text.text, &font);
    if ctx.upright && natural.ceil() > max_width {
        return lay_text_upright(text, font, (natural.ceil(), height.ceil()), max_width, ctx);
    }
    let width = natural.ceil().min(max_width).min(text.max_width.unwrap_or(f32::INFINITY));
    let height = height.ceil();
    let rect = RectF::new(0.0, 0.0, width, height);
    let mut ops = Vec::with_capacity(1);
    if text.shaded && ctx.theme.palette.scheme == Scheme::Light {
        let colour = ctx.theme.palette.text.with_alpha(SHADE);
        ops.push(DrawOp::Shade { rect, text: text.text.clone(), font: font.clone(), colour });
    }
    ops.push(DrawOp::Text { rect, text: text.text.clone(), font, colour: ctx.colour(text.tone), centre: false });
    Laid { width, height, ops, hits: Vec::new() }
}

/// Text of `natural` size that is wider than `max_width`, for a high and narrow place.
fn lay_text_upright(text: &Text, font: Font, natural: (f32, f32), max_width: f32, ctx: &Ctx) -> Laid {
    let colour = ctx.colour(text.tone);
    // All words in one size, with nothing cut.
    let words = |words: Vec<&str>| {
        let widest = words.iter().map(|word| ctx.measure.text(word, &font).0.ceil()).fold(1.0, f32::max);
        let share = max_width / widest;
        if share < LEAST_SHRINK {
            return None;
        }
        let font = Font { size: font.size * share.min(1.0), ..font.clone() };
        let lines = words.into_iter().map(|word| {
            let (width, height) = ctx.measure.text(word, &font);
            // Letters do not get narrower quite as evenly as the size.
            let (width, height) = (width.ceil(), height.ceil());
            let rect = RectF::new(0.0, 0.0, width, height);
            let op = DrawOp::Text { rect, text: word.to_string(), font: font.clone(), colour, centre: false };
            Laid { width, height, ops: vec![op], hits: Vec::new() }
        });
        Some(stack(lines.collect(), 0.0))
    };
    let split = || {
        let split: Vec<&str> = text.text.split_whitespace().collect();
        let breaks = text.max_width.is_none() && (2..=MOST_WORDS).contains(&split.len());
        breaks.then(|| words(split)).flatten()
    };
    if let Some(laid) = words(vec![text.text.as_str()]).or_else(split) {
        return laid;
    }
    let (length, line) = natural;
    let rect = RectF::new(0.0, 0.0, line, length.min(text.max_width.unwrap_or(MOST_TURNED)));
    let op = DrawOp::Turned { rect, text: text.text.clone(), font, colour };
    Laid { width: rect.w, height: rect.h, ops: vec![op], hits: Vec::new() }
}

fn offset_hit(hit: Hit, dx: f32, dy: f32) -> Hit {
    let target = match hit.target {
        HitTarget::Slider { track, command, value, duration_ms } => {
            HitTarget::Slider { track: track.offset(dx, dy), command, value, duration_ms }
        }
        other => other,
    };
    let quiet = hit.quiet.map(|quiet| quiet.offset(dx, dy));
    Hit { rect: hit.rect.offset(dx, dy), target, label: hit.label, on: hit.on, drag: hit.drag, quiet }
}

fn place(out: &mut Laid, child: Laid, dx: f32, dy: f32) {
    out.ops.extend(child.ops.into_iter().map(|op| op.offset(dx, dy)));
    out.hits.extend(child.hits.into_iter().map(|h| offset_hit(h, dx, dy)));
}

fn lay_row(children: &[Node], gap: f32, max_width: f32, ctx: &Ctx) -> Laid {
    let mut laid = Vec::with_capacity(children.len());
    let mut used = 0.0f32;
    for child in children {
        if used >= max_width {
            break;
        }
        let room = max_width - used;
        let child = lay(child, room, ctx);
        used += child.width + gap;
        laid.push(child);
    }
    let width = (used - gap).max(0.0).min(max_width);
    let height = laid.iter().map(|c| c.height).fold(0.0, f32::max);
    let mut out = Laid { width, height, ..Laid::default() };
    let mut x = 0.0;
    for child in laid {
        let (w, h) = (child.width, child.height);
        place(&mut out, child, x, ((height - h) / 2.0).round());
        x += w + gap;
    }
    out
}

/// A row in a high and narrow place: as it is while it fits, else with its children under each other.
fn lay_row_or_stack(children: &[Node], gap: f32, max_width: f32, ctx: &Ctx) -> Laid {
    let laid: Vec<Laid> = children.iter().map(|child| lay(child, max_width, ctx)).collect();
    let width = laid.iter().map(|child| child.width + gap).sum::<f32>() - gap;
    if width > max_width {
        return stack(laid, gap);
    }
    let height = laid.iter().map(|child| child.height).fold(0.0, f32::max);
    let mut out = Laid { width: width.max(0.0), height, ..Laid::default() };
    let mut x = 0.0;
    for child in laid {
        let (w, h) = (child.width, child.height);
        place(&mut out, child, x, ((height - h) / 2.0).round());
        x += w + gap;
    }
    out
}

/// What would have been a row with `gap`, under each other and centred. Half the gap keeps what belongs together
/// together: lines have room of their own above and below.
fn stack(children: Vec<Laid>, gap: f32) -> Laid {
    let gap = (gap / 2.0).round();
    let width = children.iter().map(|child| child.width).fold(0.0, f32::max);
    let mut out = Laid { width, ..Laid::default() };
    for (index, child) in children.into_iter().enumerate() {
        let (w, h) = (child.width, child.height);
        let y = if index == 0 { 0.0 } else { out.height + gap };
        place(&mut out, child, ((width - w) / 2.0).round(), y);
        out.height = y + h;
    }
    out
}

fn lay_wrap(children: &[Node], gap: f32, max_width: f32, ctx: &Ctx) -> Laid {
    let mut lines: Vec<Vec<Laid>> = vec![Vec::new()];
    let mut used = 0.0f32;
    for child in children {
        let child = lay(child, max_width, ctx);
        let line = lines.last_mut().expect("a line");
        if !line.is_empty() && used + gap + child.width > max_width {
            used = child.width;
            lines.push(vec![child]);
        } else {
            used += if line.is_empty() { child.width } else { gap + child.width };
            line.push(child);
        }
    }
    let mut out = Laid::default();
    let mut y = 0.0;
    for (n, line) in lines.into_iter().enumerate() {
        if n > 0 {
            y += gap;
        }
        let height = line.iter().map(|c| c.height).fold(0.0, f32::max);
        let mut x = 0.0f32;
        for child in line {
            let (w, h) = (child.width, child.height);
            place(&mut out, child, x, y + ((height - h) / 2.0).round());
            x += w + gap;
        }
        out.width = out.width.max((x - gap).max(0.0));
        y += height;
    }
    out.height = y;
    out
}

fn lay_quiet(
    row: &Node,
    buttons: &Node,
    rest: Option<&Node>,
    (gap, across): (f32, Option<f32>),
    max_width: f32,
    ctx: &Ctx,
) -> Laid {
    let (row, mut buttons) = (lay(row, max_width, ctx), lay(buttons, max_width, ctx));
    let rest = rest.map_or_else(Laid::default, |rest| lay(rest, max_width, ctx));
    // Without a pointer the buttons always show, and the text beside them.
    let beside = if ctx.theme.touch && !rest.ops.is_empty() { rest.width + GAP } else { 0.0 };
    let end = (buttons.width + beside).max(rest.width);
    let below = row.width + gap + end > max_width;
    let line = buttons.height.max(rest.height);
    let (width, height) = if below {
        (row.width.max(end), row.height + gap + line)
    } else {
        let width = row.width + gap + end;
        (width.max(across.unwrap_or(0.0).min(max_width)), row.height.max(line))
    };
    let y = |child: &Laid| {
        if below { row.height + gap } else { ((height - child.height) / 2.0).round() }
    };
    let at = (if below { beside } else { width - buttons.width }, y(&buttons));
    let rest_x = match (below, beside > 0.0) {
        (true, _) => 0.0,
        (false, true) => at.0 - beside,
        (false, false) => width - rest.width,
    };
    let rest_at = (rest_x, y(&rest));
    let quiet = Quiet {
        row: RectF::new(0.0, 0.0, width, height),
        buttons: RectF::new(at.0, at.1, buttons.width, buttons.height),
        rest: (!rest.ops.is_empty()).then(|| RectF::new(rest_at.0, rest_at.1, rest.width, rest.height)),
    };
    for hit in &mut buttons.hits {
        // `place` moves it with the hit.
        hit.quiet = Some(quiet.offset(-at.0, -at.1));
    }
    let mut out = Laid { width, height, ..Laid::default() };
    let y = if below { 0.0 } else { ((height - row.height) / 2.0).round() };
    place(&mut out, row, 0.0, y);
    place(&mut out, rest, rest_at.0, rest_at.1);
    place(&mut out, buttons, at.0, at.1);
    out
}

fn group_pad(style: GroupStyle, max_width: f32) -> f32 {
    let pad: f32 = match style {
        GroupStyle::Card => 10.0,
        GroupStyle::Segments => 3.0,
        GroupStyle::Tile(_) => 6.0,
        GroupStyle::Raised | GroupStyle::Cell | GroupStyle::Filled | GroupStyle::Pill | GroupStyle::Disc(_) => 0.0,
    };
    pad.min(max_width / 2.0)
}

fn frame(out: &mut Laid, rect: RectF, style: GroupStyle, ctx: &Ctx) {
    let theme = ctx.theme;
    let p = theme.palette;
    let (radius, colour) = match style {
        // Without an outline the fill alone has to set a card apart.
        GroupStyle::Card if theme.border_width == 0.0 => (button_radius(theme), p.raised.with_alpha(20)),
        GroupStyle::Card => (theme.radius * 1.2, p.raised.with_alpha(10)),
        GroupStyle::Segments => (theme.radius * 0.9, p.raised.with_alpha(16)),
        GroupStyle::Cell => (button_radius(theme), p.raised.with_alpha(20)),
        GroupStyle::Filled => (button_radius(theme), p.accent),
        GroupStyle::Raised => (button_radius(theme), p.raised),
        GroupStyle::Tile(tone) => (theme.radius, ctx.colour(tone).with_alpha(28)),
        GroupStyle::Pill => (rect.w.min(rect.h) / 2.0, p.raised.with_alpha(34)),
        GroupStyle::Disc(tone) => (rect.w.min(rect.h) / 2.0, ctx.colour(tone)),
    };
    out.ops.push(DrawOp::Fill { rect, radius, colour });
    if matches!(style, GroupStyle::Card | GroupStyle::Segments) {
        out.ops.extend(DrawOp::border(rect, radius, theme));
    }
}

fn lay_column(children: &[Node], gap: f32, align: Align, max_width: f32, ctx: &Ctx) -> Laid {
    // Defer card frames until the widest sibling is known; keep the contents at their natural size.
    let mut width = 0.0_f32;
    let mut laid = Vec::with_capacity(children.len());
    for node in children {
        let (child, pad) = if let Node::Group { style: GroupStyle::Card, content } = node {
            let pad = group_pad(GroupStyle::Card, max_width);
            (lay(content, max_width - 2.0 * pad, ctx), pad)
        } else {
            (lay(node, max_width, ctx), 0.0)
        };
        width = width.max(child.width + 2.0 * pad);
        laid.push((child, pad));
    }
    let mut out = Laid { width, ..Laid::default() };
    for (index, (child, pad)) in laid.into_iter().enumerate() {
        let y = if index == 0 { 0.0 } else { out.height + gap };
        let x = match align {
            Align::Start => pad,
            Align::Centre => ((width - child.width) / 2.0).round(),
            Align::End => width - child.width - pad,
        };
        let height = child.height + 2.0 * pad;
        if pad > 0.0 {
            frame(&mut out, RectF::new(0.0, y, width, height), GroupStyle::Card, ctx);
        }
        place(&mut out, child, x, y + pad);
        out.height = y + height;
    }
    out
}

fn lay_list(items: &[ListItem], max_width: f32, ctx: &Ctx) -> Laid {
    let inner_max = (max_width - 2.0 * BUTTON_PAD).max(0.0);
    let laid: Vec<Laid> = items.iter().map(|i| lay(&i.content, inner_max, ctx)).collect();
    let width = (laid.iter().map(|c| c.width).fold(0.0, f32::max) + 2.0 * BUTTON_PAD).min(max_width);
    let mut out = Laid { width, ..Laid::default() };
    let mut y = 0.0;
    for (item, child) in items.iter().zip(laid) {
        let height = child.height + BUTTON_PAD;
        let rect = RectF::new(0.0, y, width, height);
        if item.selected {
            let p = ctx.theme.palette;
            out.ops.push(DrawOp::Fill { rect, radius: button_radius(ctx.theme), colour: p.accent.with_alpha(30) });
            let marker = RectF::new(0.0, y + height * 0.24, width.min(3.0), height * 0.52);
            out.ops.push(DrawOp::Fill { rect: marker, radius: 1.5, colour: p.accent });
        }
        if let Some(action) = &item.action {
            out.hits.push(Hit {
                rect,
                target: HitTarget::Action(action.clone()),
                label: item.label.clone(),
                on: Some(item.selected),
                drag: None,
                quiet: None,
            });
        }
        let dy = y + (height - child.height) / 2.0;
        place(&mut out, child, BUTTON_PAD, dy.round());
        y += height;
    }
    out.height = y;
    out
}

fn lay_grid(columns: usize, cells: &[Node], max_width: f32, ctx: &Ctx) -> Laid {
    let gap = GAP / 2.0;
    let cell_max = ((max_width - gap * (columns - 1) as f32) / columns as f32).max(0.0);
    let laid: Vec<Laid> = cells.iter().map(|c| lay(c, cell_max, ctx)).collect();
    let cell_w = laid.iter().map(|c| c.width).fold(0.0, f32::max);
    let cell_h = laid.iter().map(|c| c.height).fold(0.0, f32::max);
    let rows = laid.len().div_ceil(columns);
    let width = if laid.is_empty() { 0.0 } else { cell_w * columns as f32 + gap * (columns - 1) as f32 };
    let height = if rows == 0 { 0.0 } else { cell_h * rows as f32 + gap * (rows - 1) as f32 };
    let mut out = Laid { width, height, ..Laid::default() };
    for (i, child) in laid.into_iter().enumerate() {
        let (row, col) = (i / columns, i % columns);
        let x = col as f32 * (cell_w + gap) + ((cell_w - child.width) / 2.0).round();
        let y = row as f32 * (cell_h + gap) + ((cell_h - child.height) / 2.0).round();
        place(&mut out, child, x, y);
    }
    out
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use mochi_core::command::Action;

    /// Every character is half the font size wide; lines are 1.3 times the size tall.
    pub struct FixedMeasure;

    impl Measure for FixedMeasure {
        fn text(&self, text: &str, font: &Font) -> (f32, f32) {
            (text.chars().count() as f32 * font.size * 0.5, font.size * 1.3)
        }
    }

    #[test]
    fn light_goes_under_what_came_before_it_and_bars_stop_without_motion() {
        let lit = Node::Glow {
            content: Box::new(Node::Bars { size: 12.0, playing: true, colour: None }),
            colour: Rgba::rgb(240, 120, 0).with_alpha(150),
            centre: (5.0, 5.0),
            reach: 50.0,
        };
        let above = Node::text("above").into();
        let node = Node::Column { children: vec![above, lit], gap: Some(0.0), align: Align::Start };
        for motion in [true, false] {
            let laid = layout(&node, 300.0, &Theme { motion, ..Theme::default() }, &FixedMeasure);
            let DrawOp::Glow { rect, colour, .. } = laid.ops[0] else { panic!("{:?} is first", laid.ops[0]) };
            assert_eq!((rect.x, rect.w), (-45.0, 100.0));
            let unlit = layout(&Node::text("above").into(), 300.0, &Theme::default(), &FixedMeasure);
            assert_eq!((laid.width, laid.height), (unlit.width, unlit.height + 12.0), "light takes no room");
            assert_eq!(colour, Rgba::rgb(160, 80, 0).with_alpha(150), "dimmed for the text on it, its hue kept");
            assert!(laid.ops.iter().any(|op| matches!(op, DrawOp::Bars { moving, .. } if *moving == motion)));
        }
        assert_eq!(soft(Rgba::rgb(0, 0, 0), Scheme::Dark), Rgba::rgb(0, 0, 0));
    }

    #[test]
    fn a_time_too_wide_for_its_ring_gets_smaller_instead_of_cut() {
        let ring = |time: &str| Node::Ring {
            value: 0.5,
            size: 128.0,
            tone: Tone::Normal,
            content: Box::new(Node::text(time).size(TextSize::Display).into()),
        };
        let size = |time: &str| {
            let laid = run(&ring(time), 300.0);
            let DrawOp::Text { rect, font, .. } = &laid.ops[1] else { panic!("{:?}", laid.ops[1]) };
            assert!(rect.w <= 96.0 && rect.x >= 16.0, "{time}: {rect:?}");
            let natural = FixedMeasure.text(time, font).0;
            assert!(natural <= rect.w, "{time} is {natural} wide in {rect:?}");
            font.size
        };
        assert!(size("1:04:32") < size("4:32"));
        size("100:04:32");
    }

    #[test]
    fn only_a_light_panel_shades_a_pale_emoji() {
        let laid = |scheme| {
            let palette = mochi_glaze::Palette::new(scheme, Rgba::rgb(0, 100, 200));
            let theme = Theme { palette, ..Theme::default() };
            layout(&Node::text("\u{2601}\u{FE0F}").shaded().into(), 100.0, &theme, &FixedMeasure)
        };
        assert_eq!(laid(Scheme::Dark).ops.len(), 1);
        let light = laid(Scheme::Light).ops;
        let [DrawOp::Shade { rect, .. }, DrawOp::Text { rect: over, .. }] = &light[..] else { panic!("{light:?}") };
        assert_eq!(rect, over);
    }

    #[test]
    fn a_ring_goes_around_its_content_and_never_past_full() {
        let ring = |value| Node::Ring {
            value,
            size: 40.0,
            tone: Tone::Normal,
            content: Box::new(Node::icon_sized('x', TextSize::Caption, Tone::Muted)),
        };
        for (value, shown) in [(-1.0, 0.0), (0.25, 0.25), (7.0, 1.0)] {
            let laid = run(&ring(value), 300.0);
            let DrawOp::Ring { rect, value, .. } = laid.ops[0] else { panic!("{:?}", laid.ops[0]) };
            assert_eq!((rect.w, laid.height, value), (40.0, 40.0, shown));
            let icon = text_rects(&laid)[0];
            assert_eq!((icon.x + icon.w / 2.0, icon.y + icon.h / 2.0), (20.0, 20.0));
        }
    }

    #[test]
    fn the_wash_stays_in_its_panel_and_is_as_bright_from_a_dark_wallpaper() {
        let panel = RectF::new(4.0, 4.0, 200.0, 28.0);
        let light = |wash| DrawOp::wash(panel, 14.0, &Theme { wash, ..Theme::default() });
        assert!(light(None).is_empty());
        let (dark, bright) = (Rgba::rgb(10, 30, 40), Rgba::rgb(60, 180, 240));
        let ops = light(Some([dark, bright]));
        let colours: Vec<_> = ops
            .iter()
            .map(|op| {
                let DrawOp::Glow { colour, within, .. } = op else { panic!("{op:?}") };
                assert_eq!(*within, Some((panel, 14.0)));
                colour.with_alpha(255)
            })
            .collect();
        assert_eq!(colours, [Rgba::rgb(40, 120, 160); 2]);
        assert_eq!(light(Some([Rgba::rgb(0, 0, 0); 2])).len(), 2, "a black wallpaper gives no colour, and no error");
    }

    #[test]
    fn decorative_borders_stay_inside_and_can_be_removed_without_losing_focus() {
        let field = Node::input("query", "Search", "search", 100.0);
        let mut theme = Theme { border_width: 4.0, ..Theme::default() };
        let draw = |theme: &Theme| layout(&field, 100.0, theme, &FixedMeasure);
        let bordered = draw(&theme);
        let edge = bordered.ops.iter().find_map(|op| match op {
            DrawOp::Stroke { rect, width, colour, .. } => Some((*rect, *width, *colour)),
            _ => None,
        });
        let (rect, width, colour) = edge.unwrap();
        assert_eq!((rect.x, rect.right(), width, colour), (2.0, 98.0, 4.0, theme.palette.border));
        theme.border_width = 0.0;
        let plain = draw(&theme);
        assert_eq!(plain.hits, bordered.hits);
        assert!(!plain.ops.iter().any(|op| matches!(op, DrawOp::Stroke { .. })));
        let focused = crate::controls::draw(&plain, None, None, Some(0), (0.0, 0.0), 5.0, &theme);
        assert!(focused.iter().any(|op| matches!(op, DrawOp::Stroke { colour, .. } if *colour == theme.palette.focus)));
        theme.border_width = 1.0;
        theme.palette.border.a = 0;
        assert!(!draw(&theme).ops.iter().any(|op| matches!(op, DrawOp::Stroke { .. })));
    }

    fn run(node: &Node, max_width: f32) -> Laid {
        layout(node, max_width, &Theme::default(), &FixedMeasure)
    }

    fn text_rects(laid: &Laid) -> Vec<RectF> {
        laid.ops.iter().filter_map(|op| if let DrawOp::Text { rect, .. } = op { Some(*rect) } else { None }).collect()
    }

    fn upright(node: &Node, max_width: f32) -> Laid {
        layout_upright(node, max_width, &Theme::default(), &FixedMeasure)
    }

    #[test]
    fn upright_rows_stack_however_deep_they_are() {
        let label = |text: &str| Node::Row {
            children: vec![Node::icon(crate::glyph::BELL), Node::text(text).into()],
            gap: Some(6.0),
        };
        let icon = upright(&Node::icon(crate::glyph::BELL), 200.0);
        let laid = upright(&Node::Row { children: vec![label("ab"), label("cd")], gap: Some(14.0) }, icon.width + 4.0);
        assert_eq!(laid.ops.len(), 4);
        let rects: Vec<RectF> = laid.ops.iter().map(DrawOp::rect).collect();
        assert!(rects.windows(2).all(|pair| pair[1].y >= pair[0].bottom()), "{rects:?}");
        let gaps: Vec<f32> = rects.windows(2).map(|pair| pair[1].y - pair[0].bottom()).collect();
        assert_eq!(gaps, [3.0, 7.0, 3.0], "a label's own parts stay closer together");
        // A row in it that fits stays one; the outer one still stacks.
        let laid = upright(&Node::Row { children: vec![label("ab"), label("cd")], gap: Some(14.0) }, 200.0);
        let rects: Vec<RectF> = laid.ops.iter().map(DrawOp::rect).collect();
        assert!(rects[1].x > rects[0].right() && rects[2].y > rects[0].bottom(), "{rects:?}");
    }

    #[test]
    fn upright_text_shrinks_breaks_or_turns_but_is_not_cut() {
        let natural = |text: &str| run(&Node::text(text).into(), 1000.0).width;
        let shown = |text: Text, width: f32| upright(&text.into(), width).ops;
        // A little too wide.
        let ops = shown(Node::text("100%"), natural("100%") * 0.8);
        assert!(matches!(&ops[..], [DrawOp::Text { text, .. }] if text == "100%"), "{ops:?}");
        assert!(ops[0].rect().w <= natural("100%") * 0.8 + 1.0);
        // Far too wide, but not its words.
        let ops = shown(Node::text("10:41 PM"), natural("10:41"));
        let words: Vec<_> =
            ops.iter().map(|op| if let DrawOp::Text { text, .. } = op { text.as_str() } else { "" }).collect();
        assert_eq!(words, ["10:41", "PM"]);
        // One long word, and a title, which never breaks.
        for text in [Node::text("12/29/2026"), Node::text("My file").max_width(280.0)] {
            let long = natural(&text.text);
            let ops = shown(text, 26.0);
            let [DrawOp::Turned { rect, .. }] = &ops[..] else { panic!("{ops:?}") };
            assert!(rect.h == long && rect.w <= 26.0, "{rect:?}");
        }
        let ops = shown(Node::text("word ".repeat(80)).max_width(150.0), 26.0);
        assert_eq!(ops[0].rect().h, 150.0, "as long as it gets in a row");
    }

    #[test]
    fn grouped_slider_uses_the_visible_track_for_pointer_input() {
        let slider = Node::Slider {
            value: 0.5,
            command: "audio.volume".into(),
            label: "Volume".into(),
            width: 220.0,
            duration_ms: None,
            tone: Tone::Normal,
        };
        let laid = run(&Node::card(slider), 160.0);
        let hit = laid.hit_at(80.0, laid.height / 2.0).unwrap().1;
        assert_eq!(
            crate::controls::action(hit, Some(80.0), 0.0),
            Some(Action::Command(mochi_core::command::Invocation::parse("audio.volume 0.500")))
        );
        assert!(laid.hit_at(1.0, laid.height / 2.0).is_none());
    }

    #[test]
    fn items_are_hits_with_their_key_around_their_content() {
        let icon = Node::AppIcon { icon: mochi_core::events::IconRef::borrowed(1), size: 20.0 };
        let badge = Node::AppIcon { icon: mochi_core::events::IconRef::borrowed(2), size: 10.0 };
        let content = Node::Badged { base: Box::new(icon), badge: Box::new(badge) };
        let row = Node::row([
            Node::item(content, "code", "Code", ItemState::Active),
            Node::item(Node::Thumbnail { window: 7, width: 40.0, height: 30.0 }, "term", "Terminal", ItemState::Plain),
        ]);
        let laid = run(&row, 500.0);
        let keys: Vec<&str> = laid.hits.iter().filter_map(crate::controls::item_key).collect();
        assert_eq!(keys, ["code", "term"]);
        let first = laid.hits[0].rect;
        assert_eq!((first.w, first.h), (20.0 + 2.0 * ITEM_PAD, 20.0 + 2.0 * ITEM_PAD));
        let icons: Vec<RectF> = laid
            .ops
            .iter()
            .filter_map(|op| if let DrawOp::AppIcon { rect, .. } = op { Some(*rect) } else { None })
            .collect();
        // The badge sits in the icon's bottom-right corner.
        assert_eq!((icons[1].right(), icons[1].bottom()), (icons[0].right(), icons[0].bottom()));
        // The active item is tinted; the thumbnail box is where Windows draws.
        assert!(matches!(laid.ops[0], DrawOp::Fill { rect, .. }
            if rect.contains(icons[0].x, icons[0].y) && rect.right() <= first.right() && rect.bottom() <= first.bottom()));
        let thumb = laid
            .ops
            .iter()
            .find_map(|op| if let DrawOp::Thumbnail { rect, window } = op { Some((*rect, *window)) } else { None });
        let (rect, window) = thumb.expect("a thumbnail");
        assert_eq!((window, rect.w, rect.h), (7, 40.0, 30.0));
        assert!(laid.hits[1].rect.contains(rect.x + 1.0, rect.y + 1.0));
    }

    #[test]
    fn text_takes_its_natural_size_and_is_capped() {
        let laid = run(&Node::text("abcd").into(), 500.0);
        assert_eq!((laid.width, laid.height), (26.0, 17.0));
        assert_eq!(run(&Node::text("abcd").into(), 10.0).width, 10.0);
        assert_eq!(run(&Node::text("abcd").max_width(20.0).into(), 500.0).width, 20.0);
    }

    #[test]
    fn rows_centre_children_vertically_and_respect_the_width() {
        let row = Node::row([Node::icon('x'), Node::text("abcdefgh").into()]);
        let laid = run(&row, 500.0);
        let rects = text_rects(&laid);
        let (icon, text) = (rects[0], rects[1]);
        assert_eq!(icon.y + icon.h / 2.0, laid.height / 2.0);
        assert_eq!(text.x, icon.w + GAP);
        assert!((text.y + text.h / 2.0 - laid.height / 2.0).abs() <= 0.5);

        let narrow = run(&row, 40.0);
        assert!(narrow.width <= 40.0);
        assert!(text_rects(&narrow).iter().all(|r| r.right() <= 40.0));
    }

    #[test]
    fn overflowing_rows_do_not_leave_invisible_focus_targets() {
        let row = Node::row([Node::text("long title").into(), Node::icon_button('x', "Remove", Action::command("x"))]);
        let laid = run(&row, 40.0);
        assert!(laid.hits.is_empty());
    }

    #[test]
    fn narrow_fields_show_the_end_of_unicode_text() {
        let field = Node::input("abcdef日本語", "Search", "search", 100.0);
        let laid = run(&field, 2.0 * BUTTON_PAD + 3.0 * 6.5);
        assert!(laid.ops.iter().any(|op| matches!(op, DrawOp::Text { text, .. } if text == "…本語")));
    }

    #[test]
    fn wraps_go_on_in_a_new_line_when_full() {
        let word = || Node::from(Node::text("abcd"));
        let wrap = Node::Wrap { children: vec![word(), word(), word()], gap: Some(4.0) };
        let laid = run(&wrap, 60.0);
        let rects = text_rects(&laid);
        assert_eq!((rects[0].y, rects[1].x, rects[1].y), (0.0, 30.0, 0.0));
        assert_eq!((rects[2].x, rects[2].y), (0.0, 21.0), "the third goes under the first");
        assert_eq!((laid.width, laid.height), (56.0, 38.0));
        assert_eq!(run(&wrap, 500.0).height, 17.0, "one line when there is room");
    }

    #[test]
    fn tabs_never_push_out_what_comes_after_them() {
        let tab = || Node::button(Node::text("abc").into(), "Tab", Action::command("a"));
        let tabs = Node::Wrap { children: vec![tab(), tab(), tab()], gap: Some(0.0) };
        let row = |tabs| Node::Row {
            children: vec![tabs, Node::button(Node::text("x").into(), "Close", Action::command("b"))],
            gap: Some(0.0),
        };
        let one = run(&tab(), 500.0).width;
        let hits = |node: &Node| run(node, one * 3.0).hits.len();
        assert_eq!(hits(&row(tabs.clone())), 3, "without room left there is none for the last");
        assert_eq!(hits(&row(Node::LeaveRoom { content: Box::new(tabs), room: one })), 4);
    }

    #[test]
    fn columns_stack_and_align() {
        let column = Node::Column {
            children: vec![Node::text("a").into(), Node::text("abcdef").into()],
            gap: Some(4.0),
            align: Align::End,
        };
        let laid = run(&column, 500.0);
        let rects = text_rects(&laid);
        assert_eq!(rects[1].y, rects[0].h + 4.0);
        assert_eq!(rects[0].right(), laid.width);
        assert_eq!(laid.height, rects[0].h + 4.0 + rects[1].h);
    }

    #[test]
    fn buttons_and_list_items_are_hits_in_order() {
        let node = Node::column([
            Node::icon_button('p', "Play", Action::command("media.play_pause")),
            Node::List(vec![
                ListItem {
                    content: Node::text("Lock").into(),
                    action: Some(Action::command("power.lock")),
                    label: "Lock".into(),
                    selected: false,
                },
                ListItem { content: Node::text("Header").into(), action: None, label: String::new(), selected: true },
                ListItem {
                    content: Node::text("Sleep").into(),
                    action: Some(Action::command("power.sleep")),
                    label: "Sleep".into(),
                    selected: false,
                },
            ]),
        ]);
        let laid = run(&node, 300.0);
        let labels: Vec<&str> = laid.hits.iter().map(|h| h.label.as_str()).collect();
        assert_eq!(labels, ["Play", "Lock", "Sleep"]);
        assert!(laid.hits[1].rect.bottom() <= laid.hits[2].rect.y);
        let (i, hit) = laid.hit_at(laid.hits[2].rect.x + 1.0, laid.hits[2].rect.y + 1.0).unwrap();
        assert_eq!((i, hit.label.as_str()), (2, "Sleep"));
        // The selected item gets a highlight; the others do not.
        for op in &laid.ops {
            if let DrawOp::Text { text, rect, .. } = op {
                let highlighted = laid.ops.iter().any(
                    |op| matches!(op, DrawOp::Fill { rect: fill, .. } if fill.contains(rect.x, rect.y + rect.h / 2.0)),
                );
                assert_eq!(highlighted, text == "Header", "{text}");
            }
        }
    }

    #[test]
    fn a_button_inside_another_takes_its_own_clicks() {
        let copy = Node::button(Node::text("482913").into(), "Copy", Action::command("text.copy"));
        let node = Node::button(Node::row([Node::text("Mail").into(), copy]), "Open", Action::command("blob.open"));
        let laid = run(&node, 300.0);
        let [outer, inner] = [&laid.hits[0], &laid.hits[1]];
        assert_eq!((outer.label.as_str(), inner.label.as_str()), ("Open", "Copy"));
        assert_eq!(laid.hit_at(inner.rect.x + 1.0, inner.rect.y + 1.0).unwrap().1.label, "Copy");
        assert_eq!(laid.hit_at(outer.rect.x + 1.0, outer.rect.y + 1.0).unwrap().1.label, "Open");
    }

    #[test]
    fn filled_buttons_use_the_accent_and_its_text_colour() {
        let theme = Theme::default();
        let node = Node::Button {
            content: Box::new(Node::text("Go").into()),
            action: Action::command("mochi.quit"),
            label: "Go".into(),
            filled: true,
            on: None,
        };
        let laid = run(&node, 300.0);
        assert!(matches!(laid.ops[0], DrawOp::Fill { colour, .. } if colour == theme.palette.accent));
        assert!(matches!(&laid.ops[1], DrawOp::Text { colour, .. } if *colour == theme.palette.on_accent));
    }

    #[test]
    fn draggable_buttons_carry_their_drag() {
        use mochi_core::drag::{Carried, Drag};
        let drag = Drag { items: vec![Carried::Text("hello".into())], moves: false, after: None };
        let button = Node::button(Node::text("hello").into(), "Copy hello", Action::command("pocket.copy"));
        let plain = run(&button, 300.0);
        let laid = run(&Node::row([button.clone().draggable(drag.clone()), button]), 300.0);
        assert_eq!(laid.hits.len(), 2);
        assert_eq!(laid.hits[0].drag, Some(drag));
        assert_eq!(laid.hits[1].drag, None);
        assert_eq!(laid.hits[0].rect, plain.hits[0].rect, "dragging changes nothing about how it looks");
    }

    #[test]
    fn grid_cells_share_one_width() {
        let cells: Vec<Node> = (1..=10).map(|d| Node::text(d.to_string()).into()).collect();
        let laid = run(&Node::Grid { columns: 7, cells }, 400.0);
        let rects = text_rects(&laid);
        assert_eq!(rects.len(), 10);
        assert_eq!(rects[7].y, rects[0].h + 3.0, "second row below the first, half a gap apart");
        let pitch = rects[1].x - rects[0].x;
        assert!((rects[2].x - rects[1].x - pitch).abs() <= 1.0, "cells keep a steady pitch for the narrow digits");
    }

    #[test]
    fn slider_hit_carries_its_track() {
        let node = Node::Slider {
            value: 0.25,
            command: "media.seek".into(),
            label: "Position".into(),
            width: 200.0,
            duration_ms: Some(120_000),
            tone: Tone::Normal,
        };
        let laid = run(&node, 500.0);
        let HitTarget::Slider { track, command, value, .. } = &laid.hits[0].target else { panic!("slider hit") };
        assert_eq!((command.as_str(), *value), ("media.seek", 0.25));
        assert_eq!(track.w, 200.0 - 14.0);
        assert_eq!(laid.height, SLIDER_HEIGHT);
    }
}
