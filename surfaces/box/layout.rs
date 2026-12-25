//! Where everything in Box sits, and which of it the arrow keys reach next.
//!
//! The header, recent files, account and power buttons have fixed places; without recent files, the account and power
//! are a line along the bottom instead of a column at the right. The main area is a list of rows (headings,
//! lines of tiles, lines of apps) that scrolls by whole rows, so nothing is ever drawn half.

use mochi_core::pins::{Tile, TileId};
use mochi_glaze::{TextSize, Theme};
use mochi_ui::{Font, Measure, RectF};

use crate::logic::{Id, POWER, Page, State};

/// Space between the window's edge and what is in it, DIPs.
pub const PAD: f32 = 12.0;
pub const GAP: f32 = 8.0;
/// Icons of tiles and of rows, DIPs.
pub const TILE_ICON: f32 = 32.0;
pub const ROW_ICON: f32 = 24.0;
/// The narrowest tile and app row at the usual text size, DIPs.
const TILE_WIDTH: f32 = 92.0;
const APP_WIDTH: f32 = 200.0;
const MENU_WIDTH: f32 = 240.0;

/// The parts of the window the arrow keys move between.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Area {
    Header,
    Main,
    Side,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dir {
    Left,
    Right,
    Up,
    Down,
}

/// Something with a fixed place.
#[derive(Clone, Debug, PartialEq)]
pub struct Fixed {
    pub id: Id,
    pub rect: RectF,
    area: Area,
}

/// A row of the main area. `y` counts from the first row's top.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    y: f32,
    h: f32,
    /// A letter over the apps that start with it, which nothing can be done to.
    pub letter: Option<String>,
    /// What is in it, each with its left edge and width.
    cells: Vec<(Id, f32, f32)>,
}

/// Something in the window that answers clicks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placed<'a> {
    pub id: &'a Id,
    /// Where it is, or for a scrolled-away one would be.
    pub rect: RectF,
    pub area: Area,
    /// Its row in the main area.
    pub row: Option<usize>,
    pub visible: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    pub width: f32,
    pub height: f32,
    /// The header's room for words, between a folder's Back button and the pages.
    pub words: RectF,
    pub main: RectF,
    pub side: RectF,
    /// Over the recent files, when there are any.
    pub recent_title: Option<RectF>,
    pub fixed: Vec<Fixed>,
    pub rows: Vec<Row>,
    /// The first row on show and how many are.
    pub scroll: usize,
    pub shown: usize,
}

/// The menu of an item, over everything else.
#[derive(Clone, Debug, PartialEq)]
pub struct MenuLayout {
    pub rect: RectF,
    /// Entries on show, by index.
    pub rows: Vec<(usize, RectF)>,
}

/// Heights that follow the text size.
struct Heights {
    header: f32,
    heading: f32,
    tile: f32,
    row: f32,
}

fn line(theme: &Theme, size: TextSize) -> f32 {
    (theme.text_size(size) * 1.4).ceil()
}

impl Heights {
    fn of(theme: &Theme) -> Self {
        let body = line(theme, TextSize::Body);
        Self {
            header: (line(theme, TextSize::Subtitle) + 24.0).max(52.0),
            heading: body + 12.0,
            tile: 10.0 + TILE_ICON + 6.0 + line(theme, TextSize::Caption) + 8.0,
            row: (body + 14.0).max(38.0),
        }
    }
}

