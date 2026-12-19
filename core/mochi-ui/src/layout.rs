//! Layout: turns a `Node` tree into a draw list and hit regions, in DIPs, given a theme and a text measurer.
//!
//! Every element takes its natural size, never wider than the width it is offered. Rows centre their children
//! vertically; text that does not fit is cut with an ellipsis by the painter.

use mochi_glaze::{Rgba, TextSize, Theme};

use crate::draw::{DrawOp, Font, Hit, HitTarget, Laid, Measure, RectF};
use crate::node::{Align, ItemState, ListItem, Node, Text, Tone};

/// Padding inside buttons and list items, DIPs.
pub const BUTTON_PAD: f32 = 8.0;
/// Padding around an item's content, DIPs: small, so a row of icons stays inside a Bar.
pub const ITEM_PAD: f32 = 3.0;
pub const SLIDER_HEIGHT: f32 = 20.0;
pub const PROGRESS_HEIGHT: f32 = 4.0;

struct Ctx<'a> {
    theme: &'a Theme,
    measure: &'a dyn Measure,
    /// Text colour override inside accent-filled buttons.
    on_fill: Option<Rgba>,
}

/// Lays `node` out at its natural size, never wider than `max_width`.
pub fn layout(node: &Node, max_width: f32, theme: &Theme, measure: &dyn Measure) -> Laid {
    lay(node, max_width.max(0.0), &Ctx { theme, measure, on_fill: None })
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
        }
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
            let font = ctx.icon_font(*size);
            let side = (font.size * 1.25).round().min(max_width);
            let rect = RectF::new(0.0, 0.0, side, side);
            let op = DrawOp::Text { rect, text: glyph.to_string(), font, colour: ctx.colour(*tone), centre: true };
            Laid { width: side, height: side, ops: vec![op], hits: Vec::new() }
        }
        Node::AppIcon { icon, size } => {
            let side = size.min(max_width);
            let rect = RectF::new(0.0, 0.0, side, side);
            Laid { width: side, height: side, ops: vec![DrawOp::AppIcon { rect, icon: *icon }], hits: Vec::new() }
        }
        Node::Row { children, gap } => lay_row(children, gap.unwrap_or(ctx.theme.gap), max_width, ctx),
        Node::Wrap { children, gap } => lay_wrap(children, gap.unwrap_or(ctx.theme.gap), max_width, ctx),
        Node::Column { children, gap, align } => {
            lay_column(children, gap.unwrap_or(ctx.theme.gap), *align, max_width, ctx)
        }
        Node::Button { content, action, label, filled } => {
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
            let mut hits =
                vec![Hit { rect, target: HitTarget::Action(action.clone()), label: label.clone(), drag: None }];
            hits.extend(inner.hits.into_iter().map(|h| offset_hit(h, dx, dy)));
            Laid { width, height, ops, hits }
        }
        Node::Slider { value, command, label, width } => {
            let p = &ctx.theme.palette;
            let width = width.min(max_width);
            let value = value.clamp(0.0, 1.0);
            let thumb = 7.0;
            let track = RectF::new(thumb, SLIDER_HEIGHT / 2.0 - 2.0, (width - 2.0 * thumb).max(0.0), 4.0);
            let filled = RectF { w: track.w * value, ..track };
            let centre_x = track.x + filled.w;
            let ops = vec![
                DrawOp::Fill { rect: track, radius: 2.0, colour: p.text_muted.with_alpha(90) },
                DrawOp::Fill { rect: filled, radius: 2.0, colour: p.accent },
                DrawOp::Fill {
                    rect: RectF::new(centre_x - thumb, SLIDER_HEIGHT / 2.0 - thumb, 2.0 * thumb, 2.0 * thumb),
                    radius: thumb,
                    colour: p.accent,
                },
            ];
            let rect = RectF::new(0.0, 0.0, width, SLIDER_HEIGHT);
            let target = HitTarget::Slider { track, command: command.clone(), value };
            Laid {
                width,
                height: SLIDER_HEIGHT,
                ops,
                hits: vec![Hit { rect, target, label: label.clone(), drag: None }],
            }
        }
        Node::Input { value, placeholder, on_change, on_submit, label, width } => {
            let p = &ctx.theme.palette;
            let width = width.min(max_width);
            let font = ctx.text_font(TextSize::Body, false);
            let inner = (width - 2.0 * BUTTON_PAD).max(0.0);
            let (shown, colour) = if value.is_empty() {
                (placeholder.clone(), p.text_muted)
            } else {
                (tail_that_fits(value, inner, &font, ctx.measure), p.text)
            };
            let (text_width, line) = ctx.measure.text(&shown, &font);
            let height = (line + BUTTON_PAD).ceil();
            let rect = RectF::new(0.0, 0.0, width, height);
            let caret_x = BUTTON_PAD + if value.is_empty() { 0.0 } else { text_width.min(inner) };
            let ops = vec![
                DrawOp::Fill { rect, radius: button_radius(ctx.theme), colour: p.text_muted.with_alpha(40) },
                DrawOp::Text {
                    rect: RectF::new(BUTTON_PAD, 0.0, inner, height),
                    text: shown,
                    font,
                    colour,
                    centre: false,
                },
            ];
            let target = HitTarget::Input {
                value: value.clone(),
                on_change: on_change.clone(),
                on_submit: on_submit.clone(),
                caret_x,
            };
            Laid { width, height, ops, hits: vec![Hit { rect, target, label: label.clone(), drag: None }] }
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
            let colour = match tone {
                Tone::Normal => p.accent,
                other => ctx.colour(*other),
            };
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
                ItemState::Active => {
                    ops.push(DrawOp::Fill { rect, radius: button_radius(ctx.theme), colour: p.raised })
                }
                ItemState::Attention => {
                    ops.push(DrawOp::Fill { rect, radius: button_radius(ctx.theme), colour: p.warning.with_alpha(110) })
                }
            }
            let dx = ((width - inner.width) / 2.0).round();
            ops.extend(inner.ops.into_iter().map(|op| op.offset(dx, ITEM_PAD)));
            let mut hits =
                vec![Hit { rect, target: HitTarget::Item { key: key.clone() }, label: label.clone(), drag: None }];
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

