//! What Flip draws: the windows as preview tiles in rows (grid) or one row (strip), as lines (list) or as icons,
//! the chosen one marked, with a filter line once something is typed.

use mochi_core::events::{FlipWindow, IconRef};
use mochi_core::flip::Layout;
use mochi_glaze::{Rgba, TextSize, Theme};
use mochi_ui::{DrawOp, Font, Measure, RectF, glyph};

use crate::logic::{Button, State};

/// Space between the window's edge and the content, DIPs.
pub const PAD: f32 = 12.0;
const GAP: f32 = 8.0;
const HEADER: f32 = 36.0;
/// The icons layout's line with the chosen window's title.
const FOOTER: f32 = 32.0;
const EMPTY: f32 = 40.0;
/// The narrowest Flip gets, so the filter line has room.
const MIN_WIDTH: f32 = 320.0;
const TILE: (f32, f32) = (224.0, 172.0);
/// A tile's title line and the preview under it.
const TILE_INSET: f32 = 8.0;
const TITLE_HEIGHT: f32 = 24.0;
const LIST_WIDTH: f32 = 560.0;
const LINE_HEIGHT: f32 = 44.0;
const ICON_CELL: f32 = 72.0;
const BUTTON: f32 = 24.0;
const BUTTONS: [Button; 3] = [Button::Pin, Button::Minimise, Button::Close];
const PLACEHOLDER: &str = "Type to filter";

/// A window on show: `index` is its index in `State::windows`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TileHit {
    pub rect: RectF,
    pub index: usize,
}

/// One of the buttons on the chosen or pointed-at window.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ButtonHit {
    pub rect: RectF,
    pub index: usize,
    pub button: Button,
}

/// What is under the pointer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Hover {
    /// The window's index in `State::windows`.
    pub window: Option<usize>,
    pub button: Option<Button>,
}

/// What Flip draws, DIPs from its top left, without its panel and border.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Look {
    pub ops: Vec<DrawOp>,
    pub tiles: Vec<TileHit>,
    pub buttons: Vec<ButtonHit>,
    pub width: f32,
    pub height: f32,
    /// Windows per row, for Up and Down.
    pub columns: usize,
}

/// Everything a look is built from, for `mochi render flip` and tests.
#[derive(Clone, Debug, PartialEq)]
pub struct Snapshot {
    pub state: State,
    pub layout: Layout,
    pub hover: Hover,
}

/// How the windows are placed: cells of one size, `columns` to a row, `rows` rows on show, starting at the
/// `first` window shown.
struct Arrangement {
    cell: (f32, f32),
    columns: usize,
    rows: usize,
    first: usize,
}

fn arrange(layout: Layout, count: usize, place: usize, room: (f32, f32), chrome: f32) -> Arrangement {
    let cell = match layout {
        Layout::Grid | Layout::Strip => TILE,
        Layout::List => ((room.0 - 2.0 * PAD).clamp(BUTTON * 8.0, LIST_WIDTH), LINE_HEIGHT),
        Layout::Icons => (ICON_CELL, ICON_CELL),
    };
    let fit = |space: f32, size: f32| (((space + GAP) / (size + GAP)).floor() as usize).max(1);
    let across = fit(room.0 - 2.0 * PAD, cell.0);
    let down = fit(room.1 - 2.0 * PAD - chrome, cell.1);
    let count = count.max(1);
    let (columns, rows) = match layout {
        Layout::Strip => (across.min(count), 1),
        Layout::List => (1, down.min(count)),
        Layout::Grid | Layout::Icons => {
            let columns = across.min(count);
            (columns, down.min(count.div_ceil(columns)))
        }
    };
    // Scroll by whole rows (or tiles, in the strip) just far enough to show the chosen window.
    let first = match layout {
        Layout::Strip => (place + 1).saturating_sub(columns),
        _ => ((place / columns + 1).saturating_sub(rows)) * columns,
    };
    Arrangement { cell, columns, rows, first }
}