/// Lays Box out in `size` DIPs.
pub fn layout(state: &State, size: (f32, f32), theme: &Theme, measure: &dyn Measure) -> Layout {
    let heights = Heights::of(theme);
    let (width, height) = size;
    let mut fixed = Vec::new();

    // The header: Back in a folder, words, then the pages from the right.
    let font = Font { family: theme.font.clone(), size: theme.text_size(TextSize::Body), bold: true };
    let tab_height = (heights.header - 20.0).min(heights.row);
    let tab_y = ((heights.header - tab_height) / 2.0).round();
    let mut right = width - PAD;
    let mut tabs = Vec::new();
    for page in [Page::All, Page::Pinned] {
        let w = measure.text(page.title(), &font).0.ceil() + 24.0;
        right -= w;
        tabs.push(Fixed { id: Id::Page(page), rect: RectF::new(right, tab_y, w, tab_height), area: Area::Header });
        right -= 4.0;
    }
    let mut left = PAD;
    if matches!(state.page, Page::Folder(_)) {
        let rect = RectF::new(left, tab_y, tab_height, tab_height);
        fixed.push(Fixed { id: Id::Back, rect, area: Area::Header });
        left += tab_height + GAP;
    }
    fixed.extend(tabs.into_iter().rev());
    let words = RectF::new(left, 0.0, (right - GAP - left).max(0.0), heights.header);

    // The side: recent files from the top, account and power at the bottom; or those two in a line below the rest.
    let top = heights.header + PAD;
    let bottom = height - PAD;
    let power_y = bottom - heights.row;
    let side_width = (width * 0.3).clamp(120.0, 216.0);
    let (side, main, account, power) = if state.recent_column {
        let side = RectF::new(width - PAD - side_width, top, side_width, (bottom - top).max(0.0));
        let main = RectF::new(PAD, top, (side.x - 2.0 * PAD - PAD).max(1.0), side.h);
        let account = RectF::new(side.x, power_y - 4.0 - heights.row, side.w, heights.row);
        (side, main, account, RectF::new(side.x, power_y, side.w, heights.row))
    } else {
        let side = RectF::new(PAD, power_y, (width - 2.0 * PAD).max(0.0), heights.row);
        let main = RectF::new(PAD, top, side.w, (power_y - 2.0 * GAP - top).max(0.0));
        let power = (heights.row * POWER.len() as f32).min(side.w * 0.6);
        let account = RectF::new(PAD, power_y, side_width.min(side.w - power - GAP), heights.row);
        (side, main, account, RectF::new(side.right() - power, power_y, power, heights.row))
    };
    let mut recent_title = None;
    let mut y = top + heights.heading;
    for path in &state.recent {
        if y + heights.row > account.y - GAP {
            break;
        }
        recent_title = Some(RectF::new(side.x, top, side.w, heights.heading));
        let rect = RectF::new(side.x, y, side.w, heights.row);
        fixed.push(Fixed { id: Id::Recent(path.clone()), rect, area: Area::Side });
        y += heights.row;
    }
    fixed.push(Fixed { id: Id::Account, rect: account, area: Area::Side });
    let button = power.w / POWER.len() as f32;
    for i in 0..POWER.len() {
        let rect = RectF::new(power.x + i as f32 * button, power.y, button, power.h);
        fixed.push(Fixed { id: Id::Power(i), rect, area: Area::Side });
    }

    let rows = rows(state, main, &heights, theme.font_size / 13.0);
    let mut layout = Layout { width, height, words, main, side, recent_title, fixed, rows, scroll: 0, shown: 0 };
    layout.scroll_to(state.scroll);
    layout
}

fn rows(state: &State, main: RectF, heights: &Heights, text: f32) -> Vec<Row> {
    let mut rows = Rows { main, rows: Vec::new(), y: 0.0 };
    let text = text.max(1.0);
    match &state.page {
        Page::Pinned => {
            for group in &state.pins.groups {
                let tiles: Vec<Id> = group.tiles.iter().filter(|tile| state.is_shown(tile)).map(tile_id).collect();
                if !tiles.is_empty() {
                    rows.whole(Id::Group(group.name.clone()), heights.heading);
                    rows.cells(tiles, TILE_WIDTH * text, heights.tile);
                }
            }
        }
        Page::Folder(name) => {
            let pins = state.pins.folder(name).map_or(&[][..], |folder| &folder.pins);
            let shown = pins.iter().filter(|key| state.look_of(key).is_some());
            rows.cells(shown.map(|key| Id::Pin(key.clone())).collect(), TILE_WIDTH * text, heights.tile);
        }
        Page::All => {
            // Digits and signs come before the letters, which Start's order mostly does as well.
            let letter = |name: &str| {
                let first = name.trim_start().chars().next().unwrap_or('#');
                if first.is_alphabetic() { first.to_uppercase().collect() } else { "#".to_string() }
            };
            let mut apps: Vec<(String, &str)> =
                state.apps.iter().map(|app| (letter(&app.name), app.id.as_str())).collect();
            apps.sort_by_key(|(letter, _)| letter != "#");
            for part in apps.chunk_by(|a, b| a.0 == b.0) {
                rows.letter(part[0].0.clone(), heights.heading);
                rows.cells(part.iter().map(|(_, id)| Id::Pin(id.to_string())).collect(), APP_WIDTH * text, heights.row);
            }
        }
    }
    rows.rows
}

