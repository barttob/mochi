//! What Spread draws, over the whole work area of a screen: the filter line, the virtual desktops along one edge, and
//! every window as a live preview, as large as they all fit.

use mochi_core::config::Edge;
use mochi_core::events::{FlipWindow, SpreadNews, SpreadWindow};
use mochi_flip::view::{ButtonHit, Draw, Hover, TileHit};
use mochi_glaze::{Rgba, TextSize, Theme};
use mochi_ui::{DrawOp, Measure, RectF, glyph};

use crate::logic::{Spot, SpotHit, State};

const PAD: f32 = 20.0;
const GAP: f32 = 12.0;
const HEADER: f32 = 36.0;
const HEADER_WIDTH: f32 = 420.0;
/// A desktop in the strip.
const DESKTOP: (f32, f32) = (164.0, 64.0);
const NEW: f32 = 40.0;
const DESKTOP_ICON: f32 = 18.0;
/// A tile's width at least and at most, and its width over its height.
const TILE: (f32, f32) = (150.0, 640.0);
const SHAPE: f32 = 1.42;

/// The colour behind everything. Nearly solid even with glass elsewhere: over a whole screen of bright windows, text
/// on glass is hard to read.
pub fn backdrop(theme: &Theme) -> Rgba {
    theme.palette.surface.with_alpha(240)
}

/// What Spread draws, DIPs from the work area's top left, without its panel.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Look {
    pub ops: Vec<DrawOp>,
    pub tiles: Vec<TileHit>,
    pub buttons: Vec<ButtonHit>,
    pub spots: Vec<SpotHit>,
    /// Windows per row, for Up and Down.
    pub columns: usize,
}

/// What is under the pointer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Pointed {
    pub window: Hover,
    pub spot: Option<Spot>,
}

/// How many tiles go in a row, how many rows show, and a tile's size: the largest with which all `count` fit `area`,
/// or the smallest there are when they do not.
fn arrange(count: usize, area: RectF) -> (usize, usize, f32, f32) {
    let height = |w: f32| w / SHAPE;
    let mut best: Option<(usize, usize, f32)> = None;
    for columns in 1..=count.max(1) {
        let rows = count.max(1).div_ceil(columns);
        let across = (area.w + GAP) / columns as f32 - GAP;
        let down = ((area.h + GAP) / rows as f32 - GAP) * SHAPE;
        let w = across.min(down).min(TILE.1);
        if w >= TILE.0 && best.is_none_or(|(.., most)| w > most) {
            best = Some((columns, rows, w));
        }
    }
    let (columns, rows, w) = best.unwrap_or_else(|| {
        let w = TILE.0.min(area.w);
        let columns = (((area.w + GAP) / (w + GAP)) as usize).max(1);
        (columns, (((area.h + GAP) / (height(w) + GAP)) as usize).max(1), w)
    });
    (columns, rows, w, height(w).min(area.h))
}

