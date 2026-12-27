//! Tune's pages: groups of settings on a panel, each with its name and what it does at the left and its control at the
//! right, or below when it is wide.

use mochi_core::command::Action;
use mochi_glaze::{Palette, Rgba, TextSize, Theme};
use mochi_ui::{DrawOp, Font, Hit, HitTarget, Laid, Measure, Node, RectF, Tone, glyph, layout};

/// Between a panel's edge and what is in it, DIPs.
const INSET: f32 = 16.0;
/// Above and below each setting.
const PAD: f32 = 11.0;
/// The least a setting's name needs beside its control.
const NAME: f32 = 190.0;
const PREVIEW_HEIGHT: f32 = 78.0;

/// A setting, or anything else that takes a row of a panel.
#[derive(Default)]
pub(super) struct Row {
    /// What a search may match besides the name and the help, in lower case.
    pub words: String,
    pub title: String,
    pub help: String,
    /// Gives the setting its default back; None when it has it.
    pub reset: Option<Action>,
    pub control: Option<Node>,
    pub below: Vec<Node>,
    pub previews: Vec<Preview>,
}

/// A small picture of the shell in some colours, to choose them by.
pub(super) struct Preview {
    pub palette: Palette,
    pub name: &'static str,
    pub action: Action,
    pub selected: bool,
}

impl Row {
    pub fn new(title: impl Into<String>, help: impl Into<String>) -> Self {
        Self { title: title.into(), help: help.into(), ..Self::default() }
    }

    pub fn words(mut self, words: impl Into<String>) -> Self {
        self.words = words.into().to_lowercase();
        self
    }

    pub fn control(mut self, control: Node) -> Self {
        self.control = Some(control);
        self
    }

    pub fn below(mut self, below: Vec<Node>) -> Self {
        self.below = below;
        self
    }

    pub fn matches(&self, word: &str) -> bool {
        self.words.contains(word) || self.title.to_lowercase().contains(word) || self.help.to_lowercase().contains(word)
    }
}

/// Settings that belong together, on one panel.
pub(super) struct Group {
    /// Above the panel; empty for none.
    pub title: String,
    pub rows: Vec<Row>,
}

impl Group {
    pub fn new(title: impl Into<String>, rows: Vec<Row>) -> Self {
        Self { title: title.into(), rows }
    }
}

pub(super) struct Page<'a> {
    out: Laid,
    theme: &'a Theme,
    measure: &'a dyn Measure,
}

impl<'a> Page<'a> {
    pub fn new(width: f32, theme: &'a Theme, measure: &'a dyn Measure) -> Self {
        Self { out: Laid { width, ..Laid::default() }, theme, measure }
    }

    pub fn finish(self) -> Laid {
        self.out
    }

    /// Room for a node inside a panel.
    pub fn room(width: f32) -> f32 {
        width - 2.0 * INSET
    }

    fn lay(&self, node: &Node, width: f32) -> Laid {
        layout(node, width, self.theme, self.measure)
    }

    /// The page's name with a line about it, and buttons at the right.
    pub fn header(&mut self, title: &str, about: &str, buttons: Node) {
        let width = self.out.width;
        let buttons = self.lay(&buttons, width);
        let title = self.lay(&Node::text(title).size(TextSize::Title).heading().into(), width - buttons.width);
        let (x, y) = (width - buttons.width, ((title.height - buttons.height) / 2.0).max(0.0));
        self.out.height = title.height;
        place(&mut self.out, title, 0.0, 0.0);
        place(&mut self.out, buttons, x, y);
        self.paragraph(about, 0.0, width, 3.0);
        self.out.height += 6.0;
    }

    /// Muted small text over as many lines as it takes, at `x`, `gap` below what is there.
    fn paragraph(&mut self, text: &str, x: f32, width: f32, gap: f32) {
        self.out.height += if text.is_empty() { 0.0 } else { gap };
        for line in wrap(text, width, self.theme, self.measure) {
            let laid = self.lay(&Node::text(line).size(TextSize::Caption).tone(Tone::Muted).into(), width);
            let (y, height) = (self.out.height, laid.height);
            place(&mut self.out, laid, x, y);
            self.out.height = y + height;
        }
    }

