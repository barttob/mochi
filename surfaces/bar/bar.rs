//! One Bar on one screen: its window, app bar registration, pills and their items, hover, keyboard focus,
//! dragging items to reorder them, and the gap it keeps for the Blob.

use std::collections::BTreeMap;

use mochi_bits::resolve::{Overrides, Spec};
use mochi_bits::{Bit, Click};
use mochi_core::command::{Action, Outgoing};
use mochi_core::config::{BLOB, BarConfig, Edge, Rail};
use mochi_core::events::{Event, Need};
use mochi_core::geometry::{Rect, Slot};
use mochi_core::time::LocaleNames;
use mochi_glaze::{Material, TextSize, Theme};
use mochi_ui::{DrawOp, Laid, Node, RectF, Tone, controls, glyph, layout};
use mochi_windows::appbar::{self, AppBar};
use mochi_windows::composition::{Fill, Layer, Panel};
use mochi_windows::monitors::Monitor;
use mochi_windows::paint::Surface;
use mochi_windows::toplevel::{self, WindowId};
use mochi_windows::window::{self, MouseButton, Window, WindowEvent, WindowKind, WindowSpec};

use crate::geometry::{self, DRAG_START, PILL_INSET, PILL_PAD};
use crate::{Env, Target};

/// Widest a pill's content may be on a horizontal Bar, DIPs.
const MAX_PILL: f32 = 420.0;

const VK_TAB: u16 = 0x09;
const VK_RETURN: u16 = 0x0D;
const VK_ESCAPE: u16 = 0x1B;
const VK_SPACE: u16 = 0x20;
const VK_LEFT: u16 = 0x25;
const VK_UP: u16 = 0x26;
const VK_RIGHT: u16 = 0x27;
const VK_DOWN: u16 = 0x28;
const VK_APPS: u16 = 0x5D;
const VK_F10: u16 = 0x79;

/// While an item is dragged, how often to look whether Escape is down, ms: the Bar has no keyboard focus then.
const ESCAPE_TIMER: usize = 1;
const ESCAPE_MS: u32 = 50;

/// What the Host must do after a window event on this Bar.
pub(crate) enum Request {
    Nothing,
    Toggle {
        pill: usize,
        from_keyboard: bool,
    },
    /// Show this text for the pill at this screen rectangle, or hide the tooltip.
    Tooltip(Option<(String, Rect)>),
    /// Item `key` of a pill, at `anchor` on screen, was clicked or activated from the keyboard.
    Item {
        pill: usize,
        key: String,
        click: Click,
        anchor: Rect,
        from_keyboard: bool,
    },
    /// The pointer came to rest on item `key`, at `anchor` on screen.
    Rest {
        pill: usize,
        key: String,
        anchor: Rect,
    },
    /// The pointer moved onto another item (pill, key, where on screen), or off items; the tooltip goes.
    Pointer(Option<(usize, String, Rect)>),
    /// An item is being dragged: stop resting on it now.
    Quiet,
}

/// A spot on the Bar: a pill, and the index of the item hit in it (in its `laid.hits`) when on an item.
type Spot = (usize, Option<usize>);

/// An item pressed with the left button, and where (window pixels), until it is released or dragged.
struct Press {
    pill: usize,
    hit: usize,
    at: (i32, i32),
}

/// An item being dragged along the Bar: its pill, its hit, and its position among the pill's items before and
/// where it would land now.
struct Dragging {
    pill: usize,
    hit: usize,
    from: usize,
    to: usize,
}

enum PillKind {
    Bit {
        id: String,
        bit: Box<dyn Bit>,
        overrides: Box<Overrides>,
    },
    /// A warning about mochi.toml; clicking opens the file.
    Notice(String),
    /// The gap the Blob sits in, `length` DIPs long. Nothing is drawn: the Blob's own window covers it.
    Blob {
        length: f32,
    },
}

struct Pill {
    kind: PillKind,
    /// 0 left, 1 centre, 2 right.
    zone: usize,
    laid: Laid,
    /// Where the pill sits on the Bar, DIPs.
    rect: RectF,
    dirty: bool,
}

impl Pill {
    fn node(&self) -> Node {
        match &self.kind {
            PillKind::Bit { bit, .. } => bit.closed(),
            PillKind::Notice(_) => Node::row([
                Node::icon_sized(glyph::WARNING, TextSize::Body, Tone::Warning),
                Node::text("mochi.toml").tone(Tone::Warning).into(),
            ]),
            PillKind::Blob { .. } => Node::Spacer(0.0),
        }
    }