/// Spread's look for `state` over `size` DIPs, with the desktops at `edge`.
pub fn look(
    state: &State,
    edge: Edge,
    pointed: Pointed,
    size: (f32, f32),
    theme: &Theme,
    measure: &dyn Measure,
) -> Look {
    let (width, height) = size;
    let mut draw = Draw::new(theme, measure);
    let all = RectF::new(PAD, PAD, width - 2.0 * PAD, height - 2.0 * PAD);
    // The strip takes one side of the window, the filter line the top of what is left, the windows the rest.
    let (strip, rest) = match edge {
        Edge::Top => {
            let top = DESKTOP.1 + GAP;
            (RectF { h: DESKTOP.1, ..all }, RectF { y: all.y + top, h: all.h - top, ..all })
        }
        Edge::Bottom => {
            let top = all.h - DESKTOP.1;
            (RectF { y: all.y + top, h: DESKTOP.1, ..all }, RectF { h: top - GAP, ..all })
        }
        Edge::Left => {
            let left = DESKTOP.0 + GAP;
            (RectF { w: DESKTOP.0, ..all }, RectF { x: all.x + left, w: all.w - left, ..all })
        }
        Edge::Right => {
            let left = all.w - DESKTOP.0;
            (RectF { x: all.x + left, w: DESKTOP.0, ..all }, RectF { w: left - GAP, ..all })
        }
    };
    let spots = desktops(&mut draw, state, strip, edge.is_vertical(), pointed.spot, theme);
    let line = HEADER_WIDTH.min(rest.w);
    draw.header(&state.flip, RectF::new(rest.x + (rest.w - line) / 2.0, rest.y, line, HEADER - 8.0));
    let area = RectF { y: rest.y + HEADER, h: (rest.h - HEADER).max(1.0), ..rest };

    let shown = state.flip.shown();
    if shown.is_empty() {
        let text =
            if state.flip.windows.is_empty() { "No windows" } else { "No window matches; Enter looks for it with Pop" };
        let font = draw.font(TextSize::Subtitle, false);
        draw.ops.push(DrawOp::Text {
            rect: RectF { h: area.h.min(80.0), ..area },
            text: text.into(),
            font,
            colour: theme.palette.text_muted,
            centre: true,
        });
        return Look { ops: draw.ops, spots, columns: 1, ..Look::default() };
    }
    let (columns, rows, w, h) = arrange(shown.len(), area);
    // Scroll by whole rows just far enough to show the chosen window.
    let place = state.flip.place().unwrap_or(0);
    let first = (place / columns + 1).saturating_sub(rows) * columns;
    let on_show = &shown[first..shown.len().min(first + columns * rows)];
    let lines = on_show.len().div_ceil(columns);
    let top = area.y + ((area.h - (lines as f32 * (h + GAP) - GAP)) / 2.0).max(0.0);
    let mut tiles = Vec::with_capacity(on_show.len());
    for (row, line) in on_show.chunks(columns).enumerate() {
        // A last row that is not full is centred too.
        let left = area.x + (area.w - (line.len() as f32 * (w + GAP) - GAP)) / 2.0;
        for (column, &index) in line.iter().enumerate() {
            let rect = RectF::new(left + column as f32 * (w + GAP), top + row as f32 * (h + GAP), w, h);
            let window = &state.flip.windows[index];
            let dragged = state.drag.as_ref().map(|drag| drag.index);
            let chosen = dragged.or(state.flip.selected) == Some(index);
            let under = pointed.window.window == Some(index) && state.drag.is_none();
            draw.back(rect, chosen, under);
            let place = state.desktop_of(window.id);
            draw.elsewhere = state.desktops.list.get(place).map_or("Other desktop", |desktop| desktop.name.as_str());
            let button = if under { pointed.window.button } else { None };
            draw.tile(rect, window, index, (chosen || under) && dragged.is_none(), button);
            tiles.push(TileHit { rect, index });
        }
    }
    Look { ops: draw.ops, tiles, buttons: draw.buttons, spots, columns }
}

/// The desktops, each with its name and its windows' icons, then the one that adds another. They get narrower (or
/// lower) when there are many.
fn desktops(
    draw: &mut Draw,
    state: &State,
    strip: RectF,
    vertical: bool,
    pointed: Option<Spot>,
    theme: &Theme,
) -> Vec<SpotHit> {
    let p = &theme.palette;
    let count = state.desktops.list.len() as f32;
    let (room, one) = if vertical { (strip.h, DESKTOP.1) } else { (strip.w, DESKTOP.0) };
    let one = one.min(((room - NEW) / count - GAP).max(8.0));
    let total = count * (one + GAP) + NEW;
    let mut at = if vertical { strip.y } else { strip.x + (strip.w - total) / 2.0 };
    let mut next = |length: f32| {
        let rect =
            if vertical { RectF::new(strip.x, at, strip.w, length) } else { RectF::new(at, strip.y, length, strip.h) };
        at += length + GAP;
        rect
    };
    let radius = (theme.radius * 0.8).round();
    let over = state.drag.as_ref().and_then(|drag| drag.over);
    let mut spots = Vec::new();
    for (index, desktop) in state.desktops.list.iter().enumerate() {
        let rect = next(one);
        let spot = Spot::Desktop(index);
        let current = index == state.desktops.current;
        let colour = if current { p.accent.with_alpha(40) } else { p.raised };
        draw.ops.push(DrawOp::Fill { rect, radius, colour });
        if over == Some(index) || pointed == Some(spot) {
            draw.ops.push(DrawOp::Stroke { rect: rect.inset(1.0), radius, colour: p.focus, width: 2.0 });
        }
        let inner = rect.inset(8.0);
        let name = RectF { h: inner.h.min(20.0), ..inner };
        let colour = if current { p.accent } else { p.text };
        draw.text(name, &desktop.name, draw.font(TextSize::Caption, true), colour);
        let icons = RectF { y: name.bottom() + 6.0, h: DESKTOP_ICON, ..inner };
        if icons.bottom() <= rect.bottom() {
            let fit = ((icons.w + 6.0) / (DESKTOP_ICON + 6.0)) as usize;
            let there = state.flip.windows.iter().filter(|window| state.desktop_of(window.id) == index);
            for (i, window) in there.take(fit).enumerate() {
                let x = icons.x + i as f32 * (DESKTOP_ICON + 6.0);
                draw.icon(RectF::new(x, icons.y, DESKTOP_ICON, DESKTOP_ICON), window.icon, TextSize::Caption);
            }
        }
        spots.push(SpotHit { rect, spot });
    }
    let rect = next(NEW);
    if rect.right() <= strip.right() + 0.5 && rect.bottom() <= strip.bottom() + 0.5 {
        let colour = if pointed == Some(Spot::New) { p.raised.with_alpha(60) } else { p.raised };
        draw.ops.push(DrawOp::Fill { rect, radius, colour });
        draw.glyph(rect, glyph::ADD, TextSize::Body, p.text);
        spots.push(SpotHit { rect, spot: Spot::New });
    }
    spots
}