/// Flip's look for `state` in `layout`, at most `room` DIPs, with `hover` under the pointer.
pub fn look(
    state: &State,
    layout: Layout,
    hover: Hover,
    room: (f32, f32),
    theme: &Theme,
    measure: &dyn Measure,
) -> Look {
    let shown = state.shown();
    let header = if state.filter.is_empty() && !state.sticky { 0.0 } else { HEADER };
    let footer = if layout == Layout::Icons && !shown.is_empty() { FOOTER } else { 0.0 };
    let place = state.place().unwrap_or(0);
    let arrangement = arrange(layout, shown.len(), place, room, header + footer);
    let Arrangement { cell, columns, rows, first } = arrangement;
    let grid_width = columns as f32 * cell.0 + (columns - 1) as f32 * GAP;
    let width = (grid_width + 2.0 * PAD).max(MIN_WIDTH).min(room.0.max(MIN_WIDTH));
    let body = if shown.is_empty() { EMPTY } else { rows as f32 * cell.1 + (rows - 1) as f32 * GAP };
    let height = 2.0 * PAD + header + body + footer;
    let mut draw = Draw::new(theme, measure);
    if header > 0.0 {
        draw.header(state, RectF::new(PAD, PAD, width - 2.0 * PAD, HEADER - GAP));
    } else {
        state.filter.take_away();
    }
    let top = PAD + header;
    let mut tiles = Vec::new();
    if shown.is_empty() {
        let text = if state.windows.is_empty() { "No windows" } else { "No window matches" };
        let font = draw.font(TextSize::Body, false);
        let colour = theme.palette.text_muted;
        let rect = RectF::new(PAD, top, width - 2.0 * PAD, EMPTY);
        draw.ops.push(DrawOp::Text { rect, text: text.into(), font, colour, centre: true });
    }
    let left = (width - grid_width) / 2.0;
    for (slot, &index) in shown.iter().skip(first).take(columns * rows).enumerate() {
        let (column, row) = (slot % columns, slot / columns);
        let rect = RectF::new(left + column as f32 * (cell.0 + GAP), top + row as f32 * (cell.1 + GAP), cell.0, cell.1);
        let window = &state.windows[index];
        let chosen = state.selected == Some(index);
        let pointed = hover.window == Some(index);
        draw.back(rect, chosen, pointed);
        let buttons = (chosen || pointed) && layout != Layout::Icons;
        let hovered_button = if pointed { hover.button } else { None };
        match layout {
            Layout::Grid | Layout::Strip => draw.tile(rect, window, index, buttons, hovered_button),
            Layout::List => draw.line(rect, window, index, buttons, hovered_button),
            Layout::Icons => draw.icon(rect.inset((ICON_CELL - 40.0) / 2.0), window.icon, TextSize::Title),
        }
        tiles.push(TileHit { rect, index });
    }
    if footer > 0.0
        && let Some(window) = state.selected.and_then(|i| state.windows.get(i))
    {
        let rect = RectF::new(PAD, height - PAD - FOOTER, width - 2.0 * PAD, FOOTER);
        let text = match away(window) {
            Some(place) => join(window.title.clone(), &place),
            None => window.title.clone(),
        };
        let font = draw.font(TextSize::Body, true);
        draw.ops.push(DrawOp::Text { rect, text, font, colour: theme.palette.text, centre: true });
    }
    Look { ops: draw.ops, tiles, buttons: draw.buttons, width, height, columns }
}

/// Draws the filter line and the windows, for Flip and for Spread.
pub struct Draw<'a> {
    theme: &'a Theme,
    measure: &'a dyn Measure,
    pub ops: Vec<DrawOp>,
    pub buttons: Vec<ButtonHit>,
    /// What the next window says when it is on another virtual desktop.
    pub elsewhere: &'a str,
}

impl<'a> Draw<'a> {
    pub fn new(theme: &'a Theme, measure: &'a dyn Measure) -> Self {
        Self { theme, measure, ops: Vec::new(), buttons: Vec::new(), elsewhere: "Other desktop" }
    }

    pub fn font(&self, size: TextSize, bold: bool) -> Font {
        Font { family: self.theme.font.clone(), size: self.theme.text_size(size), bold }
    }

    fn icon_font(&self, size: TextSize) -> Font {
        Font { family: self.theme.icon_font.clone(), size: (self.theme.text_size(size) * 1.15).round(), bold: false }
    }

    pub fn text(&mut self, rect: RectF, text: &str, font: Font, colour: Rgba) {
        if rect.w > 4.0 && !text.is_empty() {
            self.ops.push(DrawOp::Text { rect, text: text.to_string(), font, colour, centre: false });
        }
    }

    pub fn glyph(&mut self, rect: RectF, glyph: char, size: TextSize, colour: Rgba) {
        let font = self.icon_font(size);
        self.ops.push(DrawOp::Text { rect, text: glyph.to_string(), font, colour, centre: true });
    }

