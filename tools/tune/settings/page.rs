//! Tune's pages: groups of settings on a panel, each with its name and what it does at the left and its control at the
//! right, or below when it is wide.

use mochi_core::command::Action;
use mochi_core::config::{BarConfig, BlobStyle, BlobSurface, Config, Edge, Pills, Rail, Surface};
use mochi_glaze::{Palette, Rgba, Scheme, TextSize, Theme};
use mochi_ui::{DrawOp, Font, Hit, HitTarget, Laid, Measure, Node, RectF, Tone, glyph, layout};

/// Between a panel's edge and what is in it, DIPs.
const INSET: f32 = 18.0;
/// Above and below each setting.
const PAD: f32 = 13.0;
/// The least a setting's name needs beside its control.
const NAME: f32 = 190.0;
/// How tall a preview's picture is when it shows colours alone.
const SWATCH: f32 = 44.0;
/// Around a preview's picture, and its name under it.
const FRAME: (f32, f32) = (5.0, 34.0);
/// A desktop's preview is at least this wide, half as tall as it is wide, and stands for a desktop of this width, DIPs.
const DESK_ROOM: f32 = 150.0;
const DESK: f32 = 480.0;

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
    pub name: String,
    /// What a screen reader says.
    pub label: String,
    pub action: Action,
    pub selected: bool,
    /// Shows a whole small desktop.
    pub desk: Option<Desk>,
}

/// What a small desktop shows of the settings besides colours. Sizes are DIPs of the real one.
pub(super) struct Desk {
    radius: f32,
    gap: f32,
    surface: Surface,
    tint: f32,
    border: f32,
    /// The light on its panels.
    wash: Option<[Rgba; 2]>,
    /// The colours of the wallpaper behind it: the user's, or one that goes with a look's own colours.
    backdrop: [Rgba; 2],
    bar: BarConfig,
    blob: BlobStyle,
    black: bool,
}

impl Desk {
    pub fn new(config: &Config, theme: &Theme) -> Self {
        let glaze = &config.glaze;
        let p = theme.palette;
        let backdrop = if glaze.colour.get_ref().starts_with('#') {
            let light = theme.wash.map_or(p.surface.with_alpha(255).mix(p.text, 0.3), |[light, _]| light);
            match p.scheme {
                Scheme::Dark => [light.mix(Rgba::rgb(0, 0, 0), 0.45), light],
                Scheme::Light => [light, light.mix(Rgba::rgb(255, 255, 255), 0.6)],
            }
        } else {
            let [first, second] = theme.wash.unwrap_or([p.accent; 2]);
            let dark = Rgba::rgb(10, 12, 20);
            [first.mix(dark, 0.35), second.mix(dark, 0.15)]
        };
        let bar = config.bar.get("main").or_else(|| config.bar.values().next());
        Self {
            radius: *glaze.radius.get_ref(),
            gap: *glaze.gap.get_ref(),
            surface: glaze.surface,
            tint: *glaze.tint_opacity.get_ref(),
            border: theme.border_width,
            wash: theme.wash,
            backdrop,
            bar: bar.cloned().unwrap_or_default(),
            blob: config.blob.style,
            black: config.blob.surface == BlobSurface::Black,
        }
    }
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

    /// The way back to the page this one belongs to, above its name.
    pub fn top(&mut self, node: &Node) {
        let laid = self.lay(node, self.out.width);
        self.out.height = laid.height + 4.0;
        place(&mut self.out, laid, 0.0, 0.0);
    }

    /// The page's name with a line about it, and buttons at the right.
    pub fn header(&mut self, title: &str, about: &str, buttons: Node) {
        let (width, top) = (self.out.width, self.out.height);
        let buttons = self.lay(&buttons, width);
        let title = self.lay(&Node::text(title).size(TextSize::Title).heading().into(), width - buttons.width);
        let (x, y) = (width - buttons.width, ((title.height - buttons.height) / 2.0).max(0.0));
        self.out.height = top + title.height;
        place(&mut self.out, title, 0.0, top);
        place(&mut self.out, buttons, x, top + y);
        self.paragraph(about, 0.0, width, 3.0);
        self.out.height += 4.0;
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
        let y = self.out.height + 12.0;
        self.out.height = y + laid.height;
        place(&mut self.out, laid, 0.0, y);
    }