fn tile_id(tile: &Tile) -> Id {
    match tile.id() {
        TileId::Pin(key) => Id::Pin(key),
        TileId::Folder(name) => Id::Folder(name),
    }
}

/// Stacks rows.
struct Rows {
    main: RectF,
    rows: Vec<Row>,
    y: f32,
}

impl Rows {
    fn push(&mut self, h: f32, letter: Option<String>, cells: Vec<(Id, f32, f32)>) {
        self.rows.push(Row { y: self.y, h, letter, cells });
        self.y += h;
    }

    fn whole(&mut self, id: Id, h: f32) {
        self.push(h, None, vec![(id, self.main.x, self.main.w)]);
    }

    fn letter(&mut self, letter: String, h: f32) {
        self.push(h, Some(letter), Vec::new());
    }

    /// Lines of equally wide cells, each at least `min` wide.
    fn cells(&mut self, ids: Vec<Id>, min: f32, h: f32) {
        let columns = ((self.main.w / min) as usize).max(1);
        let w = self.main.w / columns as f32;
        let mut ids = ids.into_iter().peekable();
        while ids.peek().is_some() {
            let line = ids.by_ref().take(columns).enumerate();
            let cells = line.map(|(i, id)| (id, self.main.x + i as f32 * w, w)).collect();
            self.push(h, None, cells);
        }
    }
}

impl Layout {
    /// The account and power are a line below the main area, not a column beside it.
    pub fn side_below(&self) -> bool {
        self.side.y >= self.main.bottom()
    }

    /// The furthest the rows scroll: until the last one shows.
    pub fn last_scroll(&self) -> usize {
        let Some(last) = self.rows.last() else { return 0 };
        let total = last.y + last.h;
        self.rows.iter().position(|row| total - row.y <= self.main.h).unwrap_or(self.rows.len() - 1)
    }

    fn scroll_to(&mut self, row: usize) {
        self.scroll = row.min(self.last_scroll());
        let from = self.rows.get(self.scroll).map_or(0.0, |row| row.y);
        self.shown =
            self.rows[self.scroll..].iter().take_while(|row| row.y + row.h - from <= self.main.h + 0.5).count();
    }

    /// Where row `index` is, or would be if nothing cut the rows off.
    pub fn row_rect(&self, index: usize) -> RectF {
        let from = self.rows[self.scroll].y;
        let row = &self.rows[index];
        RectF::new(self.main.x, self.main.y + row.y - from, self.main.w, row.h)
    }

    pub fn visible_rows(&self) -> std::ops::Range<usize> {
        self.scroll..self.scroll + self.shown
    }