    /// Its length along the Bar, DIPs.
    fn length(&self, horizontal: bool) -> f32 {
        match self.kind {
            PillKind::Blob { length } => length,
            _ if horizontal => self.laid.width + 2.0 * PILL_PAD,
            _ => self.laid.height + 2.0 * PILL_INSET * 2.0,
        }
    }

    fn is_blob(&self) -> bool {
        matches!(self.kind, PillKind::Blob { .. })
    }

    /// The indexes of its item hits, in order.
    fn items(&self) -> Vec<usize> {
        let hits = self.laid.hits.iter().enumerate();
        hits.filter(|(_, h)| controls::item_key(h).is_some()).map(|(i, _)| i).collect()
    }

    fn has_items(&self) -> bool {
        self.laid.hits.iter().any(|h| controls::item_key(h).is_some())
    }

    /// Where its laid-out content starts on the Bar, DIPs.
    fn origin(&self, horizontal: bool) -> (f32, f32) {
        let r = self.rect;
        let dx = if horizontal { r.x + PILL_PAD } else { r.x + (r.w - self.laid.width) / 2.0 };
        let dy = r.y + ((r.h - self.laid.height) / 2.0).round();
        (dx.round(), dy)
    }

    /// Where hit `hit` is on the Bar, DIPs.
    fn hit_rect(&self, hit: usize, horizontal: bool) -> Option<RectF> {
        let (dx, dy) = self.origin(horizontal);
        self.laid.hits.get(hit).map(|h| h.rect.offset(dx, dy))
    }

    fn key(&self, hit: usize) -> Option<&str> {
        self.laid.hits.get(hit).and_then(controls::item_key)
    }
}

pub(crate) struct Bar {
    pub id: u32,
    pub monitor: Monitor,
    pub config: BarConfig,
    window: Window,
    appbar: Option<AppBar>,
    layer: Layer,
    surface: Surface,
    panels: Vec<Panel>,
    panel_rects: Vec<RectF>,
    pills: Vec<Pill>,
    hover: Option<Spot>,
    focus: Option<Spot>,
    /// Where keyboard focus was when a popover took it, to go back there when the popover closes.
    resume: Option<Spot>,
    press: Option<Press>,
    drag: Option<Dragging>,
    /// The window that had focus before the Bar took it, to give it back on Escape.
    previous: Option<WindowId>,
    hidden: bool,
    /// Where the Blob's gap was last laid out, to tell the app when it moves.
    blob_gap: Option<Rect>,
}