    /// The window's own icon, or a plain app glyph when it has none.
    pub fn icon(&mut self, rect: RectF, icon: Option<IconRef>, size: TextSize) {
        match icon {
            Some(icon) => self.ops.push(DrawOp::AppIcon { rect, icon }),
            None => self.glyph(rect, glyph::APP, size, self.theme.palette.text_muted),
        }
    }

    /// The filter line: what is typed, or a hint while nothing is.
    pub fn header(&mut self, state: &State, rect: RectF) {
        let p = &self.theme.palette;
        self.glyph(RectF::new(rect.x, rect.y, 24.0, rect.h), glyph::SEARCH, TextSize::Body, p.focus);
        let font = self.font(TextSize::Body, false);
        let text_rect = RectF::new(rect.x + 30.0, rect.y, rect.w - 30.0, rect.h);
        if state.filter.is_empty() {
            state.filter.put(text_rect, &font);
            self.text(text_rect, PLACEHOLDER, font, p.text_muted);
        } else {
            let caret = font.size.max(16.0);
            self.ops.extend(state.filter.draw(text_rect, caret, &font, p.focus, self.theme, self.measure));
        }
    }

    /// Marks the chosen window strongly and the one under the pointer lightly.
    pub fn back(&mut self, rect: RectF, chosen: bool, pointed: bool) {
        let p = &self.theme.palette;
        let radius = (self.theme.radius * 0.8).round();
        if chosen {
            self.ops.push(DrawOp::Fill { rect, radius, colour: p.accent.with_alpha(40) });
            let ring = rect.inset(1.0);
            self.ops.push(DrawOp::Stroke { rect: ring, radius: (radius - 1.0).max(0.0), colour: p.focus, width: 2.0 });
        } else if pointed {
            self.ops.push(DrawOp::Fill { rect, radius, colour: p.raised.with_alpha(18) });
        }
    }

    /// Pin, minimise and close, ending at `right`; returns where they start.
    fn buttons(
        &mut self,
        right: f32,
        centre_y: f32,
        window: &FlipWindow,
        index: usize,
        hovered: Option<Button>,
    ) -> f32 {
        let p = &self.theme.palette;
        let mut x = right - BUTTONS.len() as f32 * BUTTON;
        let start = x;
        for button in BUTTONS {
            let rect = RectF::new(x, centre_y - BUTTON / 2.0, BUTTON, BUTTON);
            if hovered == Some(button) {
                self.ops.push(DrawOp::Fill { rect, radius: 4.0, colour: p.raised.with_alpha(40) });
            }
            let glyph = match button {
                Button::Pin if window.topmost => glyph::UNPIN,
                Button::Pin => glyph::PIN,
                Button::Minimise => glyph::MINIMISE,
                Button::Close => glyph::CLOSE,
            };
            self.glyph(rect, glyph, TextSize::Caption, p.text);
            self.buttons.push(ButtonHit { rect, index, button });
            x += BUTTON;
        }
        start
    }

    /// The icon and title, a pin when the window stays on top, then the buttons or a note, left to right.
    fn title_line(&mut self, line: RectF, window: &FlipWindow, index: usize, buttons: bool, hovered: Option<Button>) {
        let p = &self.theme.palette;
        let centre = line.y + line.h / 2.0;
        self.icon(RectF::new(line.x, centre - 8.0, 16.0, 16.0), window.icon, TextSize::Body);
        let mut x = line.x + 22.0;
        if window.topmost {
            self.glyph(RectF::new(x, line.y, 14.0, line.h), glyph::PIN, TextSize::Caption, p.text_muted);
            x += 18.0;
        }
        let mut right = line.right();
        if buttons {
            right = self.buttons(right, centre, window, index, hovered) - 4.0;
        } else if window.elsewhere {
            right = self.note_left_of(right, centre, self.elsewhere);
        } else if let Some(workspace) = &window.workspace {
            right = self.note_left_of(right, centre, &format!("Workspace {workspace}"));
        }
        self.text(RectF::new(x, line.y, right - x, line.h), &window.title, self.font(TextSize::Body, false), p.text);
    }

    /// A muted caption ending at `right`, when it leaves the title room; returns where the title must end.
    fn note_left_of(&mut self, right: f32, centre_y: f32, note: &str) -> f32 {
        let font = self.font(TextSize::Caption, false);
        let (w, h) = self.measure.text(note, &font);
        if right - w < 120.0 {
            return right;
        }
        let rect = RectF::new(right - w, centre_y - h / 2.0, w, h);
        self.ops.push(DrawOp::Text {
            rect,
            text: note.into(),
            font,
            colour: self.theme.palette.text_muted,
            centre: false,
        });
        right - w - 8.0
    }