/// Typical looks, for `mochi render spread` and tests: several windows on three desktops, a filter, one that finds
/// nothing, a window being dragged to a desktop, and the desktops at the left.
pub fn samples() -> Vec<(&'static str, State, Edge)> {
    let titles = [
        ("lib.rs – mochi – Visual Studio Code", 1),
        ("Mochi Shell – Firefox", 1),
        ("PowerShell", 1),
        ("Downloads", 1),
        ("Inbox – Outlook", 0),
        ("Weekly plan – Word", 0),
        ("Spotify Premium", 2),
    ];
    let window = |(i, &(title, desktop)): (usize, &(&str, usize))| SpreadWindow {
        window: FlipWindow {
            id: i as isize + 1,
            title: title.into(),
            app: String::new(),
            icon: None,
            minimised: i == 3,
            topmost: false,
            elsewhere: desktop != 1,
            workspace: None,
        },
        desktop,
    };
    let desktop = |(i, name): (usize, &str)| mochi_core::desktops::Desktop { id: i.to_string(), name: name.into() };
    let news = SpreadNews {
        windows: titles.iter().enumerate().map(window).collect(),
        desktops: mochi_core::desktops::Desktops {
            list: ["Mail", "Desktop 2", "Music"].into_iter().enumerate().map(desktop).collect(),
            current: 1,
        },
    };
    let mut state = State { can_move: true, ..State::default() };
    state.take(news, true);
    let typed = |text: &str| {
        let mut state = state.clone();
        text.chars().for_each(|ch| drop(state.type_char(ch)));
        state
    };
    let mut dragged = state.clone();
    dragged.press(Some(1), 0.0, 0.0);
    dragged.moved(50.0, 50.0, Some(Spot::Desktop(2)));
    vec![
        ("all", state.clone(), Edge::Top),
        ("filtered", typed("o"), Edge::Bottom),
        ("nothing", typed("zz"), Edge::Top),
        ("dragging", dragged, Edge::Top),
        ("left", state, Edge::Left),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::logic::tests::news;
    use mochi_ui::Font;

    struct Fixed;

    impl Measure for Fixed {
        fn text(&self, text: &str, font: &Font) -> (f32, f32) {
            (text.chars().count() as f32 * font.size * 0.5, font.size * 1.3)
        }
    }

    #[test]
    fn everything_fits_and_the_chosen_window_shows_whatever_there_is() {
        let theme = Theme::default();
        for edge in [Edge::Top, Edge::Bottom, Edge::Left, Edge::Right] {
            for size in [(640.0, 340.0), (1920.0, 1032.0), (720.0, 1240.0)] {
                for (count, desktops) in [(0, 1), (1, 1), (7, 3), (60, 12)] {
                    let windows: Vec<(isize, &str, usize)> =
                        (0..count).map(|i| (i as isize + 1, "A window", i % desktops)).collect();
                    let mut state = State::default();
                    state.take(news(&windows, desktops), true);
                    state.step(-1);
                    let look = look(&state, edge, Pointed::default(), size, &theme, &Fixed);
                    let label = format!("{count} windows, {desktops} desktops, {edge:?}, {size:?}");
                    assert_eq!(look.tiles.iter().any(|t| Some(t.index) == state.flip.selected), count > 0, "{label}");
                    assert!(look.spots.iter().filter(|s| s.spot != Spot::New).count() == desktops, "{label}");
                    let rects: Vec<RectF> =
                        look.tiles.iter().map(|t| t.rect).chain(look.spots.iter().map(|s| s.rect)).collect();
                    for (i, a) in rects.iter().enumerate() {
                        let inside =
                            a.x >= 0.0 && a.y >= 0.0 && a.right() <= size.0 + 0.5 && a.bottom() <= size.1 + 0.5;
                        assert!(inside, "{label}: {a:?} sticks out");
                        for b in &rects[i + 1..] {
                            let apart = a.right() <= b.x + 0.5
                                || b.right() <= a.x + 0.5
                                || a.bottom() <= b.y + 0.5
                                || b.bottom() <= a.y + 0.5;
                            assert!(apart, "{label}: {a:?} and {b:?} overlap");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn few_windows_get_large_previews() {
        let area = RectF::new(0.0, 0.0, 1880.0, 880.0);
        assert_eq!(arrange(1, area).2, TILE.1);
        let (columns, rows, w, h) = arrange(12, area);
        assert!(columns * rows >= 12 && w > 300.0 && rows as f32 * (h + GAP) <= area.h + GAP + 0.5);
        let (columns, rows, w, _) = arrange(500, area);
        assert!(columns * rows < 500 && w == TILE.0, "too many: they scroll");
    }
}