    /// Everything that answers clicks, in Tab order.
    pub fn placed(&self) -> impl Iterator<Item = Placed<'_>> {
        let fixed = |area| {
            self.fixed.iter().filter(move |f| f.area == area).map(|f| Placed {
                id: &f.id,
                rect: f.rect,
                area: f.area,
                row: None,
                visible: true,
            })
        };
        let main = self.rows.iter().enumerate().flat_map(|(i, row)| {
            let (rect, visible) = (self.row_rect(i), self.visible_rows().contains(&i));
            row.cells.iter().map(move |(id, x, w)| Placed {
                id,
                rect: RectF::new(*x, rect.y, *w, rect.h),
                area: Area::Main,
                row: Some(i),
                visible,
            })
        });
        fixed(Area::Header).chain(main).chain(fixed(Area::Side))
    }

    pub fn find(&self, id: &Id) -> Option<Placed<'_>> {
        self.placed().find(|placed| placed.id == id)
    }

    pub fn hit(&self, x: f32, y: f32) -> Option<&Id> {
        self.placed().find(|placed| placed.visible && placed.rect.contains(x, y)).map(|placed| placed.id)
    }

    /// The scroll that shows row `index`, moving as little as possible; a heading right above it comes along.
    pub fn reveal(&self, index: usize) -> usize {
        let Some(row) = self.rows.get(index) else { return self.scroll };
        let from = match index.checked_sub(1) {
            Some(above) if self.is_heading(above) => above,
            _ => index,
        };
        if from < self.scroll {
            return from;
        }
        (self.scroll..=index).find(|s| row.y + row.h - self.rows[*s].y <= self.main.h + 0.5).unwrap_or(index)
    }

    fn is_heading(&self, index: usize) -> bool {
        let row = &self.rows[index];
        row.letter.is_some() || matches!(row.cells[..], [(Id::Group(_), ..)])
    }

    /// The first thing the arrow keys reach.
    pub fn first(&self) -> Option<Placed<'_>> {
        self.placed()
            .filter(|placed| placed.visible && placed.area == Area::Main)
            .find(|placed| !matches!(placed.id, Id::Group(_)))
            .or_else(|| self.placed().next())
    }

    /// What Tab (or Shift+Tab, `back`) reaches from `from`, going round at the ends.
    pub fn tab(&self, from: Option<&Id>, back: bool) -> Option<Placed<'_>> {
        let all: Vec<Placed> = self.placed().collect();
        let at = from.and_then(|id| all.iter().position(|placed| placed.id == id));
        let step = if back { -1 } else { 1 };
        match at {
            Some(at) => all.get((at as i64 + step).rem_euclid(all.len() as i64) as usize).copied(),
            None => self.first(),
        }
    }

    /// What an arrow key reaches from `from`: the nearest in its own area, else across to another one.
    pub fn step(&self, from: Option<&Id>, dir: Dir) -> Option<Placed<'_>> {
        let Some(from) = from.and_then(|id| self.find(id)) else { return self.first() };
        let vertical = matches!(dir, Dir::Up | Dir::Down);
        let same = self
            .placed()
            .filter(|to| to.area == from.area)
            // Left and right stay in the row; the end of one leads to the next area.
            .filter(|to| vertical || apart(from.rect.y, from.rect.bottom(), to.rect.y, to.rect.bottom()) == 0.0);
        nearest(from.rect, dir, same).or_else(|| match (from.area, dir) {
            (Area::Header, Dir::Down) => self.first(),
            (Area::Main, Dir::Down) if self.side_below() => {
                nearest(from.rect, dir, self.placed().filter(|to| to.area == Area::Side))
            }
            (Area::Main | Area::Side, Dir::Up) => {
                let main = self.placed().filter(|to| self.side_below() && to.visible && to.area == Area::Main);
                let main = if from.area == Area::Side { nearest(from.rect, dir, main) } else { None };
                main.or_else(|| nearest(from.rect, dir, self.placed().filter(|to| to.area == Area::Header)))
            }
            (Area::Main | Area::Side, Dir::Left | Dir::Right) if !self.side_below() => {
                let others = self.placed().filter(|to| to.visible && to.area != from.area && to.area != Area::Header);
                nearest(from.rect, dir, others)
            }
            _ => None,
        })
    }

    /// The main area's thing `rows` rows of things on (or back, below zero) from `from`, stopping at the ends.
    pub fn page(&self, from: Option<&Id>, rows: i64) -> Option<Placed<'_>> {
        let from = from.and_then(|id| self.find(id)).filter(|placed| placed.row.is_some()).or_else(|| self.first())?;
        let wanted = from.row? as i64 + rows;
        let main = self.placed().filter(|to| to.row.is_some() && !matches!(to.id, Id::Group(_)));
        main.min_by_key(|to| {
            let off = (to.row.map_or(0, |row| row as i64) - wanted).abs();
            (off, (to.rect.x - from.rect.x).abs() as i64)
        })
    }
}

/// How far apart two spans are; 0 when they overlap.
fn apart(a: f32, a_end: f32, b: f32, b_end: f32) -> f32 {
    // Neighbours share an edge, which is no overlap.
    if a + 0.5 < b_end && b + 0.5 < a_end { 0.0 } else { (b - a_end).max(a - b_end).max(1.0) }
}

/// The nearest of `to` in direction `dir`, straight ahead before off to a side.
fn nearest<'a>(from: RectF, dir: Dir, to: impl Iterator<Item = Placed<'a>>) -> Option<Placed<'a>> {
    let centre = |r: RectF| (r.x + r.w / 2.0, r.y + r.h / 2.0);
    let (x, y) = centre(from);
    let score = |r: RectF| {
        let (cx, cy) = centre(r);
        // Sideways, what counts is the way from this one's middle to the other's nearest part.
        let (ahead, aside) = match dir {
            Dir::Left => (x - cx, apart(from.y, from.bottom(), r.y, r.bottom())),
            Dir::Right => (cx - x, apart(from.y, from.bottom(), r.y, r.bottom())),
            Dir::Up => (y - cy, (x - x.clamp(r.x, r.right())).abs()),
            Dir::Down => (cy - y, (x - x.clamp(r.x, r.right())).abs()),
        };
        (ahead > 1.0).then_some(match dir {
            Dir::Up | Dir::Down => ahead * 8.0 + aside,
            Dir::Left | Dir::Right => ahead + aside * 8.0,
        })
    };
    to.filter_map(|placed| score(placed.rect).map(|score| (score, placed)))
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, placed)| placed)
}

