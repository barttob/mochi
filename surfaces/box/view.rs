//! What Box draws: the header, the pinned tiles or the apps, recent files, the account and power, and over them a
//! menu or the tile being dragged.

use mochi_core::events::BoxApp;
use mochi_core::pins::{PinEdit, Pins, Place, TileId};
use mochi_glaze::{Rgba, TextSize, Theme};
use mochi_ui::{DrawOp, Font, Measure, RectF, glyph};

use crate::layout::{self, GAP, Layout, MenuLayout, PAD, Placed, ROW_ICON, TILE_ICON};
use crate::logic::{Id, Mark, Naming, POWER, Page, State, file_name};

const SEARCH: &str = "Type to search apps, files and the web";
const JUMP: &str = "Type a letter to go to its apps";
/// Icons in a folder's tile, a side.
const MINI: f32 = 14.0;

/// What Box draws, DIPs from its top left, without its panel and border.
#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    pub ops: Vec<DrawOp>,
    pub layout: Layout,
    pub menu: Option<MenuLayout>,
}

/// Box's look for `state` in `size` DIPs.
pub fn look(state: &State, size: (f32, f32), theme: &Theme, measure: &dyn Measure) -> Look {
    let layout = layout::layout(state, size, theme, measure);
    let menu = layout::menu(state, &layout, theme);
    let mut draw = Draw { state, theme, measure, ops: Vec::new() };
    draw.header(&layout);
    draw.dividers(&layout);
    if layout.rows.is_empty() {
        draw.empty(layout.main);
    }
    for index in layout.visible_rows() {
        if let Some(letter) = &layout.rows[index].letter {
            draw.heading(layout.row_rect(index), letter, false);
        }
    }
    for placed in layout.placed().filter(|placed| placed.visible) {
        draw.placed(&placed);
    }
    draw.scrollbar(&layout);
    if let Some(rect) = layout.recent_title {
        draw.heading(rect, "Recent files", true);
    }
    draw.dragged();
    if let Some(menu) = &menu {
        draw.menu(menu);
    }
    Look { ops: draw.ops, layout, menu }
}

struct Draw<'a> {
    state: &'a State,
    theme: &'a Theme,
    measure: &'a dyn Measure,
    ops: Vec<DrawOp>,
}

