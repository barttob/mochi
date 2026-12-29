//! Draw lists: the flat, positioned output of layout that the painter turns into pixels, plus hit regions.

use mochi_core::command::Action;
use mochi_core::drag::Drag;
use mochi_core::events::{IconRef, Picture};
use mochi_glaze::{Rgba, Scheme, TextSize, Theme};

use crate::mark::Mark;

/// A rectangle in DIPs.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RectF {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl RectF {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && y >= self.y && x < self.x + self.w && y < self.y + self.h
    }

    pub fn offset(self, dx: f32, dy: f32) -> Self {
        Self { x: self.x + dx, y: self.y + dy, ..self }
    }

    pub fn inset(self, by: f32) -> Self {
        Self { x: self.x + by, y: self.y + by, w: (self.w - 2.0 * by).max(0.0), h: (self.h - 2.0 * by).max(0.0) }
    }

    pub fn right(&self) -> f32 {
        self.x + self.w
    }

    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Font {
    pub family: String,
    /// DIPs.
    pub size: f32,
    pub bold: bool,
}

impl Font {
    /// The font of headings of `size`.
    pub fn heading(theme: &Theme, size: TextSize) -> Self {
        Self { family: theme.heading_font.clone(), size: theme.text_size(size), bold: true }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum DrawOp {
    /// A filled rectangle with rounded corners (`radius` 0 for square).
    Fill { rect: RectF, radius: f32, colour: Rgba },
    /// A rounded rectangle outline, the stroke centred on `rect`'s edge.
    Stroke { rect: RectF, radius: f32, colour: Rgba, width: f32 },
    /// One line of text, vertically centred in `rect`, cut with an ellipsis at `rect`'s width. Icons are text in
    /// the icon font.
    Text { rect: RectF, text: String, font: Font, colour: Rgba, centre: bool },
    /// One line of text turned a quarter clockwise, so it reads downwards: centred across `rect`, and cut with an
    /// ellipsis at its height.
    Turned { rect: RectF, text: String, font: Font, colour: Rgba },
    /// A soft edge of one colour around the emoji that `Text` of the same `rect`, `text` and `font` draws over it.
    Shade { rect: RectF, text: String, font: Font, colour: Rgba },
    /// A product's mark scaled into the square `rect`.
    Mark { rect: RectF, mark: Mark, colour: Rgba },
    /// An application icon scaled into `rect`.
    AppIcon { rect: RectF, icon: IconRef },
    /// Where a live preview of `window` goes. Painters draw nothing; the surface asks Windows to show the preview
    /// there.
    Thumbnail { rect: RectF, window: isize },
    /// A picture filling `rect`, with rounded corners.
    Picture { rect: RectF, radius: f32, picture: Picture },
    /// A ring inside the square `rect`, `width` thick: `track` all around, and `colour` clockwise from the top as far
    /// as `value` (0 to 1).
    Ring { rect: RectF, width: f32, value: f32, colour: Rgba, track: Rgba },
    /// Light of one colour, brightest in the middle of `rect` and gone at its edges. `within`, a rounded rectangle
    /// and its radius, keeps it inside a panel that does not clip what is drawn on it.
    Glow { rect: RectF, colour: Rgba, within: Option<(RectF, f32)> },
    /// Upright bars beside each other, as of a level meter. `moving` ones are animated by Windows' compositor on a
    /// surface, and still in a picture file.
    Bars { rect: RectF, colour: Rgba, moving: bool },
}

/// How high each of `DrawOp::Bars`' bars is while still, as a share of the whole.
const STILL: [f32; 5] = [0.25, 0.4, 0.3, 0.45, 0.25];
/// How high each bar goes while moving: a round that ends where it began, and how long it takes in ms. Different
/// lengths keep them from ever moving together.
pub const MOVES: [([f32; 5], u32); 5] = [
    ([0.35, 0.9, 0.5, 1.0, 0.35], 1500),
    ([0.8, 0.4, 1.0, 0.55, 0.8], 1300),
    ([0.5, 1.0, 0.35, 0.75, 0.5], 1700),
    ([1.0, 0.55, 0.8, 0.3, 1.0], 1400),
    ([0.4, 0.75, 0.45, 0.9, 0.4], 1600),
];

/// The places of the bars in `rect` at their full height, and how high each is at first.
pub fn bars(rect: RectF, moving: bool) -> impl Iterator<Item = (RectF, f32)> {
    let step = rect.w / (STILL.len() as f32 - 0.4);
    (0..STILL.len()).map(move |i| {
        let full = RectF::new(rect.x + i as f32 * step, rect.y, step * 0.6, rect.h);
        (full, if moving { MOVES[i].0[0] } else { STILL[i] })
    })
}

impl DrawOp {
    /// The theme's light on a panel, to draw under everything else on it; empty when the theme has none. Small
    /// panels are lit evenly, large ones from two corners.
    pub fn wash(bounds: RectF, radius: f32, theme: &Theme) -> Vec<Self> {
        let Some([first, second]) = theme.wash else { return Vec::new() };
        let (strong, faint) = match theme.palette.scheme {
            Scheme::Dark => (96, 72),
            Scheme::Light => (80, 60),
        };
        let light = |x: f32, y: f32, wide: f32, high: f32, colour: Rgba, alpha: u8| {
            let (rx, ry) = ((bounds.w * wide).max(80.0), (bounds.h * high).max(60.0));
            let rect = RectF::new(bounds.x + bounds.w * x - rx, bounds.y + bounds.h * y - ry, 2.0 * rx, 2.0 * ry);
            // A dark wallpaper gives as much light as a bright one, in its own hue.
            let most = f32::from(colour.r.max(colour.g).max(colour.b).max(1));
            let lit = |v: u8| (f32::from(v) * 255.0 / most).round() as u8;
            let colour = Rgba::rgb(lit(colour.r), lit(colour.g), lit(colour.b));
            let colour = crate::layout::soft(colour, theme.palette.scheme).with_alpha(alpha);
            Self::Glow { rect, colour, within: Some((bounds, radius)) }
        };
        vec![light(0.2, 0.0, 0.85, 0.7, first, strong), light(1.0, 1.0, 0.8, 0.65, second, faint)]
    }
    /// Place the entire decorative stroke inside the fill, including at rounded corners.
    /// A zero-width Direct2D stroke is a hairline, so omit disabled borders altogether.
    pub fn border(bounds: RectF, radius: f32, theme: &Theme) -> Option<Self> {
        let colour = theme.palette.border;
        let width = theme.border_width.min(bounds.w / 2.0).min(bounds.h / 2.0);
        if width <= 0.0 || colour.a == 0 {
            return None;
        }
        let rect = bounds.inset(width / 2.0);
        let radius = (radius - width / 2.0).clamp(0.0, rect.w.min(rect.h) / 2.0);
        Some(Self::Stroke { rect, radius, colour, width })
    }

    pub fn offset(self, dx: f32, dy: f32) -> Self {
        match self {
            Self::Fill { rect, radius, colour } => Self::Fill { rect: rect.offset(dx, dy), radius, colour },
            Self::Stroke { rect, radius, colour, width } => {
                Self::Stroke { rect: rect.offset(dx, dy), radius, colour, width }
            }
            Self::Text { rect, text, font, colour, centre } => {
                Self::Text { rect: rect.offset(dx, dy), text, font, colour, centre }
            }
            Self::Turned { rect, text, font, colour } => Self::Turned { rect: rect.offset(dx, dy), text, font, colour },
            Self::Shade { rect, text, font, colour } => Self::Shade { rect: rect.offset(dx, dy), text, font, colour },
            Self::Mark { rect, mark, colour } => Self::Mark { rect: rect.offset(dx, dy), mark, colour },
            Self::AppIcon { rect, icon } => Self::AppIcon { rect: rect.offset(dx, dy), icon },
            Self::Thumbnail { rect, window } => Self::Thumbnail { rect: rect.offset(dx, dy), window },
            Self::Picture { rect, radius, picture } => Self::Picture { rect: rect.offset(dx, dy), radius, picture },
            Self::Ring { rect, width, value, colour, track } => {
                Self::Ring { rect: rect.offset(dx, dy), width, value, colour, track }
            }
            Self::Glow { rect, colour, within } => {
                let within = within.map(|(inside, radius)| (inside.offset(dx, dy), radius));
                Self::Glow { rect: rect.offset(dx, dy), colour, within }
            }
            Self::Bars { rect, colour, moving } => Self::Bars { rect: rect.offset(dx, dy), colour, moving },
        }
    }

    /// The box it is drawn in. A glow's may reach past what it lights.
    pub fn rect(&self) -> RectF {
        match self {
            Self::Fill { rect, .. }
            | Self::Stroke { rect, .. }
            | Self::Text { rect, .. }
            | Self::Turned { rect, .. }
            | Self::Shade { rect, .. }
            | Self::Mark { rect, .. }
            | Self::AppIcon { rect, .. }
            | Self::Thumbnail { rect, .. }
            | Self::Picture { rect, .. }
            | Self::Ring { rect, .. }
            | Self::Glow { rect, .. }
            | Self::Bars { rect, .. } => *rect,
        }
    }
}

/// Measures text for layout. The painter implements it with DirectWrite; tests use a fixed-width stand-in.
pub trait Measure {
    /// Width and line height of `text` on one line, in DIPs.
    fn text(&self, text: &str, font: &Font) -> (f32, f32);
}

#[derive(Clone, Debug, PartialEq)]
pub enum HitTarget {
    Action(Action),
    /// Clicking or dragging at x within `track` sets the value; arrows move it by `controls::SLIDER_STEP`.
    Slider {
        track: RectF,
        duration_ms: Option<u64>,
        command: String,
        value: f32,
    },
    /// An item (`Node::Item`): the surface asks its Bit what clicks, resting and dragging do.
    Item {
        key: String,
    },
    /// A text field: editing changes `value` (see `controls::Field`).
    Input {
        value: String,
        on_change: String,
        on_submit: Option<String>,
        /// For one of many lines (`Node::Area`), how many bytes it takes.
        area: Option<usize>,
    },
    /// The button of the text field that is the next hit (see `controls::enter`).
    Submit,
}

/// A clickable, keyboard-focusable region, in focus order.
#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    pub rect: RectF,
    pub target: HitTarget,
    pub label: String,
    /// Whether it is on or chosen, for one that can be.
    pub on: Option<bool>,
    /// What pressing and moving the pointer on it drags out, if it can be dragged.
    pub drag: Option<Drag>,
    /// For a button that shows only while its row is pointed at (`Node::Quiet`).
    pub quiet: Option<Quiet>,
}

/// Where a row with quiet buttons is, the buttons included, and the part with the buttons.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Quiet {
    pub row: RectF,
    pub buttons: RectF,
    /// The text that shows in the buttons' place while they do not.
    pub rest: Option<RectF>,
}