    /// A tile: the title line over a live preview, or over the app's icon while the window is minimised.
    pub fn tile(&mut self, rect: RectF, window: &FlipWindow, index: usize, buttons: bool, hovered: Option<Button>) {
        let inner = rect.inset(TILE_INSET);
        self.title_line(RectF::new(inner.x, inner.y, inner.w, TITLE_HEIGHT), window, index, buttons, hovered);
        let top = inner.y + TITLE_HEIGHT + 6.0;
        let well = RectF::new(inner.x, top, inner.w, inner.bottom() - top);
        self.ops.push(DrawOp::Fill { rect: well, radius: 6.0, colour: self.theme.palette.raised.with_alpha(12) });
        if window.minimised {
            let side = 48.0;
            let icon = RectF::new(well.x + (well.w - side) / 2.0, well.y + (well.h - side) / 2.0, side, side);
            self.icon(icon, window.icon, TextSize::Title);
        } else {
            self.ops.push(DrawOp::Thumbnail { rect: well, window: window.id });
        }
    }

    /// A line: icon, title, and the app's name (with where the window is) on the right.
    fn line(&mut self, rect: RectF, window: &FlipWindow, index: usize, buttons: bool, hovered: Option<Button>) {
        let p = &self.theme.palette;
        let inner = RectF::new(rect.x + 10.0, rect.y, rect.w - 20.0, rect.h);
        let centre = inner.y + inner.h / 2.0;
        self.icon(RectF::new(inner.x, centre - 12.0, 24.0, 24.0), window.icon, TextSize::Subtitle);
        let mut x = inner.x + 34.0;
        if window.topmost {
            self.glyph(RectF::new(x, inner.y, 14.0, inner.h), glyph::PIN, TextSize::Caption, p.text_muted);
            x += 18.0;
        }
        let mut right = inner.right();
        if buttons {
            right = self.buttons(right, centre, window, index, hovered) - 8.0;
        }
        let mut note = window.app.clone();
        if window.minimised {
            note = join(note, "minimised");
        }
        if let Some(place) = away(window) {
            note = join(note, &place);
        }
        if !note.is_empty() {
            right = self.note_left_of(right, centre, &note);
        }
        self.text(RectF::new(x, inner.y, right - x, inner.h), &window.title, self.font(TextSize::Body, false), p.text);
    }
}

/// Where a window is that is not in sight: on another desktop, or on a workspace of Mochi Tiles.
fn away(window: &FlipWindow) -> Option<String> {
    if window.elsewhere {
        return Some("other desktop".into());
    }
    window.workspace.as_ref().map(|name| format!("workspace {name}"))
}

fn join(text: String, more: &str) -> String {
    if text.is_empty() { more.to_string() } else { format!("{text} · {more}") }
}

/// Windows for `mochi render flip` and the tests, the first in front.
fn sample_windows() -> Vec<FlipWindow> {
    let window = |id: isize, title: &str, app: &str| FlipWindow {
        id,
        title: title.into(),
        app: app.into(),
        icon: None,
        minimised: false,
        topmost: false,
        elsewhere: false,
        workspace: None,
    };
    let mut windows = vec![
        window(1, "lib.rs – mochi – Visual Studio Code", "Visual Studio Code"),
        window(2, "Mochi Shell – Firefox", "Firefox"),
        window(3, "PowerShell", "Terminal"),
        window(4, "Inbox – Outlook", "Outlook"),
        window(5, "Downloads", "File Explorer"),
        window(6, "Spotify Premium", "Spotify"),
        window(7, "notes.txt – Notepad", "Notepad"),
    ];
    windows[2].topmost = true;
    windows[4].minimised = true;
    windows[6].elsewhere = true;
    windows[3].workspace = Some("mail".into());
    windows
}