/// Lays out the open menu near its anchor, inside the window; long menus scroll to their selection.
pub fn menu(state: &State, layout: &Layout, theme: &Theme) -> Option<MenuLayout> {
    let menu = state.menu.as_ref()?;
    let h = line(theme, TextSize::Body) + 12.0;
    let room = layout.height - 2.0 * PAD - GAP;
    let count = menu.items.len().min(((room / h) as usize).max(1));
    let first = (menu.selected + 1).saturating_sub(count);
    let w = (MENU_WIDTH * (theme.font_size / 13.0).max(1.0)).min(layout.width - 2.0 * PAD);
    let height = count as f32 * h + GAP;
    let x = menu.anchor.0.min(layout.width - PAD - w).max(PAD);
    let y = menu.anchor.1.min(layout.height - PAD - height).max(PAD);
    let row = |i: usize| (first + i, RectF::new(x + 4.0, y + 4.0 + i as f32 * h, w - 8.0, h));
    Some(MenuLayout { rect: RectF::new(x, y, w, height), rows: (0..count).map(row).collect() })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::logic::tests::{pin, state};
    use mochi_core::pins::PinEdit;

    pub(crate) struct Fixedwidth;

    impl Measure for Fixedwidth {
        fn text(&self, text: &str, font: &Font) -> (f32, f32) {
            (text.chars().count() as f32 * font.size * 0.5, font.size * 1.3)
        }
    }

    pub(crate) fn lay(state: &State) -> Layout {
        layout(state, (720.0, 560.0), &Theme::default(), &Fixedwidth)
    }

    fn step(layout: &Layout, from: &Id, dir: Dir) -> Option<Id> {
        layout.step(Some(from), dir).map(|placed| placed.id.clone())
    }

    #[test]
    fn everything_has_its_own_place_inside() {
        let mut s = state(60);
        for i in 0..40 {
            s.pins.apply(&PinEdit::Pin(format!("app {i:02}")));
        }
        for (page, recent) in [(Page::Pinned, true), (Page::All, true), (Page::Pinned, false), (Page::All, false)] {
            s.page = page;
            s.recent_column = recent;
            if !recent {
                s.recent.clear();
            }
            for size in [(720.0, 560.0), (616.0, 316.0), (376.0, 256.0)] {
                for font_size in [9.0, 13.0, 24.0] {
                    let theme = Theme { font_size, ..Theme::default() };
                    let layout = layout(&s, size, &theme, &Fixedwidth);
                    assert!(layout.shown > 0, "{size:?} at {font_size} shows nothing");
                    let visible: Vec<Placed> = layout.placed().filter(|placed| placed.visible).collect();
                    for (i, a) in visible.iter().enumerate() {
                        let r = a.rect;
                        assert!(
                            r.x >= 0.0 && r.y >= 0.0 && r.right() <= size.0 + 0.5 && r.bottom() <= size.1 + 0.5,
                            "{:?} sticks out of {size:?} at {font_size}: {r:?}",
                            a.id
                        );
                        for b in &visible[i + 1..] {
                            let apart = r.right() <= b.rect.x + 0.5
                                || b.rect.right() <= r.x + 0.5
                                || r.bottom() <= b.rect.y + 0.5
                                || b.rect.bottom() <= r.y + 0.5;
                            assert!(apart, "{:?} and {:?} overlap in {size:?} at {font_size}", a.id, b.id);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn apps_go_under_their_letters() {
        let mut s = state(0);
        s.apps = ["7-Zip", "Alpha", "apple", "Édith", "_tool"].map(crate::logic::tests::app).into();
        s.page = Page::All;
        let layout = lay(&s);
        let letters: Vec<&str> = layout.rows.iter().filter_map(|row| row.letter.as_deref()).collect();
        assert_eq!(letters, ["#", "A", "É"]);
        let ids: Vec<&Id> = layout.placed().filter(|p| p.area == Area::Main).map(|p| p.id).collect();
        assert_eq!(ids, [&pin("7-Zip"), &pin("_tool"), &pin("Alpha"), &pin("apple"), &pin("Édith")]);
    }

    #[test]
    fn arrows_walk_the_tiles_and_cross_to_the_side() {
        let mut s = state(20);
        for i in 0..7 {
            s.pins.apply(&PinEdit::Pin(format!("app 0{i}")));
        }
        s.pins.apply(&PinEdit::NewGroup(TileId::Pin("app 06".into())));
        let layout = lay(&s);
        // Four tiles a row in 456 DIPs.
        assert_eq!(layout.step(None, Dir::Down).unwrap().id, &pin("app 00"));
        assert_eq!(step(&layout, &pin("app 00"), Dir::Right), Some(pin("app 01")));
        assert_eq!(step(&layout, &pin("app 00"), Dir::Left), None);
        assert_eq!(step(&layout, &pin("app 01"), Dir::Down), Some(pin("app 05")));
        assert_eq!(step(&layout, &pin("app 05"), Dir::Down), Some(Id::Group("Group".into())));
        assert_eq!(step(&layout, &pin("app 05"), Dir::Up), Some(pin("app 01")));
        assert_eq!(step(&layout, &Id::Group("Pinned".into()), Dir::Up), Some(Id::Page(Page::Pinned)));
        assert_eq!(step(&layout, &Id::Page(Page::Pinned), Dir::Down), Some(pin("app 00")));
        let side = step(&layout, &pin("app 03"), Dir::Right).unwrap();
        assert!(matches!(side, Id::Recent(_)), "{side:?}");
        assert!(matches!(step(&layout, &side, Dir::Left), Some(Id::Pin(_))));
        assert_eq!(step(&layout, &Id::Account, Dir::Down), Some(Id::Power(2)));
        assert_eq!(step(&layout, &Id::Power(2), Dir::Right), Some(Id::Power(3)));
        assert_eq!(step(&layout, &Id::Power(2), Dir::Down), None);
    }

    #[test]
    fn without_recent_files_the_account_and_power_are_below() {
        let mut s = state(20);
        (s.recent_column, s.recent) = (false, Vec::new());
        for i in 0..9 {
            s.pins.apply(&PinEdit::Pin(format!("app 0{i}")));
        }
        let layout = lay(&s);
        assert!(layout.side_below());
        assert_eq!(layout.main.w, 720.0 - 2.0 * PAD, "the whole width");
        // Seven tiles a row; the second one has two.
        assert_eq!(step(&layout, &pin("app 06"), Dir::Right), None);
        assert_eq!(step(&layout, &pin("app 07"), Dir::Down), Some(Id::Account));
        assert_eq!(step(&layout, &Id::Account, Dir::Right), Some(Id::Power(0)));
        assert_eq!(step(&layout, &Id::Power(0), Dir::Left), Some(Id::Account));
        assert_eq!(step(&layout, &Id::Account, Dir::Up), Some(pin("app 08")), "above its middle");
        assert_eq!(step(&layout, &Id::Account, Dir::Down), None);
    }

    #[test]
    fn tab_goes_round_everything() {
        let s = state(3);
        let layout = lay(&s);
        let count = layout.placed().count();
        let first = layout.placed().next().unwrap().id.clone();
        let mut at = first.clone();
        for _ in 0..count {
            at = layout.tab(Some(&at), false).unwrap().id.clone();
        }
        assert_eq!(at, first);
        let last = layout.tab(Some(&first), true).unwrap().id.clone();
        assert_eq!(last, Id::Power(POWER.len() - 1));
    }

    #[test]
    fn scrolling_stops_with_the_last_row_and_reveals_rows() {
        let mut s = state(90);
        s.page = Page::All;
        s.scroll = 9999;
        let layout = lay(&s);
        assert_eq!(layout.scroll, layout.last_scroll());
        assert_eq!(layout.visible_rows().end, layout.rows.len());
        // Row 1 is the first line of apps, under its letter.
        assert_eq!(layout.reveal(1), 0);
        s.scroll = 0;
        let layout = lay(&s);
        let next = layout.shown;
        assert_eq!(layout.reveal(next - 1), 0, "already on show");
        s.scroll = layout.reveal(next);
        assert!(s.scroll > 0 && lay(&s).visible_rows().contains(&next));
        let end = layout.page(None, 10_000).unwrap();
        assert_eq!(end.row, Some(layout.rows.len() - 1));
    }
}