impl Quiet {
    pub fn offset(self, dx: f32, dy: f32) -> Self {
        let rest = self.rest.map(|rest| rest.offset(dx, dy));
        Self { row: self.row.offset(dx, dy), buttons: self.buttons.offset(dx, dy), rest }
    }

    /// Whether the text drawn at `rect` is `rest`.
    pub fn is_rest(&self, rect: RectF) -> bool {
        let near = |a: f32, b: f32| (a - b).abs() < 0.05;
        self.rest.is_some_and(|rest| {
            near(rest.x, rect.x) && near(rest.y, rect.y) && near(rest.w, rect.w) && near(rest.h, rect.h)
        })
    }
}

/// A laid-out element: its size, what to draw, and where clicks go. All in DIPs from the element's top left.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Laid {
    pub width: f32,
    pub height: f32,
    pub ops: Vec<DrawOp>,
    pub hits: Vec<Hit>,
}

impl Laid {
    /// The hit under a point, if any: the innermost one, so a button inside another (a peek's Copy button inside
    /// the peek) takes its own clicks. A control's hits follow its container's.
    pub fn hit_at(&self, x: f32, y: f32) -> Option<(usize, &Hit)> {
        self.hits.iter().enumerate().rev().find(|(_, h)| h.rect.contains(x, y))
    }

    /// The row with quiet buttons under a point, if any.
    pub fn row_at(&self, x: f32, y: f32) -> Option<RectF> {
        self.rows().find(|row| row.contains(x, y))
    }

    /// Every row with quiet buttons, once for each button.
    pub fn rows(&self) -> impl Iterator<Item = RectF> {
        self.hits.iter().filter_map(|hit| Some(hit.quiet?.row))
    }
}