impl Draw<'_> {
    fn font(&self, size: TextSize, bold: bool) -> Font {
        Font { family: self.theme.font.clone(), size: self.theme.text_size(size), bold }
    }

    fn text(&mut self, rect: RectF, text: &str, font: Font, colour: Rgba, centre: bool) {
        if rect.w > 0.0 && !text.is_empty() {
            self.ops.push(DrawOp::Text { rect, text: text.to_string(), font, colour, centre });
        }
    }

    fn glyph(&mut self, rect: RectF, icon: char, size: f32, colour: Rgba) {
        let font = Font { family: self.theme.icon_font.clone(), size: size.round(), bold: false };
        self.text(rect, &icon.to_string(), font, colour, true);
    }

    fn fill(&mut self, rect: RectF, radius: f32, colour: Rgba) {
        self.ops.push(DrawOp::Fill { rect, radius, colour });
    }

    fn radius(&self) -> f32 {
        (self.theme.radius * 0.8).round()
    }

    /// The background under the pointer and the ring around the focused thing.
    fn back(&mut self, id: &Id, rect: RectF) {
        let rect = rect.inset(2.0);
        let focused = self.state.focus.as_ref() == Some(id);
        if focused || self.state.hover.as_ref() == Some(id) {
            self.fill(rect, self.radius(), self.theme.palette.raised);
        }
        if focused {
            let colour = self.theme.palette.focus;
            self.ops.push(DrawOp::Stroke { rect: rect.inset(1.0), radius: self.radius(), colour, width: 2.0 });
        }
    }

    /// The icon of `target`, or `fallback` until it has one.
    fn icon(&mut self, rect: RectF, target: &str, fallback: char) {
        match self.state.icons.get(target) {
            Some(Some(icon)) => self.ops.push(DrawOp::AppIcon { rect, icon: *icon }),
            _ => {
                let accent = self.theme.palette.accent;
                self.fill(rect, rect.w / 4.0, accent.with_alpha(24));
                self.glyph(rect, fallback, rect.w * 0.55, accent);
            }
        }
    }

    fn header(&mut self, layout: &Layout) {
        let p = &self.theme.palette;
        let words = layout.words;
        if let Some(Naming { what, text }) = &self.state.naming {
            let font = self.font(TextSize::Subtitle, false);
            let h = (font.size * 1.4 + 12.0).ceil();
            let field = RectF::new(words.x, (words.h - h) / 2.0, words.w, h);
            self.fill(field, 6.0, p.raised);
            self.ops.push(DrawOp::Stroke { rect: field.inset(1.0), radius: 6.0, colour: p.focus, width: 2.0 });
            let inner = RectF::new(field.x + 10.0, field.y, (field.w - 22.0).max(0.0), field.h);
            if text.is_empty() {
                let hint = if matches!(what, Place::Group(_)) { "Name of the group" } else { "Name of the folder" };
                self.text(inner, hint, font.clone(), p.text_muted, false);
            }
            self.ops.extend(text.draw(inner, field.h - 12.0, &font, p.focus, self.theme, self.measure));
            return;
        }
        if let Page::Folder(name) = &self.state.page {
            self.text(words, name, self.font(TextSize::Subtitle, true), p.text, false);
            return;
        }
        let icon = RectF::new(words.x + 4.0, 0.0, ROW_ICON, words.h);
        self.glyph(icon, glyph::SEARCH, self.theme.text_size(TextSize::Subtitle) * 1.15, p.accent);
        let x = icon.right() + GAP;
        let hint = if self.state.pop { SEARCH } else { JUMP };
        let rect = RectF::new(x, 0.0, (words.right() - x).max(0.0), words.h);
        self.text(rect, hint, self.font(TextSize::Subtitle, false), p.text_muted, false);
    }

    fn dividers(&mut self, layout: &Layout) {
        let border = self.theme.palette.border;
        let y = layout.main.y - PAD;
        self.fill(RectF::new(PAD, y, layout.width - 2.0 * PAD, 1.0), 0.0, border);
        let side = if layout.side_below() {
            RectF::new(PAD, layout.side.y - GAP, layout.width - 2.0 * PAD, 1.0)
        } else {
            RectF::new(layout.side.x - PAD, layout.side.y, 1.0, layout.side.h)
        };
        self.fill(side, 0.0, border);
    }

    fn scrollbar(&mut self, layout: &Layout) {
        if layout.shown >= layout.rows.len() {
            return;
        }
        let unit = layout.main.h / layout.rows.len() as f32;
        let y = layout.main.y + layout.scroll as f32 * unit;
        let bar = RectF::new(layout.main.right() + 3.0, y, 3.0, layout.shown as f32 * unit);
        self.fill(bar, 1.5, self.theme.palette.text_muted.with_alpha(110));
    }

    fn empty(&mut self, main: RectF) {
        let p = &self.theme.palette;
        let (title, hint) = if !self.state.loaded {
            ("Reading your apps…", "")
        } else if self.state.page == Page::Pinned {
            ("Nothing pinned yet", "Right-click an app in All apps to pin it")
        } else {
            ("No apps", "")
        };
        let line = self.theme.text_size(TextSize::Body) * 1.6;
        let y = main.y + main.h / 2.0 - line;
        let row = |i: f32| RectF::new(main.x, y + i * line, main.w, line);
        self.text(row(0.0), title, Font::heading(self.theme, TextSize::Body), p.text, true);
        self.text(row(1.0), hint, self.font(TextSize::Body, false), p.text_muted, true);
    }

    fn heading(&mut self, rect: RectF, text: &str, muted: bool) {
        let p = &self.theme.palette;
        let rect = RectF::new(rect.x + GAP, rect.y, (rect.w - 2.0 * GAP).max(0.0), rect.h);
        let colour = if muted { p.text_muted } else { p.text };
        self.text(rect, text, Font::heading(self.theme, TextSize::Body), colour, false);
    }

    fn placed(&mut self, placed: &Placed) {
        let (id, rect) = (placed.id, placed.rect);
        let p = &self.theme.palette;
        match id {
            Id::Page(page) => {
                let current = self.state.page == *page;
                if current {
                    self.fill(rect.inset(2.0), self.radius(), p.accent.with_alpha(34));
                }
                self.back(id, rect);
                let colour = if current { p.accent } else { p.text_muted };
                self.text(rect, page.title(), self.font(TextSize::Body, true), colour, true);
            }
            Id::Back => {
                self.back(id, rect);
                self.glyph(rect, glyph::CHEVRON_LEFT, self.theme.text_size(TextSize::Body), p.text);
            }
            Id::Group(name) => {
                self.back(id, rect);
                self.heading(rect, name, false);
            }
            Id::Pin(key) => {
                let Some(look) = self.state.look_of(key) else { return };
                let fallback = if look.target == *key { glyph::FILE } else { glyph::APP };
                if self.state.page == Page::All {
                    self.row(id, rect, look.name, &look.target, fallback);
                } else {
                    self.back(id, rect);
                    self.icon(tile_icon(rect), &look.target, fallback);
                    self.tile_name(rect, look.name);
                }
            }
            Id::Folder(name) => {
                self.back(id, rect);
                self.folder(tile_icon(rect), name);
                self.tile_name(rect, name);
            }
            Id::Recent(path) => self.row(id, rect, file_name(path), path, glyph::FILE),
            Id::Account => {
                self.back(id, rect);
                let icon = RectF::new(rect.x + GAP, rect.y + (rect.h - ROW_ICON) / 2.0, ROW_ICON, ROW_ICON);
                self.fill(icon, ROW_ICON / 2.0, p.accent.with_alpha(34));
                self.glyph(icon, glyph::PERSON, ROW_ICON * 0.55, p.accent);
                let x = icon.right() + GAP;
                let words = RectF::new(x, rect.y, (rect.right() - GAP - x).max(0.0), rect.h);
                // The power buttons have no room for words of their own, so the one pointed at is named here.
                let named = self.state.hover.iter().chain(&self.state.focus).find_map(|id| match id {
                    Id::Power(index) => Some(POWER[*index].1),
                    _ => None,
                });
                let account = if self.state.account.is_empty() { "Account" } else { &self.state.account };
                self.text(words, named.unwrap_or(account), self.font(TextSize::Body, true), p.text, false);
            }
            Id::Power(index) => {
                self.back(id, rect);
                let (icon, _, _) = POWER[*index];
                self.glyph(rect, icon, self.theme.text_size(TextSize::Subtitle), p.text);
            }
        }
    }

    /// An icon with its name beside it.
    fn row(&mut self, id: &Id, rect: RectF, name: &str, target: &str, fallback: char) {
        self.back(id, rect);
        let icon = RectF::new(rect.x + GAP, rect.y + (rect.h - ROW_ICON) / 2.0, ROW_ICON, ROW_ICON);
        self.icon(icon, target, fallback);
        let x = icon.right() + GAP;
        let words = RectF::new(x, rect.y, (rect.right() - GAP - x).max(0.0), rect.h);
        self.text(words, name, self.font(TextSize::Body, false), self.theme.palette.text, false);
    }

    fn tile_name(&mut self, rect: RectF, name: &str) {
        let y = tile_icon(rect).bottom() + 6.0;
        let words = RectF::new(rect.x + 6.0, y, (rect.w - 12.0).max(0.0), rect.bottom() - 8.0 - y);
        self.text(words, name, self.font(TextSize::Caption, false), self.theme.palette.text, true);
    }

    /// A folder's tile: its first four icons on a square.
    fn folder(&mut self, rect: RectF, name: &str) {
        self.fill(rect.inset(-3.0), 9.0, self.theme.palette.accent.with_alpha(34));
        let looks = self.state.pins.folder(name).into_iter().flat_map(|folder| &folder.pins);
        let looks: Vec<_> = looks.filter_map(|key| Some((key, self.state.look_of(key)?))).take(4).collect();
        for (i, (key, look)) in looks.into_iter().enumerate() {
            let x = rect.x + 1.0 + (i % 2) as f32 * (MINI + 2.0);
            let y = rect.y + 1.0 + (i / 2) as f32 * (MINI + 2.0);
            let fallback = if look.target == *key { glyph::FILE } else { glyph::APP };
            self.icon(RectF::new(x, y, MINI, MINI), &look.target, fallback);
        }
    }

    fn dragged(&mut self) {
        let Some(drag) = &self.state.drag else { return };
        let accent = self.theme.palette.accent;
        match drag.drop.as_ref().map(|(_, mark)| *mark) {
            Some(Mark::Line(rect)) => self.fill(rect, 1.5, accent),
            Some(Mark::Around(rect)) => {
                let rect = rect.inset(2.0);
                self.ops.push(DrawOp::Stroke { rect, radius: self.radius(), colour: accent, width: 2.0 });
            }
            None => {}
        }
        let (x, y) = drag.at;
        let rect = RectF::new(x - TILE_ICON / 2.0, y - TILE_ICON / 2.0, TILE_ICON, TILE_ICON);
        match &drag.tile {
            Id::Pin(key) => {
                if let Some(look) = self.state.look_of(key) {
                    self.icon(rect, &look.target, glyph::APP);
                }
            }
            Id::Folder(name) => self.folder(rect, name),
            _ => {}
        }
    }

    fn menu(&mut self, layout: &MenuLayout) {
        let Some(menu) = &self.state.menu else { return };
        let p = &self.theme.palette;
        self.fill(layout.rect, self.theme.radius, p.surface.with_alpha(255));
        self.fill(layout.rect, self.theme.radius, p.raised);
        self.ops.extend(DrawOp::border(layout.rect, self.theme.radius, self.theme));
        for &(index, rect) in &layout.rows {
            if index == menu.selected {
                self.fill(rect, self.radius(), p.accent.with_alpha(50));
            }
            let words = RectF::new(rect.x + 10.0, rect.y, (rect.w - 20.0).max(0.0), rect.h);
            self.text(words, &menu.items[index].0, self.font(TextSize::Body, false), p.text, false);
        }
    }
}

