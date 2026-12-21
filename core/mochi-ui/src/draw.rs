//! Draw lists: the flat, positioned output of layout that the painter turns into pixels, plus hit regions.

use mochi_core::command::Action;
use mochi_core::drag::Drag;
use mochi_core::events::IconRef;
use mochi_glaze::{Rgba, Theme};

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

#[derive(Clone, Debug, PartialEq)]
pub enum DrawOp {
    /// A filled rectangle with rounded corners (`radius` 0 for square).
    Fill { rect: RectF, radius: f32, colour: Rgba },
    /// A rounded rectangle outline, the stroke centred on `rect`'s edge.
    Stroke { rect: RectF, radius: f32, colour: Rgba, width: f32 },
    /// One line of text, vertically centred in `rect`, cut with an ellipsis at `rect`'s width. Icons are text in
    /// the icon font.
    Text { rect: RectF, text: String, font: Font, colour: Rgba, centre: bool },
    /// An application icon scaled into `rect`.
    AppIcon { rect: RectF, icon: IconRef },
    /// Where a live preview of `window` goes. Painters draw nothing; the surface asks Windows to show the preview
    /// there.
    Thumbnail { rect: RectF, window: isize },
}

impl DrawOp {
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
            Self::AppIcon { rect, icon } => Self::AppIcon { rect: rect.offset(dx, dy), icon },
            Self::Thumbnail { rect, window } => Self::Thumbnail { rect: rect.offset(dx, dy), window },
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
    /// A text field: typed characters change `value`; the caret sits at `caret_x` (DIPs from the hit's left).
    Input {
        value: String,
        on_change: String,
        on_submit: Option<String>,
        caret_x: f32,
    },
}

/// A clickable, keyboard-focusable region, in focus order.
#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    pub rect: RectF,
    pub target: HitTarget,
    pub label: String,
    /// What pressing and moving the pointer on it drags out, if it can be dragged.
    pub drag: Option<Drag>,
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
}