    pub fn group(&mut self, group: &Group) {
        if group.rows.is_empty() {
            return;
        }
        let width = self.out.width;
        // A title is nearer to its own panel than to the one above.
        self.out.height += if group.title.is_empty() { 16.0 } else { 24.0 };
        if !group.title.is_empty() {
            let laid = self.lay(&Node::text(&group.title).heading().into(), width);
            let (y, height) = (self.out.height, laid.height);
            place(&mut self.out, laid, 0.0, y);
            self.out.height = y + height + 9.0;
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
                let icon = Node::icon_sized(glyph::REFRESH, TextSize::Caption, Tone::Muted);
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
        let y = self.out.height + 9.0;
        self.out.height = y + laid.height;
        place(&mut self.out, laid, INSET, y);
    }

    /// Colours side by side, desktops up to three to a row.
    fn previews(&mut self, previews: &[Preview], room: f32) {
        const GAP: f32 = 8.0;
        let desks = previews.iter().any(|preview| preview.desk.is_some());
        let abreast = if desks { (((room + GAP) / DESK_ROOM) as usize).clamp(1, 3) } else { previews.len() };
        let step = (room + GAP) / abreast as f32;
        let picture = if desks { ((step - GAP - 2.0 * FRAME.0) / 2.0).round() } else { SWATCH };
        let height = picture + FRAME.1;
        let top = self.out.height + GAP;
        for (i, preview) in previews.iter().enumerate() {
            let (row, column) = ((i / abreast) as f32, (i % abreast) as f32);
            let rect = RectF::new(INSET + column * step, top + row * (height + GAP), step - GAP, height);
            self.preview(rect, preview);
        }
        self.out.height = top + previews.len().div_ceil(abreast) as f32 * (height + GAP) - GAP;
    }

    fn preview(&mut self, rect: RectF, preview: &Preview) {
        let p = self.theme.palette;
        let back = if preview.selected { p.accent.with_alpha(32) } else { p.surface.with_alpha(255) };
        self.out.ops.push(DrawOp::Fill { rect, radius: 8.0, colour: back });
        let frame = RectF::new(rect.x + FRAME.0, rect.y + FRAME.0, rect.w - 2.0 * FRAME.0, rect.h - FRAME.1);
        match &preview.desk {
            Some(desk) => self.desk(frame, desk, preview.palette),
            None => self.swatch(frame, preview.palette),
        }
        if preview.selected {
            self.out.ops.push(DrawOp::Stroke { rect: rect.inset(1.0), radius: 8.0, colour: p.accent, width: 2.0 });
        }
        let font = Font { family: self.theme.font.clone(), size: self.theme.font_size, bold: preview.selected };
        let below = RectF::new(rect.x + 4.0, rect.bottom() - 27.0, rect.w - 8.0, 25.0);
        self.out.ops.push(DrawOp::Text { rect: below, text: preview.name.clone(), font, colour: p.text, centre: true });
        let (target, label) = (HitTarget::Action(preview.action.clone()), preview.label.clone());
        self.out.hits.push(Hit { rect, target, label, on: Some(preview.selected), drag: None, quiet: None });
    }

    /// The Blob and a panel in these colours.
    fn swatch(&mut self, frame: RectF, palette: Palette) {
        let mut fill = |rect, radius, colour: Rgba| self.out.ops.push(DrawOp::Fill { rect, radius, colour });
        let base = palette.surface.with_alpha(255);
        fill(frame, 5.0, base.mix(palette.accent, 0.25));
        let x = frame.x + frame.w * 0.5;
        fill(RectF::new(x - 15.0, frame.y + 4.0, 30.0, 6.0), 3.0, base);
        fill(RectF::new(x - 5.0, frame.y + 6.0, 10.0, 2.0), 1.0, palette.text_muted);
        fill(RectF::new(x - 23.0, frame.y + 14.0, 46.0, 24.0), 4.0, base);
        fill(RectF::new(x - 18.0, frame.y + 20.0, 11.0, 12.0), 3.0, palette.accent);
        fill(RectF::new(x - 3.0, frame.y + 21.0, 20.0, 3.0), 1.5, palette.text);
        fill(RectF::new(x - 3.0, frame.y + 27.0, 13.0, 2.0), 1.0, palette.text_muted);
    }

    /// A small desktop: a wallpaper, the Bar with its pills, the Blob, and a panel open at the right.
    fn desk(&mut self, frame: RectF, desk: &Desk, palette: Palette) {
        const PILL: f32 = 28.0;
        let scale = frame.w / DESK;
        let bottom = desk.bar.edge == Edge::Bottom;
        // `y` counts from the edge the Bar is on; a Bar at a side is drawn at the top.
        let at = |x: f32, y: f32, w: f32, h: f32| {
            let y = if bottom { frame.h / scale - y - h } else { y };
            RectF::new(frame.x + x * scale, frame.y + y * scale, w * scale, h * scale)
        };
        let ops = &mut self.out.ops;
        let mut fill = |rect, radius: f32, colour| ops.push(DrawOp::Fill { rect, radius: radius * scale, colour });

        let [first, second] = desk.backdrop;
        fill(frame, 6.0 / scale, first);
        let hill = RectF::new(frame.x + frame.w * 0.1, frame.y + frame.h * 0.2, frame.w * 1.5, frame.h * 1.8);
        ops.push(DrawOp::Glow { rect: hill, colour: second, within: Some((frame, 6.0)) });
        let mut fill = |rect, radius: f32, colour| ops.push(DrawOp::Fill { rect, radius: radius * scale, colour });

        let glass = palette.surface.with_alpha((desk.tint * 2.55).round() as u8);
        let solid = palette.surface.with_alpha(255);
        let base = match desk.surface {
            Surface::Solid => Some(solid),
            Surface::Glass => Some(glass),
            Surface::Transparent => None,
        };
        let thick = desk.bar.thickness.get_ref().clamp(PILL + 4.0, 60.0);
        let margin = desk.bar.margin.get_ref().clamp(0.0, 20.0);
        let rail = match desk.bar.rail {
            Rail::Transparent => None,
            Rail::Solid => Some(solid),
            Rail::Glass => Some(glass),
        };
        if let Some(rail) = rail {
            fill(at(margin, margin, DESK - 2.0 * margin, thick), if margin > 0.0 { desk.radius } else { 0.0 }, rail);
        }
        let pill = |x: f32, w: f32| at(x, margin + (thick - PILL) / 2.0, w, PILL);
        let round = desk.bar.radius.as_ref().map_or(desk.radius, |radius| *radius.get_ref()).min(PILL / 2.0);
        let middle = margin + thick / 2.0;
        let joined = desk.bar.pills == Pills::Joined || desk.gap == 0.0;
        let gap = if joined { 0.0 } else { desk.gap.min(20.0) };
        let mut zone = |start: f32, widths: &[f32]| {
            if let (Some(base), true) = (base, joined) {
                fill(pill(start, widths.iter().sum()), round, base);
            }
            let mut x = start;
            for &width in widths {
                if let (Some(base), false) = (base, joined) {
                    fill(pill(x, width), round, base);
                }
                if width > 80.0 {
                    // Apps, the second one in front.
                    for (i, colour) in [palette.text_muted, palette.accent, palette.text_muted].into_iter().enumerate()
                    {
                        fill(at(x + 12.0 + 26.0 * i as f32, middle - 8.0, 16.0, 16.0), 4.0, colour);
                    }
                } else {
                    fill(at(x + 9.0, middle - 3.0, width - 18.0, 6.0), 3.0, palette.text);
                }
                x += width + gap;
            }
        };
        let right = [34.0, 58.0, 46.0];
        let edge = margin + 6.0;
        zone(edge, &[30.0, 92.0]);
        zone(DESK - edge - right.iter().sum::<f32>() - 2.0 * gap, &right);

        let (black, words) = if desk.black {
            (Rgba::rgb(0, 0, 0), Rgba::rgb(255, 255, 255))
        } else {
            (base.unwrap_or(glass), palette.text)
        };
        let x = (DESK - 110.0) / 2.0;
        match desk.blob {
            BlobStyle::Pill => fill(pill(x, 110.0), PILL / 2.0, black),
            BlobStyle::Notch => {
                // Square where it hangs from the edge.
                fill(at(x, 0.0, 110.0, margin + thick), 10.0, black);
                fill(at(x, 0.0, 110.0, 12.0), 0.0, black);
            }
            BlobStyle::Hidden => {}
        }
        if desk.blob != BlobStyle::Hidden {
            fill(at(x + 26.0, middle - 3.0, 58.0, 6.0), 3.0, words);
        }

        let (x, y, w, h) = (DESK - edge - 178.0, margin + thick + 8.0, 178.0, 150.0);
        let (panel, radius) = (at(x, y, w, h), desk.radius.min(24.0));
        fill(panel, radius, base.unwrap_or(glass));
        let look = Theme { palette, wash: desk.wash, border_width: desk.border, ..self.theme.clone() };
        ops.extend(DrawOp::wash(panel, radius * scale, &look));
        ops.extend(DrawOp::border(panel, radius * scale, &look));
        let mut fill = |rect, radius: f32, colour| ops.push(DrawOp::Fill { rect, radius: radius * scale, colour });
        let part = radius * 0.6;
        // From the panel's top, whichever edge the Bar is on.
        let inside =
            |x: f32, y: f32, w: f32, h: f32| RectF::new(panel.x + x * scale, panel.y + y * scale, w * scale, h * scale);
        fill(inside(14.0, 14.0, 70.0, 8.0), 4.0, palette.text);
        fill(inside(12.0, 32.0, 73.0, 44.0), part, palette.accent);
        fill(inside(20.0, 58.0, 36.0, 6.0), 3.0, palette.on_accent);
        fill(inside(93.0, 32.0, 73.0, 44.0), part, palette.raised);
        fill(inside(101.0, 58.0, 36.0, 6.0), 3.0, palette.text_muted);
        fill(inside(12.0, 84.0, 154.0, 54.0), part, palette.raised.with_alpha(palette.raised.a / 2));
        for (y, share) in [(98.0, 0.65), (118.0, 0.4)] {
            fill(inside(24.0, y, 130.0, 6.0), 3.0, palette.text_muted.with_alpha(90));
            fill(inside(24.0, y, 130.0 * share, 6.0), 3.0, palette.accent);
        }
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