    pub fn line(&mut self, node: &Node) {
        let laid = self.lay(node, self.out.width);
        let y = self.out.height + 8.0;
        self.out.height = y + laid.height;
        place(&mut self.out, laid, 0.0, y);
    }

    pub fn group(&mut self, group: &Group) {
        if group.rows.is_empty() {
            return;
        }
        let width = self.out.width;
        self.out.height += 14.0;
        if !group.title.is_empty() {
            let laid = self.lay(&Node::text(&group.title).heading().into(), width);
            let (y, height) = (self.out.height, laid.height);
            place(&mut self.out, laid, 2.0, y);
            self.out.height = y + height + 7.0;
        }
        let p = self.theme.palette;
        let mut rows = Page::new(width, self.theme, self.measure);
        for (i, row) in group.rows.iter().enumerate() {
            if i > 0 {
                let rule = RectF::new(INSET, rows.out.height, width - 2.0 * INSET, 1.0);
                rows.out.ops.push(DrawOp::Fill { rect: rule, radius: 0.0, colour: p.text_muted.with_alpha(28) });
            }
            rows.row(row);
        }
        let rect = RectF::new(0.0, self.out.height, width, rows.out.height);
        self.out.ops.push(DrawOp::Fill { rect, radius: 10.0, colour: p.raised.with_alpha(14) });
        self.out.height = rect.bottom();
        place(&mut self.out, rows.out, 0.0, rect.y);
    }

    fn row(&mut self, row: &Row) {
        let room = Self::room(self.out.width);
        let top = self.out.height + PAD;
        let control = row.control.as_ref().map(|node| self.lay(node, room));
        let beside = control.as_ref().filter(|c| !row.title.is_empty() && room - c.width >= NAME);
        let words = beside.map_or(room, |c| room - c.width - 16.0);
        self.out.height = top;
        let (first_op, first_hit) = (self.out.ops.len(), self.out.hits.len());
        if !row.title.is_empty() {
            let reset = row.reset.as_ref().map(|reset| {
                let icon = Node::icon_sized(glyph::REFRESH, TextSize::Caption, Tone::Accent);
                let label = format!("Reset {}", row.title.to_lowercase());
                self.lay(&Node::button(icon, label, reset.clone()), words)
            });
            let taken = reset.as_ref().map_or(0.0, |reset| reset.width + 5.0);
            let laid = self.lay(&Node::text(&row.title).into(), words - taken);
            let (width, height) = (laid.width, laid.height);
            place(&mut self.out, laid, INSET, top);
            // It appears with the first change, so it adds no height: the controls below stay under the pointer.
            if let Some(reset) = reset {
                let y = top + (height - reset.height) / 2.0;
                place(&mut self.out, reset, INSET + width + 5.0, y);
            }
            self.out.height = top + height;
        }
        self.paragraph(&row.help, INSET, words, 1.0);
        if let Some(control) = control {
            let (width, height) = (control.width, control.height);
            if !row.title.is_empty() && room - width >= NAME {
                let tall = self.out.height - top;
                let y = top + ((tall - height) / 2.0).max(0.0).round();
                // A name alone sits in the middle of a taller control.
                let down = ((height - tall) / 2.0).max(0.0).round();
                let words = self.out.ops.drain(first_op..).map(|op| op.offset(0.0, down)).collect::<Vec<_>>();
                self.out.ops.extend(words);
                self.out.hits[first_hit..].iter_mut().for_each(|hit| hit.rect.y += down);
                place(&mut self.out, control, INSET + room - width, y);
                self.out.height = top + tall.max(height);
            } else {
                self.push(control);
            }
        }
        if !row.previews.is_empty() {
            self.previews(&row.previews, room);
        }
        for node in &row.below {
            let laid = self.lay(node, room);
            self.push(laid);
        }
        self.out.height += PAD;
    }