fn tile_icon(rect: RectF) -> RectF {
    RectF::new(rect.x + (rect.w - TILE_ICON) / 2.0, rect.y + 10.0, TILE_ICON, TILE_ICON)
}

/// The targets of everything on show with an icon of its own, folders' included.
pub fn targets(state: &State, layout: &Layout) -> Vec<String> {
    let mut targets = Vec::new();
    for placed in layout.placed().filter(|placed| placed.visible) {
        match placed.id {
            Id::Pin(key) => targets.extend(state.look_of(key).map(|look| look.target)),
            Id::Recent(path) => targets.push(path.clone()),
            Id::Folder(name) => {
                let pins = state.pins.folder(name).into_iter().flat_map(|folder| &folder.pins);
                targets.extend(pins.filter_map(|key| Some(state.look_of(key)?.target)).take(4));
            }
            _ => {}
        }
    }
    targets
}

/// Typical looks, for `mochi render box` and tests: pins in two groups with a folder, all apps, an open folder, a
/// menu, a group being named, a tile being dragged, and nothing pinned.
pub fn samples() -> Vec<(&'static str, State)> {
    const APPS: [&str; 24] = [
        "7-Zip File Manager",
        "Blender",
        "Calculator",
        "Calendar",
        "Discord",
        "Excel",
        "Figma",
        "Firefox",
        "Git Bash",
        "Inkscape",
        "Mail",
        "Microsoft Edge",
        "Notepad",
        "OBS Studio",
        "Outlook",
        "Photos",
        "PowerPoint",
        "Settings",
        "Snipping Tool",
        "Spotify",
        "Steam",
        "Terminal",
        "Visual Studio Code",
        "Word",
    ];
    let mut pins = Pins::default();
    let work = ["Visual Studio Code", "Terminal", "Firefox", "Figma", "Excel", "Word", "PowerPoint", "Notepad"];
    for key in work.into_iter().chain(["Spotify", "Steam", "Discord", "Photos"]) {
        pins.apply(&PinEdit::Pin(key.into()));
    }
    let pin = |key: &str| TileId::Pin(key.into());
    let edits = [
        PinEdit::Together { pin: "Word".into(), with: "Excel".into() },
        PinEdit::Move { tile: pin("PowerPoint"), to: Place::Folder("Folder".into()), before: None },
        PinEdit::RenameFolder { from: "Folder".into(), to: "Office".into() },
        PinEdit::NewGroup(pin("Spotify")),
        PinEdit::RenameGroup { from: "Group".into(), to: "Free time".into() },
        PinEdit::RenameGroup { from: "Pinned".into(), to: "Work".into() },
    ];
    let rest = ["Steam", "Discord", "Photos"].map(|key| PinEdit::Move {
        tile: pin(key),
        to: Place::Group("Free time".into()),
        before: None,
    });
    for edit in edits.iter().chain(&rest) {
        pins.apply(edit);
    }
    let path = |name: &str| Some(format!(r"C:\Program Files\{name}\{name}.exe"));
    let state = State {
        apps: APPS.map(|name| BoxApp { id: name.into(), name: name.into(), path: path(name), admin: true }).into(),
        loaded: true,
        pins,
        recent_column: true,
        recent: ["Budget 2026.xlsx", "Flat plan.pdf", "Letter to the landlord about the heating.docx", "notes.txt"]
            .map(|name| format!(r"C:\Users\Ana\Documents\{name}"))
            .to_vec(),
        account: "Ana Kovač".into(),
        pop: true,
        ..State::default()
    };
    let with = |change: &dyn Fn(&mut State)| {
        let mut state = state.clone();
        change(&mut state);
        state
    };
    let folder = Id::Folder("Office".into());
    vec![
        ("pinned", with(&|s| s.focus = Some(Id::Pin("Terminal".into())))),
        ("all", with(&|s| (s.page, s.hover) = (Page::All, Some(Id::Pin("Calendar".into()))))),
        ("folder", with(&|s| (s.page, s.hover) = (Page::Folder("Office".into()), Some(Id::Power(4))))),
        ("menu", with(&|s| drop(s.open_menu(&Id::Pin("Figma".into()), (300.0, 130.0))))),
        ("naming", {
            with(&|s| s.naming = Some(Naming { what: Place::Group("Work".into()), text: "Deep work".into() }))
        }),
        ("dragging", {
            with(&|s| {
                let look = look(s, (720.0, 560.0), &Theme::default(), &Rough);
                let (from, to) = (Id::Pin("Notepad".into()), look.layout.find(&folder).map(|placed| placed.rect));
                s.press(Some(&from), 0.0, 0.0);
                if let Some(to) = to {
                    s.moved(to.x + to.w / 2.0, to.y + to.h / 2.0, &look.layout);
                }
            })
        }),
        ("empty", with(&|s| s.pins = Pins::default())),
        ("no-recent", with(&|s| (s.recent_column, s.recent) = (false, Vec::new()))),
    ]
}

/// Measures well enough to place tiles, which do not depend on text widths.
struct Rough;

impl Measure for Rough {
    fn text(&self, text: &str, font: &Font) -> (f32, f32) {
        (text.chars().count() as f32 * font.size * 0.5, font.size * 1.3)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asks_for_the_icons_on_show_only() {
        let samples = samples();
        let targets_of = |name: &str| {
            let (_, state) = samples.iter().find(|(n, _)| *n == name).unwrap();
            targets(state, &layout::layout(state, (720.0, 560.0), &Theme::default(), &Rough))
        };
        let pinned = targets_of("pinned");
        assert!(pinned.contains(&r"shell:AppsFolder\Terminal".to_string()));
        assert!(pinned.contains(&r"shell:AppsFolder\Word".to_string()), "in the folder's tile");
        assert!(!pinned.contains(&r"shell:AppsFolder\Blender".to_string()));
        assert!(pinned.iter().any(|target| target.ends_with("notes.txt")));
    }
}