/// Named looks for `mochi render flip`: each layout, a filter, one that matches nothing, and Ctrl+Alt+Tab's.
pub fn samples() -> Vec<(&'static str, Snapshot)> {
    let opened = |sticky: bool| {
        let mut state = State::default();
        state.open(sample_windows(), false, sticky, true);
        state
    };
    let snapshot = |state: State, layout: Layout| Snapshot { state, layout, hover: Hover::default() };
    let mut filtered = opened(false);
    for ch in "fi".chars() {
        filtered.type_char(ch);
    }
    let mut nothing = opened(false);
    nothing.type_char('z');
    nothing.type_char('z');
    let mut pointed = snapshot(opened(false), Layout::Grid);
    pointed.hover = Hover { window: Some(3), button: Some(Button::Close) };
    vec![
        ("grid", snapshot(opened(false), Layout::Grid)),
        ("grid-pointed", pointed),
        ("strip", snapshot(opened(false), Layout::Strip)),
        ("list", snapshot(opened(false), Layout::List)),
        ("icons", snapshot(opened(false), Layout::Icons)),
        ("filtered", snapshot(filtered, Layout::List)),
        ("nothing", snapshot(nothing, Layout::Grid)),
        ("sticky", snapshot(opened(true), Layout::Grid)),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fixed;

    impl Measure for Fixed {
        fn text(&self, text: &str, font: &Font) -> (f32, f32) {
            (text.chars().count() as f32 * font.size * 0.5, font.size * 1.3)
        }
    }

    fn windows(count: usize) -> Vec<FlipWindow> {
        sample_windows()
            .into_iter()
            .cycle()
            .take(count)
            .enumerate()
            .map(|(i, w)| FlipWindow { id: i as isize, ..w })
            .collect()
    }

    #[test]
    fn every_look_stays_inside_its_room_and_marks_the_chosen_window() {
        let theme = Theme::default();
        for room in [(1280.0 / 2.0, 680.0 / 2.0), (1920.0, 1032.0), (800.0, 600.0)] {
            for (name, snapshot) in samples() {
                let look = look(&snapshot.state, snapshot.layout, snapshot.hover, room, &theme, &Fixed);
                assert!(look.width <= room.0.max(MIN_WIDTH) + 0.5, "{name} in {room:?}: {} wide", look.width);
                let inside = |r: &RectF| {
                    r.x >= -0.01 && r.y >= -0.01 && r.right() <= look.width + 0.5 && r.bottom() <= look.height + 0.5
                };
                for op in &look.ops {
                    let rect = op.rect();
                    assert!(inside(&rect), "{name} in {room:?}: {op:?} sticks out of {}x{}", look.width, look.height);
                }
                if let Some(selected) = snapshot.state.selected {
                    assert!(look.tiles.iter().any(|t| t.index == selected), "{name} in {room:?}: chosen not shown");
                }
            }
        }
    }

    #[test]
    fn many_windows_scroll_to_keep_the_chosen_one_on_show() {
        let theme = Theme::default();
        for layout in [Layout::Grid, Layout::Strip, Layout::List, Layout::Icons] {
            let mut state = State::default();
            state.open(windows(200), true, false, true);
            assert_eq!(state.selected, Some(199));
            let look = look(&state, layout, Hover::default(), (1280.0, 720.0), &theme, &Fixed);
            assert!(look.height <= 720.0 && look.width <= 1280.0, "{layout:?}");
            assert!(look.tiles.len() < 200, "{layout:?} shows only what fits");
            assert!(look.tiles.iter().any(|t| t.index == 199), "{layout:?} scrolled to the last window");
            assert!(look.columns >= 1);
        }
    }

    #[test]
    fn previews_only_in_grid_and_strip_and_never_for_minimised_windows() {
        let theme = Theme::default();
        for (name, snapshot) in samples() {
            let look = look(&snapshot.state, snapshot.layout, snapshot.hover, (1920.0, 1032.0), &theme, &Fixed);
            let previews: Vec<isize> = look
                .ops
                .iter()
                .filter_map(|op| if let DrawOp::Thumbnail { window, .. } = op { Some(*window) } else { None })
                .collect();
            assert_eq!(
                !previews.is_empty(),
                snapshot.layout.previews() && !snapshot.state.shown().is_empty(),
                "{name}"
            );
            assert!(!previews.contains(&5), "{name}: the minimised window gets its icon");
        }
    }

    #[test]
    fn buttons_only_on_the_chosen_and_pointed_windows() {
        let theme = Theme::default();
        let (_, pointed) = samples().into_iter().find(|(name, _)| *name == "grid-pointed").unwrap();
        let look = look(&pointed.state, pointed.layout, pointed.hover, (1920.0, 1032.0), &theme, &Fixed);
        let mut owners: Vec<usize> = look.buttons.iter().map(|b| b.index).collect();
        owners.dedup();
        assert_eq!(owners, [1, 3]);
        assert_eq!(look.buttons.len(), 6);
    }
}
