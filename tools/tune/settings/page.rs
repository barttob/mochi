//! Tune pages: inset groups, segmented choices and clickable miniature shell previews.

use mochi_core::command::Action;
use mochi_core::config::GlazeConfig;
use mochi_glaze::{Palette, Rgba, TextSize, Theme};
use mochi_ui::{DrawOp, Font, Hit, HitTarget, Laid, Measure, Node, RectF, Tone, glyph, layout};

use super::{Choice, Edit, Setting, Settings, capital, choice_label, set, setting_name};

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

    fn place(&mut self, child: Laid, x: f32, y: f32) {
        self.out.ops.extend(child.ops.into_iter().map(|op| op.offset(x, y)));
        self.out.hits.extend(child.hits.into_iter().map(|mut hit| {
            hit.rect = hit.rect.offset(x, y);
            hit
        }));
    }

    fn space(&mut self, height: f32) -> RectF {
        let y = if self.out.height == 0.0 { 0.0 } else { self.out.height + 9.0 };
        self.out.height = y + height;
        RectF::new(0.0, y, self.out.width, height)
    }

    pub fn line(&mut self, node: Node) {
        let child = layout(&node, self.out.width, self.theme, self.measure);
        let rect = self.space(child.height);
        self.place(child, 0.0, rect.y);
    }

    fn fill(&mut self, rect: RectF, radius: f32, colour: Rgba) {
        self.out.ops.push(DrawOp::Fill { rect, radius, colour });
    }

    fn panel(&mut self, height: f32) -> RectF {
        let rect = self.space(height);
        let p = self.theme.palette;
        self.fill(rect, 12.0, p.raised.with_alpha(10));
        self.out.ops.push(DrawOp::Stroke {
            rect: rect.inset(0.5),
            radius: 12.0,
            colour: p.border.with_alpha(23),
            width: 1.0,
        });
        rect
    }

    pub fn entries(&mut self, entries: impl IntoIterator<Item = Node>, separate: bool) {
        if separate {
            for node in entries {
                self.group(node);
            }
        } else {
            self.group(Node::Column {
                children: entries.into_iter().collect(),
                gap: Some(9.0),
                align: mochi_ui::Align::Start,
            });
        }
    }

    fn group(&mut self, node: Node) {
        let child = layout(&node, self.out.width - 28.0, self.theme, self.measure);
        let rect = self.panel(child.height + 22.0);
        self.place(child, 14.0, rect.y + 11.0);
    }

    fn option(&mut self, rect: RectF, text: &str, label: String, action: Action, selected: bool) {
        let p = self.theme.palette;
        if selected {
            self.fill(rect, 7.0, p.accent);
        }
        let font = Font { family: self.theme.font.clone(), size: self.theme.font_size, bold: selected };
        let colour = if selected { p.on_accent } else { p.text };
        // Every segment is 30 DIPs high. Preview tiles reserve extra space above the label.
        let text_rect = RectF::new(rect.x, rect.bottom() - 30.0, rect.w, 30.0);
        self.out.ops.push(DrawOp::Text { rect: text_rect, text: capital(text), font, colour, centre: true });
        self.out.hits.push(Hit { rect, target: HitTarget::Action(action), label, drag: None });
    }

    fn title(&mut self, name: &str, icon: char, reset: Option<Setting>, area: RectF) {
        let mut children = vec![Node::icon_sized(icon, TextSize::Body, Tone::Accent), Node::text(name).bold().into()];
        if let Some(setting) = reset {
            children.push(Node::icon_button(
                glyph::REFRESH,
                format!("Reset {}", setting_name(&setting)),
                set(&Edit::Reset(setting)),
            ));
        }
        let node = Node::Row { children, gap: Some(5.0) };
        let child = layout(&node, area.w, self.theme, self.measure);
        let y = area.y + ((area.h - child.height) / 2.0).round();
        self.place(child, area.x, y);
    }

    pub fn style(&mut self, settings: &Settings) {
        self.colours(settings);
        self.choices(settings, &Choice::STYLE);
    }

    pub fn choices(&mut self, settings: &Settings, choices: &[Choice]) {
        let p = self.theme.palette;
        let vertical = super::edits::main_bar(&settings.config).is_some_and(|(_, bar)| bar.edge.is_vertical());
        let rows = choices.iter().copied().filter_map(|choice| {
            if !settings.shows_choice(choice) {
                return None;
            }
            let icon = match choice {
                Choice::Surface | Choice::Blur | Choice::TintOpacity => glyph::RESTORE,
                Choice::BlobStyle | Choice::BlobEdge | Choice::PillRadius | Choice::Gap | Choice::FontSize => {
                    glyph::APP
                }
                Choice::BorderWidth | Choice::BorderOpacity | Choice::BorderColour => glyph::COLOUR,
                Choice::MaxWidth if vertical => return None,
                Choice::Edge
                | Choice::MaxWidth
                | Choice::Thickness
                | Choice::Margin
                | Choice::Radius
                | Choice::Rail => glyph::TRAY,
                Choice::PuffPosition => glyph::BELL,
                Choice::Colour | Choice::Screens => return None,
            };
            let columns = if choice == Choice::BorderColour { 2 } else { 4 };
            let height = 2.0 + 32.0 * choice.options().len().div_ceil(columns) as f32;
            Some((choice, icon, columns, height))
        });
        let strip = self.panel(rows.clone().map(|(_, _, _, height)| height).sum());
        let mut y = strip.y;
        for (choice, icon, columns, height) in rows {
            if y > strip.y {
                self.fill(RectF::new(14.0, y, strip.w - 28.0, 1.0), 0.0, p.border.with_alpha(22));
            }
            let options = choice.options();
            let name = if vertical && choice == Choice::Thickness { "Bar width" } else { choice_label(choice) };
            let setting = Setting::Choice(choice);
            let start = (strip.w * 0.32).round().clamp(164.0, 196.0);
            self.title(name, icon, settings.reset(setting), RectF::new(14.0, y, start - 14.0, height));
            let current = choice.current_for(&settings.config, &settings.effect);
            let room = strip.w - start - 12.0;
            let editor =
                settings.choice_editor(choice, &current).map(|node| layout(&node, room, self.theme, self.measure));
            let track_width = room - editor.as_ref().map_or(0.0, |e| e.width + 6.0);
            let track = RectF::new(start, y + 1.0, track_width, height - 2.0);
            self.fill(track, 9.0, p.surface.with_alpha(255));
            let cell = (track.w - 4.0) / options.len().min(columns) as f32;
            for (i, &value) in options.iter().enumerate() {
                let x = start + 2.0 + (i % columns) as f32 * cell;
                let rect = RectF::new(x, y + 1.0 + (i / columns) as f32 * 32.0, cell, 32.0);
                self.option(
                    rect.inset(1.0),
                    value,
                    format!("{name}: {value}"),
                    set(&Edit::Choice(choice, value.into())),
                    current == value,
                );
            }
            if let Some(editor) = editor {
                let top = y + ((height - editor.height) / 2.0).round();
                self.place(editor, track.right() + 6.0, top);
            }
            y += height;
        }
    }

    fn motion(&mut self, settings: &Settings, row: RectF) {
        let p = self.theme.palette;
        self.title(
            "Motion",
            glyph::LIGHTNING,
            settings.reset(Setting::Motion),
            RectF::new(row.w - 250.0, row.y, 110.0, 38.0),
        );
        let track = RectF::new(row.w - 140.0, row.y + 1.0, 128.0, 36.0);
        self.fill(track, 9.0, p.surface.with_alpha(255));
        for (on, value, x) in [(true, "on", track.x + 3.0), (false, "off", track.x + 65.0)] {
            self.option(
                RectF::new(x, track.y + 3.0, 60.0, 30.0),
                value,
                format!("Motion: {value}"),
                set(&Edit::Motion(on)),
                settings.config.glaze.motion == on,
            );
        }
    }

    fn colours(&mut self, settings: &Settings) {
        let row = self.panel(116.0);
        let choice = Choice::Colour;
        let current = choice.current(&settings.config);
        let title = if current.starts_with('#') { format!("Colour  ·  {current}") } else { "Colour".into() };
        self.title(
            &title,
            glyph::COLOUR,
            settings.reset(Setting::Choice(choice)),
            RectF::new(14.0, row.y, row.w - 268.0, 38.0),
        );
        self.motion(settings, row);
        let options = choice.options();
        let step = (row.w - 20.0) / options.len() as f32;
        for (i, &value) in options.iter().enumerate() {
            let rect = RectF::new(14.0 + i as f32 * step, row.y + 38.0, step - 8.0, 74.0);
            let glaze = GlazeConfig { colour: toml::Spanned::new(0..0, value.to_string()), ..GlazeConfig::default() };
            let palette = settings.palette_for(&glaze);
            self.preview(rect, palette, current == value);
            self.option(rect, value, format!("Colour: {value}"), set(&Edit::Choice(choice, value.into())), false);
        }
    }

    fn preview(&mut self, rect: RectF, palette: Palette, selected: bool) {
        let p = self.theme.palette;
        let base = palette.surface.with_alpha(255);
        self.fill(rect, 8.0, if selected { p.accent.with_alpha(32) } else { p.surface.with_alpha(255) });
        let frame = RectF::new(rect.x + 5.0, rect.y + 5.0, rect.w - 10.0, 41.0);
        self.fill(frame, 5.0, base.mix(palette.accent, 0.25));
        let x = frame.x + frame.w * 0.5;
        self.fill(RectF::new(x - 15.0, frame.y + 4.0, 30.0, 6.0), 3.0, base);
        self.fill(RectF::new(x - 5.0, frame.y + 6.0, 10.0, 2.0), 1.0, palette.text_muted);
        self.fill(RectF::new(x - 23.0, frame.y + 13.0, 46.0, 23.0), 4.0, base);
        self.fill(RectF::new(x - 18.0, frame.y + 18.0, 11.0, 12.0), 3.0, palette.accent);
        self.fill(RectF::new(x - 3.0, frame.y + 20.0, 20.0, 3.0), 1.5, palette.text);
        self.fill(RectF::new(x - 3.0, frame.y + 26.0, 13.0, 2.0), 1.0, palette.text_muted);
        if selected {
            self.out.ops.push(DrawOp::Stroke { rect: rect.inset(1.0), radius: 8.0, colour: p.accent, width: 2.0 });
        }
    }
}