    /// Puts `laid` below what is there, inside the panel.
    fn push(&mut self, laid: Laid) {
        let y = self.out.height + 7.0;
        self.out.height = y + laid.height;
        place(&mut self.out, laid, INSET, y);
    }

    fn previews(&mut self, previews: &[Preview], room: f32) {
        let y = self.out.height + 8.0;
        let step = (room + 8.0) / previews.len() as f32;
        for (i, preview) in previews.iter().enumerate() {
            let rect = RectF::new(INSET + i as f32 * step, y, step - 8.0, PREVIEW_HEIGHT);
            self.preview(rect, preview);
        }
        self.out.height = y + PREVIEW_HEIGHT;
    }

    fn preview(&mut self, rect: RectF, preview: &Preview) {
        let (p, palette) = (self.theme.palette, preview.palette);
        let mut fill = |rect, radius, colour: Rgba| self.out.ops.push(DrawOp::Fill { rect, radius, colour });
        let base = palette.surface.with_alpha(255);
        fill(rect, 8.0, if preview.selected { p.accent.with_alpha(32) } else { p.surface.with_alpha(255) });
        let frame = RectF::new(rect.x + 5.0, rect.y + 5.0, rect.w - 10.0, 44.0);
        fill(frame, 5.0, base.mix(palette.accent, 0.25));
        let x = frame.x + frame.w * 0.5;
        fill(RectF::new(x - 15.0, frame.y + 4.0, 30.0, 6.0), 3.0, base);
        fill(RectF::new(x - 5.0, frame.y + 6.0, 10.0, 2.0), 1.0, palette.text_muted);
        fill(RectF::new(x - 23.0, frame.y + 14.0, 46.0, 24.0), 4.0, base);
        fill(RectF::new(x - 18.0, frame.y + 20.0, 11.0, 12.0), 3.0, palette.accent);
        fill(RectF::new(x - 3.0, frame.y + 21.0, 20.0, 3.0), 1.5, palette.text);
        fill(RectF::new(x - 3.0, frame.y + 27.0, 13.0, 2.0), 1.0, palette.text_muted);
        if preview.selected {
            self.out.ops.push(DrawOp::Stroke { rect: rect.inset(1.0), radius: 8.0, colour: p.accent, width: 2.0 });
        }
        let font = Font { family: self.theme.font.clone(), size: self.theme.font_size, bold: preview.selected };
        let below = RectF::new(rect.x, rect.bottom() - 27.0, rect.w, 25.0);
        self.out.ops.push(DrawOp::Text { rect: below, text: preview.name.into(), font, colour: p.text, centre: true });
        let (target, label) = (HitTarget::Action(preview.action.clone()), format!("Colour: {}", preview.name));
        self.out.hits.push(Hit { rect, target, label, on: Some(preview.selected), drag: None });
    }
}

fn place(out: &mut Laid, child: Laid, x: f32, y: f32) {
    out.ops.extend(child.ops.into_iter().map(|op| op.offset(x, y)));
    out.hits.extend(child.hits.into_iter().map(|mut hit| {
        hit.rect = hit.rect.offset(x, y);
        if let HitTarget::Slider { track, .. } = &mut hit.target {
            *track = track.offset(x, y);
        }
        hit
    }));
}

/// `text` as small print, cut into lines that fit `width`, at spaces.
fn wrap(text: &str, width: f32, theme: &Theme, measure: &dyn Measure) -> Vec<String> {
    let font = Font { family: theme.font.clone(), size: theme.text_size(TextSize::Caption), bold: false };
    let mut lines: Vec<String> = Vec::new();
    for word in text.split_whitespace() {
        if let Some(line) = lines.last_mut() {
            let longer = format!("{line} {word}");
            if measure.text(&longer, &font).0 <= width {
                *line = longer;
                continue;
            }
        }
        lines.push(word.to_string());
    }
    lines
}