impl Bar {
    /// A Bar on `monitor`; `blob` is the length of the gap to keep where its zones say `blob`, or None to leave
    /// the Blob out on this Bar.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        env: &Env,
        id: u32,
        monitor: Monitor,
        config: BarConfig,
        blob: Option<f32>,
        specs: &BTreeMap<String, Spec>,
        theme: &Theme,
        locale: &LocaleNames,
    ) -> mochi_windows::Result<Self> {
        let mut pills = Vec::new();
        for (zone, ids) in [&config.left, &config.centre, &config.right].into_iter().enumerate() {
            for id in ids {
                if id.get_ref() == BLOB {
                    if let Some(length) = blob {
                        pills.push(Pill {
                            kind: PillKind::Blob { length },
                            zone,
                            laid: Laid::default(),
                            rect: RectF::default(),
                            dirty: false,
                        });
                    }
                    continue;
                }
                let Some(spec) = specs.get(id.get_ref()) else { continue };
                match spec.create(locale) {
                    Ok(bit) => pills.push(Pill {
                        kind: PillKind::Bit { id: spec.id.clone(), bit, overrides: Box::new(spec.overrides.clone()) },
                        zone,
                        laid: Laid::default(),
                        rect: RectF::default(),
                        dirty: true,
                    }),
                    Err(error) => eprintln!("mochi: bit {}: {error}", spec.id),
                }
            }
        }
        let spec = WindowSpec { title: "Mochi Bar", kind: WindowKind::Overlay, rect: monitor.rect };
        let window = Window::create(&spec, env.handler(Target::Bar(id)))?;
        let appbar = AppBar::register(&window)?;
        let layer = Layer::attach(&env.compositor, &window)?;
        let surface = env.painter.surface(1, 1)?;
        layer.add_surface(&surface, 0.0, 0.0)?;
        let mut bar = Self {
            id,
            monitor,
            config,
            window,
            appbar: Some(appbar),
            layer,
            surface,
            panels: Vec::new(),
            panel_rects: Vec::new(),
            pills,
            hover: None,
            focus: None,
            resume: None,
            press: None,
            drag: None,
            previous: None,
            hidden: false,
            blob_gap: None,
        };
        bar.place()?;
        bar.layout(env, theme);
        bar.window.show();
        Ok(bar)
    }

    fn scale(&self) -> f32 {
        self.monitor.scale()
    }

    /// Takes the Bar's strip of the screen (reserved or not) and moves the window there.
    fn place(&mut self) -> mochi_windows::Result<()> {
        let scale = self.scale();
        let thickness = (self.config.thickness.get_ref() * scale).round() as i32;
        let margin = (self.config.margin.get_ref() * scale).round() as i32;
        let edge = self.config.edge;
        let strip = if self.config.reserve
            && let Some(appbar) = &self.appbar
        {
            appbar.reserve(edge, self.monitor.rect, thickness + margin)
        } else {
            geometry::strip(self.monitor.work, edge, thickness + margin)
        };
        self.window.set_rect(geometry::bar_rect(strip, edge, margin))
    }

    pub fn visible(&self) -> bool {
        !self.hidden
    }

    pub fn has_focus(&self) -> bool {
        self.focus.is_some()
    }

    fn bits(&self) -> impl Iterator<Item = (&String, &dyn Bit)> {
        self.pills.iter().filter_map(|p| match &p.kind {
            PillKind::Bit { id, bit, .. } => Some((id, bit.as_ref())),
            PillKind::Notice(_) | PillKind::Blob { .. } => None,
        })
    }

    pub fn needs(&self) -> Vec<Need> {
        self.bits().flat_map(|(_, bit)| bit.needs()).collect()
    }

    /// Whether a Bit on this Bar is in a focus session's focus phase.
    pub fn focusing(&self) -> bool {
        self.bits().any(|(_, bit)| bit.focusing())
    }

    pub fn needs_of(&self, id: &str) -> Vec<Need> {
        self.bits().filter(|(bit_id, _)| *bit_id == id).flat_map(|(_, bit)| bit.needs()).collect()
    }

    pub fn pill_of(&self, id: &str) -> Option<usize> {
        self.pills.iter().position(|p| matches!(&p.kind, PillKind::Bit { id: bit_id, .. } if bit_id == id))
    }

    /// The Blob's gap, while this Bar keeps one and is shown.
    pub fn blob_slot(&self) -> Option<Slot> {
        let gap = self.blob_gap.filter(|_| !self.hidden)?;
        let edge = self.config.edge;
        Some(Slot { screen: self.monitor.rect, bar: self.window.rect(), gap, edge, scale: self.scale() })
    }

    /// Gives `event` to every Bit; returns the pills whose looks changed.
    pub fn event(&mut self, env: &Env, theme: &Theme, event: &Event) -> Vec<usize> {
        let mut changed = Vec::new();
        for (i, pill) in self.pills.iter_mut().enumerate() {
            if let PillKind::Bit { bit, .. } = &mut pill.kind
                && bit.update(event)
            {
                pill.dirty = true;
                changed.push(i);
            }
        }
        if !changed.is_empty() {
            self.layout(env, theme);
        }
        changed
    }

    /// Hands `bit.<id>.<name>` to Bit `id`; returns whether this Bar has that Bit.
    pub fn bit_command(&mut self, env: &Env, theme: &Theme, id: &str, name: &str, arg: Option<&str>) -> bool {
        let (mut found, mut changed) = (false, false);
        for pill in &mut self.pills {
            if let PillKind::Bit { id: bit_id, bit, .. } = &mut pill.kind
                && bit_id == id
            {
                found = true;
                if bit.command(name, arg) {
                    pill.dirty = true;
                    changed = true;
                }
            }
        }
        if changed {
            self.layout(env, theme);
        }
        found
    }

    /// Tells a Bit its open look is being opened, so it can reset what it shows, and refreshes its services' data
    /// when it asks for that.
    pub fn opening(&mut self, env: &Env, pill: usize) {
        if let Some(Pill { kind: PillKind::Bit { id, bit, .. }, .. }) = self.pills.get_mut(pill) {
            let event = Event::Command(mochi_core::command::Invocation::new(format!("bit.{id}.open")));
            bit.update(&event);
            if bit.refresh_on_open() {
                env.emit(Outgoing::Action(Action::command(format!("bit.{id}.refresh"))));
            }
        }
    }

    pub fn set_notice(&mut self, env: &Env, theme: &Theme, notice: Option<&str>) {
        self.pills.retain(|p| !matches!(p.kind, PillKind::Notice(_)));
        if let Some(message) = notice {
            let at = self.pills.iter().position(|p| p.zone == 2).unwrap_or(self.pills.len());
            let pill = Pill {
                kind: PillKind::Notice(message.to_string()),
                zone: 2,
                laid: Laid::default(),
                rect: RectF::default(),
                dirty: true,
            };
            self.pills.insert(at, pill);
        }
        self.hover = None;
        self.press = None;
        self.cancel_drag();
        // Pills after the notice moved one place; keep focus on a pill near where it was.
        self.focus = self.focus.map(|(f, _)| (f.min(self.pills.len().saturating_sub(1)), None));
        self.layout(env, theme);
    }

    /// The Bit of a pill.
    pub fn bit(&self, pill: usize) -> Option<&dyn Bit> {
        match &self.pills.get(pill)?.kind {
            PillKind::Bit { bit, .. } => Some(bit.as_ref()),
            PillKind::Notice(_) | PillKind::Blob { .. } => None,
        }
    }

    /// The open look of a pill, with what is needed to place a popover for it.
    pub fn open_look(&self, pill: usize) -> Option<(Node, Rect, Monitor, Edge)> {
        let bit = self.bit(pill)?;
        Some((bit.open()?, self.screen_rect(pill), self.monitor.clone(), self.config.edge))
    }

    /// Where item `key` of a pill is on screen, while its closed look shows it.
    pub fn item_anchor(&self, pill: usize, key: &str) -> Option<Rect> {
        let p = self.pills.get(pill)?;
        let hit = p.items().into_iter().find(|&i| p.key(i) == Some(key))?;
        Some(self.to_screen(p.hit_rect(hit, self.horizontal())?))
    }

    /// The pill and key of the item under the pointer.
    pub fn hovered_item(&self) -> Option<(usize, &str)> {
        let (pill, hit) = self.hover?;
        Some((pill, self.pills[pill].key(hit?)?))
    }

    fn horizontal(&self) -> bool {
        !self.config.edge.is_vertical()
    }

    fn screen_rect(&self, pill: usize) -> Rect {
        self.to_screen(self.pills[pill].rect)
    }

    /// A rectangle on the Bar (DIPs) on screen (pixels).
    fn to_screen(&self, r: RectF) -> Rect {
        let origin = self.window.rect();
        let s = self.scale();
        let (x, y) = ((r.x * s).round() as i32, (r.y * s).round() as i32);
        Rect::new(origin.x + x, origin.y + y, (r.right() * s).round() as i32 - x, (r.bottom() * s).round() as i32 - y)
    }

    /// Lays out changed pills, places all of them, and repaints.
    fn layout(&mut self, env: &Env, theme: &Theme) {
        let scale = self.scale();
        let (w, h) = self.window.client_size();
        let (w, h) = (w.max(1), h.max(1));
        let horizontal = !self.config.edge.is_vertical();
        let (length, thickness) =
            if horizontal { (w as f32 / scale, h as f32 / scale) } else { (h as f32 / scale, w as f32 / scale) };
        let inner = (thickness - 2.0 * PILL_INSET).max(1.0);
        let measure = env.painter.measurer();
        for pill in self.pills.iter_mut().filter(|p| p.dirty) {
            pill.laid = if horizontal {
                layout(&pill.node(), MAX_PILL, theme, measure)
            } else {
                layout(&upright(pill.node()), inner - 2.0, theme, measure)
            };
            pill.dirty = false;
        }
        let gap = theme.gap;
        let lengths: Vec<f32> = self.pills.iter().map(|p| p.length(horizontal)).collect();
        let zone = |z: usize| -> Vec<f32> {
            self.pills.iter().zip(&lengths).filter(|(p, _)| p.zone == z).map(|(_, l)| *l).collect()
        };
        let (left, centre, right) = (zone(0), zone(1), zone(2));
        let placed = geometry::place_pills([&left, &centre, &right], length, gap);
        // place_pills returns left, centre, right in order; pills are stored in zone order already.
        let mut order: Vec<usize> = (0..self.pills.len()).collect();
        order.sort_by_key(|&i| self.pills[i].zone);
        for (&i, (start, len)) in order.iter().zip(placed) {
            self.pills[i].rect = if horizontal {
                RectF::new(start, PILL_INSET, len, inner)
            } else {
                RectF::new(PILL_INSET, start, inner, len)
            };
        }
        self.update_panels(theme, scale);
        if !self.config.reserve && self.config.rail == Rail::Transparent {
            let rects: Vec<Rect> = self.pills.iter().filter(|p| !p.is_blob()).map(|p| px(p.rect, scale)).collect();
            self.window.set_region(Some(&rects));
        } else {
            self.window.set_region(None);
        }
        self.fix_focus();
        if let Some(drag) = &self.drag
            && self.pills[drag.pill].key(drag.hit).is_none()
        {
            // The dragged item went away.
            self.cancel_drag();
        }
        let blob_gap = self.pills.iter().position(Pill::is_blob).map(|i| self.screen_rect(i));
        if blob_gap != self.blob_gap {
            self.blob_gap = blob_gap;
            env.emit(Outgoing::Rearranged);
        }
        if let Err(error) = self.paint(env, theme) {
            eprintln!("mochi: bar paint: {error}");
        }
    }

    fn update_panels(&mut self, theme: &Theme, scale: f32) {
        let mut rects: Vec<RectF> = Vec::new();
        if self.config.rail != Rail::Transparent {
            let (w, h) = self.window.client_size();
            rects.push(RectF::new(0.0, 0.0, w as f32 / scale, h as f32 / scale));
        }
        if theme.material != Material::Transparent {
            rects.extend(self.pills.iter().filter(|p| !p.is_blob()).map(|p| p.rect));
        }
        if rects == self.panel_rects {
            return;
        }
        let _ = self.layer.clear_panels();
        self.panels.clear();
        let surface = theme.palette.surface;
        let rail_radius = if *self.config.margin.get_ref() > 0.0 { theme.radius } else { 0.0 };
        for (i, r) in rects.iter().enumerate() {
            let is_rail = i == 0 && self.config.rail != Rail::Transparent;
            let (fill, radius) = if is_rail {
                let fill = match self.config.rail {
                    Rail::Glass => Fill::Glass(surface.with_alpha(150)),
                    _ => Fill::Solid(surface.with_alpha(255)),
                };
                (fill, rail_radius)
            } else {
                let fill = match theme.material {
                    Material::Solid => Fill::Solid(surface.with_alpha(255)),
                    _ => Fill::Glass(surface.with_alpha(170)),
                };
                (fill, theme.radius.min(r.h / 2.0).min(r.w / 2.0))
            };
            match self.layer.add_panel(r.x * scale, r.y * scale, r.w * scale, r.h * scale, radius * scale, fill) {
                Ok(panel) => self.panels.push(panel),
                Err(error) => eprintln!("mochi: bar panel: {error}"),
            }
        }
        self.panel_rects = rects;
    }

    fn paint(&mut self, env: &Env, theme: &Theme) -> mochi_windows::Result<()> {
        let scale = self.scale();
        let (w, h) = self.window.client_size();
        let size = (w.max(1) as u32, h.max(1) as u32);
        if self.surface.size() != size {
            self.surface.resize(size.0, size.1)?;
        }
        let horizontal = self.horizontal();
        let p = &theme.palette;
        let item_radius = (theme.radius * 0.6).round();
        let dragged = self.drag.as_ref().map(|d| (d.pill, Some(d.hit)));
        let mut ops = Vec::new();
        for (i, pill) in self.pills.iter().enumerate().filter(|(_, p)| !p.is_blob()) {
            let r = pill.rect;
            let radius = theme.radius.min(r.h / 2.0).min(r.w / 2.0);
            // An item pill lights up item by item, not as a whole.
            let hovered = self.hover == Some((i, None)) && !pill.has_items();
            if hovered || self.focus == Some((i, None)) {
                ops.push(DrawOp::Fill { rect: r, radius, colour: p.raised });
            }
            for spot in [self.hover, self.focus, dragged] {
                if let Some((pill_index, Some(hit))) = spot
                    && pill_index == i
                    && let Some(rect) = pill.hit_rect(hit, horizontal)
                {
                    ops.push(DrawOp::Fill { rect, radius: item_radius, colour: p.raised });
                }
            }
            let (dx, dy) = pill.origin(horizontal);
            ops.extend(pill.laid.ops.iter().cloned().map(|op| op.offset(dx, dy)));
            match self.focus {
                Some((f, None)) if f == i => {
                    ops.push(DrawOp::Stroke { rect: r.inset(1.0), radius, colour: p.focus, width: 2.0 });
                }
                Some((f, Some(hit))) if f == i => {
                    if let Some(rect) = pill.hit_rect(hit, horizontal) {
                        ops.push(DrawOp::Stroke { rect, radius: item_radius, colour: p.focus, width: 2.0 });
                    }
                }
                _ => {}
            }
        }
        if let Some(drag) = &self.drag
            && let Some(at) = geometry::drop_marker(&self.spans(drag.pill), drag.from, drag.to)
        {
            let r = self.pills[drag.pill].rect;
            let marker = if horizontal {
                RectF::new(at - 1.0, r.y + 3.0, 2.0, (r.h - 6.0).max(1.0))
            } else {
                RectF::new(r.x + 3.0, at - 1.0, (r.w - 6.0).max(1.0), 2.0)
            };
            ops.push(DrawOp::Fill { rect: marker, radius: 1.0, colour: p.accent });
        }
        env.painter.draw(&self.surface, &ops, scale)
    }

    /// Where keyboard focus can rest: every item of a pill with items, and every other pill but the Blob's gap,
    /// which the Blob covers (`blob.open` reaches it).
    fn stops(&self) -> Vec<Spot> {
        let pills: Vec<Option<usize>> = self.pills.iter().map(|p| (!p.is_blob()).then(|| p.items().len())).collect();
        let stops = geometry::focus_stops(&pills);
        // From item numbers to hit indexes.
        let items: Vec<Vec<usize>> = self.pills.iter().map(Pill::items).collect();
        stops.into_iter().map(|(pill, item)| (pill, item.map(|n| items[pill][n]))).collect()
    }

    /// Keeps keyboard focus on a stop that still exists after a look changed: the same one, else the pill's first
    /// item or the pill itself, else the first stop.
    fn fix_focus(&mut self) {
        let Some((pill, _)) = self.focus else { return };
        let stops = self.stops();
        if self.focus.is_some_and(|f| stops.contains(&f)) {
            return;
        }
        self.focus = stops.iter().find(|s| s.0 == pill).or(stops.first()).copied();
    }

    /// The spot under a point (window pixels).
    fn spot_at(&self, x: i32, y: i32) -> Option<Spot> {
        let s = self.scale();
        let (x, y) = (x as f32 / s, y as f32 / s);
        let pill = self.pills.iter().position(|p| p.rect.contains(x, y))?;
        let p = &self.pills[pill];
        let (dx, dy) = p.origin(self.horizontal());
        let item = p.items().into_iter().find(|&i| p.laid.hits[i].rect.contains(x - dx, y - dy));
        Some((pill, item))
    }

    /// An item's key and where it is on screen.
    fn item_at(&self, (pill, hit): Spot) -> Option<(String, Rect)> {
        let p = self.pills.get(pill)?;
        let hit = hit?;
        Some((p.key(hit)?.to_string(), self.to_screen(p.hit_rect(hit, self.horizontal())?)))
    }

    /// Where each item of a pill is along the Bar: start and length, DIPs.
    fn spans(&self, pill: usize) -> Vec<(f32, f32)> {
        let p = &self.pills[pill];
        let horizontal = self.horizontal();
        let rects = p.items().into_iter().filter_map(|i| p.hit_rect(i, horizontal));
        rects.map(|r| if horizontal { (r.x, r.w) } else { (r.y, r.h) }).collect()
    }

    /// A pointer position along the Bar, DIPs.
    fn along(&self, x: i32, y: i32) -> f32 {
        (if self.horizontal() { x } else { y }) as f32 / self.scale()
    }

    /// The pointer moved with an item pressed: starts dragging it once it went far enough along the Bar.
    fn maybe_drag(&mut self, x: i32, y: i32) -> bool {
        let Some(press) = &self.press else { return false };
        let (px, py) = press.at;
        if (self.along(x, y) - self.along(px, py)).abs() < DRAG_START {
            return false;
        }
        let Some(press) = self.press.take() else { return false };
        let Some(from) = self.pills[press.pill].items().iter().position(|&i| i == press.hit) else { return false };
        self.drag = Some(Dragging { pill: press.pill, hit: press.hit, from, to: from });
        self.hover = Some((press.pill, Some(press.hit)));
        self.window.capture();
        self.window.set_timer(ESCAPE_TIMER, ESCAPE_MS);
        true
    }

    /// The dragged item follows the pointer; leaving the Bar cancels the drag.
    fn drag_to(&mut self, env: &Env, theme: &Theme, x: i32, y: i32) {
        let Some(drag) = &self.drag else { return };
        let (w, h) = self.window.client_size();
        if x < 0 || y < 0 || x >= w || y >= h {
            self.cancel_drag();
            self.hover = None;
            let _ = self.paint(env, theme);
            return;
        }
        let to = geometry::drop_index(&self.spans(drag.pill), drag.from, self.along(x, y));
        if let Some(drag) = &mut self.drag
            && drag.to != to
        {
            drag.to = to;
            let _ = self.paint(env, theme);
        }
    }

    /// Drops the dragged item where it is and tells its Bit, if it moved.
    fn finish_drag(&mut self, env: &Env) {
        let Some(drag) = self.drag.take() else { return };
        self.release_capture();
        let pill = &self.pills[drag.pill];
        if drag.to != drag.from
            && let (PillKind::Bit { bit, .. }, Some(key)) = (&pill.kind, pill.key(drag.hit))
            && let Some(action) = bit.item_moved(key, drag.to)
        {
            env.emit(Outgoing::Action(action));
        }
    }

    fn cancel_drag(&mut self) {
        if self.drag.take().is_some() {
            self.release_capture();
        }
    }

    fn release_capture(&self) {
        self.window.kill_timer(ESCAPE_TIMER);
        self.window.release_capture();
    }

    fn click(&mut self, env: &Env, (pill, hit): Spot, button: MouseButton, from_keyboard: bool) -> Request {
        let Some(p) = self.pills.get(pill) else { return Request::Nothing };
        if let Some((key, anchor)) = self.item_at((pill, hit)) {
            let click = match button {
                MouseButton::Left => Click::Left,
                MouseButton::Right => Click::Right,
                MouseButton::Middle => Click::Middle,
            };
            return Request::Item { pill, key, click, anchor, from_keyboard };
        }
        match &p.kind {
            PillKind::Notice(_) => {
                env.emit(Outgoing::Action(Action::command("config.open")));
                Request::Tooltip(None)
            }
            PillKind::Blob { .. } => {
                env.emit(Outgoing::Action(Action::command("blob.open")));
                Request::Tooltip(None)
            }
            PillKind::Bit { bit, overrides, .. } => {
                let (overridden, click) = match button {
                    MouseButton::Left => (&overrides.left, Click::Left),
                    MouseButton::Right => (&overrides.right, Click::Right),
                    MouseButton::Middle => (&overrides.middle, Click::Middle),
                };
                if let Some(action) = overridden {
                    env.emit(Outgoing::Action(action.clone()));
                    return Request::Tooltip(None);
                }
                match bit.click(click) {
                    mochi_bits::Response::ToggleOpen => Request::Toggle { pill, from_keyboard },
                    mochi_bits::Response::Do(action) => {
                        env.emit(Outgoing::Action(action));
                        Request::Tooltip(None)
                    }
                    mochi_bits::Response::Nothing | mochi_bits::Response::OpenItem { .. } => Request::Tooltip(None),
                }
            }
        }
    }

    pub fn take_focus(&mut self, env: &Env, theme: &Theme) {
        let stops = self.stops();
        let Some(first) = stops.first().copied() else { return };
        let resume = self.resume.take().filter(|s| stops.contains(s));
        if self.focus.is_none() {
            self.previous = toplevel::foreground().filter(|w| *w != self.window.id());
        }
        self.window.set_activatable(true);
        self.window.activate();
        self.focus = Some(self.focus.or(resume).unwrap_or(first));
        if let Err(error) = self.paint(env, theme) {
            eprintln!("mochi: bar paint: {error}");
        }
    }

    fn release_focus(&mut self, env: &Env, theme: &Theme, give_back: bool) {
        // Escape starts over next time; losing focus (to a popover it opened) comes back to the same place.
        self.resume = if give_back { None } else { self.focus };
        self.focus = None;
        self.window.set_activatable(false);
        if give_back && let Some(previous) = self.previous.take() {
            toplevel::activate(previous);
        }
        if let Err(error) = self.paint(env, theme) {
            eprintln!("mochi: bar paint: {error}");
        }
    }

    pub fn window_event(&mut self, env: &Env, theme: &Theme, event: WindowEvent) -> Request {
        match event {
            WindowEvent::MouseDown { button: MouseButton::Left, x, y } => {
                self.press = match self.spot_at(x, y) {
                    Some((pill, Some(hit))) => Some(Press { pill, hit, at: (x, y) }),
                    _ => None,
                };
                Request::Nothing
            }
            WindowEvent::MouseMove { x, y } if self.drag.is_some() => {
                self.drag_to(env, theme, x, y);
                Request::Nothing
            }
            WindowEvent::MouseMove { x, y } if self.maybe_drag(x, y) => {
                let _ = self.paint(env, theme);
                Request::Quiet
            }
            WindowEvent::MouseMove { x, y } => {
                let spot = self.spot_at(x, y);
                if spot == self.hover {
                    return Request::Nothing;
                }
                self.hover = spot;
                let _ = self.paint(env, theme);
                Request::Pointer(spot.and_then(|s| self.item_at(s).map(|(key, anchor)| (s.0, key, anchor))))
            }
            WindowEvent::Hover { x, y } if self.drag.is_none() => {
                let Some(spot) = self.spot_at(x, y) else { return Request::Nothing };
                if let Some((key, anchor)) = self.item_at(spot) {
                    return Request::Rest { pill: spot.0, key, anchor };
                }
                let pill = spot.0;
                let text = match &self.pills[pill].kind {
                    PillKind::Bit { bit, .. } => bit.tooltip(),
                    PillKind::Notice(message) => Some(format!("{message}\nClick to open mochi.toml")),
                    PillKind::Blob { .. } => None,
                };
                Request::Tooltip(text.map(|t| (t, self.screen_rect(pill))))
            }
            // With the capture held, the drag goes on outside the window; moves outside the Bar cancel it.
            WindowEvent::MouseLeave if self.drag.is_some() => Request::Nothing,
            WindowEvent::MouseLeave => {
                self.hover = None;
                self.press = None;
                let _ = self.paint(env, theme);
                Request::Pointer(None)
            }
            WindowEvent::Click { button: MouseButton::Left, .. } if self.drag.is_some() => {
                self.finish_drag(env);
                let _ = self.paint(env, theme);
                Request::Nothing
            }
            WindowEvent::Click { button, x, y } => {
                self.press = None;
                match self.spot_at(x, y) {
                    Some(spot) => self.click(env, spot, button, false),
                    None => Request::Nothing,
                }
            }
            WindowEvent::Timer(ESCAPE_TIMER) => {
                if self.drag.is_none() {
                    self.window.kill_timer(ESCAPE_TIMER);
                } else if window::key_down(VK_ESCAPE) {
                    self.cancel_drag();
                    let _ = self.paint(env, theme);
                }
                Request::Nothing
            }
            WindowEvent::CaptureLost => {
                self.cancel_drag();
                let _ = self.paint(env, theme);
                Request::Nothing
            }
            WindowEvent::Key { vk: VK_ESCAPE, .. } if self.drag.is_some() => {
                self.cancel_drag();
                let _ = self.paint(env, theme);
                Request::Nothing
            }
            WindowEvent::Wheel { delta, x, y } => {
                let Some((pill, _)) = self.spot_at(x, y) else { return Request::Nothing };
                if let PillKind::Bit { bit, overrides, .. } = &self.pills[pill].kind {
                    let steps = delta / 120;
                    let overridden = if steps > 0 { &overrides.wheel_up } else { &overrides.wheel_down };
                    if let Some(action) =
                        overridden.clone().or_else(|| (steps != 0).then(|| bit.wheel(steps)).flatten())
                    {
                        env.emit(Outgoing::Action(action));
                    }
                }
                Request::Nothing
            }
            WindowEvent::Key { vk, modifiers } if self.focus.is_some() => {
                let horizontal = !self.config.edge.is_vertical();
                let step = match vk {
                    VK_LEFT if horizontal => -1,
                    VK_RIGHT if horizontal => 1,
                    VK_UP if !horizontal => -1,
                    VK_DOWN if !horizontal => 1,
                    VK_TAB if modifiers.shift => -1,
                    VK_TAB => 1,
                    _ => 0,
                };
                if step != 0 {
                    let stops = self.stops();
                    let at = self.focus.and_then(|f| stops.iter().position(|&s| s == f));
                    self.focus = controls::step_focus(at, step, stops.len()).map(|k| stops[k]);
                    let _ = self.paint(env, theme);
                    return Request::Nothing;
                }
                let focus = self.focus.unwrap_or((0, None));
                match vk {
                    VK_RETURN | VK_SPACE => self.click(env, focus, MouseButton::Left, true),
                    VK_APPS => self.click(env, focus, MouseButton::Right, true),
                    VK_F10 if modifiers.shift => self.click(env, focus, MouseButton::Right, true),
                    VK_ESCAPE => {
                        self.release_focus(env, theme, true);
                        Request::Nothing
                    }
                    _ => Request::Nothing,
                }
            }
            WindowEvent::Activated(false) if self.focus.is_some() => {
                self.release_focus(env, theme, false);
                Request::Nothing
            }
            WindowEvent::AppBar { notification: appbar::POSITION_CHANGED, .. } => {
                if self.place().is_ok() {
                    self.layout(env, theme);
                }
                Request::Nothing
            }
            WindowEvent::AppBar { notification: appbar::FULLSCREEN_APP, param } => {
                let hide = param != 0 && appbar::fullscreen_on(self.monitor.rect);
                if hide != self.hidden {
                    self.hidden = hide;
                    if hide {
                        self.window.hide();
                    } else {
                        self.window.show();
                        self.window.raise();
                    }
                    env.emit(Outgoing::Rearranged);
                }
                Request::Tooltip(None)
            }
            _ => Request::Nothing,
        }
    }
}

impl Drop for Bar {
    fn drop(&mut self) {
        // Leave the app bar list before the window goes.
        self.appbar = None;
        self.window.destroy();
    }
}

/// A pill's content for a vertical Bar: what a Bit lays out as one row is stacked and centred instead.
fn upright(node: Node) -> Node {
    match node {
        Node::Row { children, .. } => Node::Column { children, gap: Some(2.0), align: mochi_ui::Align::Centre },
        other => other,
    }
}

fn px(r: RectF, scale: f32) -> Rect {
    Rect::new(
        (r.x * scale).floor() as i32,
        (r.y * scale).floor() as i32,
        (r.w * scale).ceil() as i32 + 1,
        (r.h * scale).ceil() as i32 + 1,
    )
}