fn button_radius(theme: &Theme) -> f32 {
    (theme.radius * 0.6).round()
}

/// The end of `text` that fits `width`, after an ellipsis when cut: a text field shows where typing happens.
fn tail_that_fits(text: &str, width: f32, font: &Font, measure: &dyn Measure) -> String {
    if measure.text(text, font).0 <= width {
        return text.to_string();
    }
    let mut start = 0;
    for (i, _) in text.char_indices().skip(1) {
        start = i;
        if measure.text(&format!("…{}", &text[i..]), font).0 <= width {
            break;
        }
    }
    format!("…{}", &text[start..])
}

fn lay_text(text: &Text, max_width: f32, ctx: &Ctx) -> Laid {
    let font = ctx.text_font(text.size, text.bold);
    let (natural, height) = ctx.measure.text(&text.text, &font);
    let width = natural.ceil().min(max_width).min(text.max_width.unwrap_or(f32::INFINITY));
    let height = height.ceil();
    let rect = RectF::new(0.0, 0.0, width, height);
    let op = DrawOp::Text { rect, text: text.text.clone(), font, colour: ctx.colour(text.tone), centre: false };
    Laid { width, height, ops: vec![op], hits: Vec::new() }
}

fn offset_hit(hit: Hit, dx: f32, dy: f32) -> Hit {
    let target = match hit.target {
        HitTarget::Slider { track, command, value } => {
            HitTarget::Slider { track: track.offset(dx, dy), command, value }
        }
        other => other,
    };
    Hit { rect: hit.rect.offset(dx, dy), target, label: hit.label, drag: hit.drag }
}

fn place(out: &mut Laid, child: Laid, dx: f32, dy: f32) {
    out.ops.extend(child.ops.into_iter().map(|op| op.offset(dx, dy)));
    out.hits.extend(child.hits.into_iter().map(|h| offset_hit(h, dx, dy)));
}

fn lay_row(children: &[Node], gap: f32, max_width: f32, ctx: &Ctx) -> Laid {
    let mut laid = Vec::with_capacity(children.len());
    let mut used = 0.0f32;
    for child in children {
        let room = (max_width - used).max(0.0);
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

fn lay_column(children: &[Node], gap: f32, align: Align, max_width: f32, ctx: &Ctx) -> Laid {
    let laid: Vec<Laid> = children.iter().map(|c| lay(c, max_width, ctx)).collect();
    let width = laid.iter().map(|c| c.width).fold(0.0, f32::max);
    let height = laid.iter().map(|c| c.height).sum::<f32>() + gap * (laid.len().saturating_sub(1)) as f32;
    let mut out = Laid { width, height, ..Laid::default() };
    let mut y = 0.0;
    for child in laid {
        let x = match align {
            Align::Start => 0.0,
            Align::Centre => ((width - child.width) / 2.0).round(),
            Align::End => width - child.width,
        };
        let h = child.height;
        place(&mut out, child, x, y);
        y += h + gap;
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
            out.ops.push(DrawOp::Fill { rect, radius: button_radius(ctx.theme), colour: ctx.theme.palette.raised });
        }
        if let Some(action) = &item.action {
            out.hits.push(Hit {
                rect,
                target: HitTarget::Action(action.clone()),
                label: item.label.clone(),
                drag: None,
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
    let gap = (ctx.theme.gap / 2.0).round();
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

    fn run(node: &Node, max_width: f32) -> Laid {
        layout(node, max_width, &Theme::default(), &FixedMeasure)
    }

    fn text_rects(laid: &Laid) -> Vec<RectF> {
        laid.ops.iter().filter_map(|op| if let DrawOp::Text { rect, .. } = op { Some(*rect) } else { None }).collect()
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
        assert!(matches!(laid.ops[0], DrawOp::Fill { rect, .. } if rect == first));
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
        assert_eq!(text.x, icon.w + Theme::default().gap);
        assert!((text.y + text.h / 2.0 - laid.height / 2.0).abs() <= 0.5);

        let narrow = run(&row, 40.0);
        assert!(narrow.width <= 40.0);
        assert!(text_rects(&narrow).iter().all(|r| r.right() <= 40.0));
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
        assert_eq!(laid.ops.iter().filter(|op| matches!(op, DrawOp::Fill { .. })).count(), 1);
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
        let node = Node::Slider { value: 0.25, command: "media.seek".into(), label: "Position".into(), width: 200.0 };
        let laid = run(&node, 500.0);
        let HitTarget::Slider { track, command, value } = &laid.hits[0].target else { panic!("slider hit") };
        assert_eq!((command.as_str(), *value), ("media.seek", 0.25));
        assert_eq!(track.w, 200.0 - 14.0);
        assert_eq!(laid.height, SLIDER_HEIGHT);
    }
}
