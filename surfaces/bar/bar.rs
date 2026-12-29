//! One Bar on one screen: its window, app bar registration, pills and their items, hover, keyboard focus,
//! dragging items to reorder them, and the gap it keeps for the Blob.

use std::collections::BTreeMap;
use std::collections::HashMap;

use mochi_bits::resolve::{Overrides, Spec};
use mochi_bits::{Bit, Click};
use mochi_core::command::{Action, Outgoing};
use mochi_core::config::{BLOB, BarConfig, BlobConfig, BlobStyle, EffectOverrides, GlazeConfig, Pills, Rail};
use mochi_core::events::{Event, Need};
use mochi_core::geometry::{Rect, Slot};
use mochi_core::time::LocaleNames;
use mochi_glaze::{Material, TextSize, Theme};
use mochi_ui::aloud::{self, Act, Role, Scene, Spot as Place};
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
    /// Show this pill's tooltip, or hide it.
    Tooltip(Option<(usize, String)>),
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
    /// An item is being dragged or keyboard navigation started: stop resting now.
    Quiet,
    /// The Bar moved or became hidden; move or dismiss its own overlays.
    Repositioned,
    Hidden,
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
    /// Distance from the item's leading edge to the press, and current pointer position, in DIPs.
    grab: f32,
    pointer: f32,
}

/// Precision wheels may send a notch in several messages. Never carry a fraction to a different pill.
#[derive(Default)]
struct Wheel {
    pill: usize,
    remainder: i32,
}

impl Wheel {
    fn steps(&mut self, pill: usize, delta: i32) -> i32 {
        if self.pill != pill {
            self.pill = pill;
            self.remainder = 0;
        }
        let total = self.remainder + delta;
        self.remainder = total % 120;
        total / 120
    }
}

enum PillKind {
    Bit {
        id: String,
        bit: Box<dyn Bit>,
        overrides: Box<Overrides>,
        effects: Option<Box<Theme>>,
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
    /// The look `laid` was made from.
    look: Node,
    laid: Laid,
    /// Where the pill sits on the Bar, DIPs.
    rect: RectF,
    /// Uniform fit from the cached natural layout to the visible content, independent of monitor DPI.
    fit: f32,
    dirty: bool,
}

impl Pill {
    fn from_spec(spec: &Spec, zone: usize, locale: &LocaleNames, theme: &Theme, glaze: &GlazeConfig) -> Option<Self> {
        let bit = match spec.create(locale) {
            Ok(bit) => bit,
            Err(error) => {
                eprintln!("mochi: bit {}: {error}", spec.id);
                return None;
            }
        };
        Some(Self {
            kind: PillKind::Bit {
                id: spec.id.clone(),
                bit,
                overrides: Box::new(spec.overrides.clone()),
                effects: resolve_effects(theme, glaze.bit.get(&spec.id)),
            },
            zone,
            look: Node::Spacer(0.0),
            laid: Laid::default(),
            rect: RectF::default(),
            fit: 1.0,
            dirty: true,
        })
    }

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

    fn is_blob(&self) -> bool {
        matches!(self.kind, PillKind::Blob { .. })
    }

    fn effects(&self) -> Option<&Theme> {
        match &self.kind {
            PillKind::Bit { effects, .. } => effects.as_deref(),
            _ => None,
        }
    }

    /// Only neighbours that inherit all their effects can share a backdrop.
    fn joins(&self, next: &Self) -> bool {
        self.zone == next.zone
            && matches!(self.kind, PillKind::Bit { effects: None, .. })
            && matches!(next.kind, PillKind::Bit { effects: None, .. })
    }

    /// The indexes of its item hits, in order.
    fn items(&self) -> impl Iterator<Item = usize> + '_ {
        let hits = self.laid.hits.iter().enumerate();
        hits.filter(|(_, h)| controls::item_key(h).is_some()).map(|(i, _)| i)
    }

    fn has_items(&self) -> bool {
        self.laid.hits.iter().any(|h| controls::item_key(h).is_some())
    }

    /// Where its laid-out content starts on the Bar, DIPs.
    fn origin(&self) -> (f32, f32) {
        let r = self.rect;
        let x = r.x + (r.w - self.laid.width * self.fit) / 2.0;
        let y = r.y + (r.h - self.laid.height * self.fit) / 2.0;
        if self.fit < 1.0 { (x, y) } else { (x.round(), y.round()) }
    }

    /// Where hit `hit` is on the Bar, DIPs.
    fn hit_rect(&self, hit: usize) -> Option<RectF> {
        let (dx, dy) = self.origin();
        self.laid.hits.get(hit).map(|h| scaled(h.rect, self.fit).offset(dx, dy))
    }

    /// Its content with only the hits that answer on their own, and the index of each of those in `laid.hits`.
    fn items_laid(&self) -> (Laid, Vec<usize>) {
        let items: Vec<usize> = self.items().collect();
        let hits = items.iter().map(|&i| self.laid.hits[i].clone()).collect();
        (Laid { hits, ops: self.laid.ops.clone(), ..self.laid }, items)
    }

    /// What tells it from the other pills for screen readers; None for the Blob's gap.
    fn aloud_id(&self) -> Option<u64> {
        match &self.kind {
            PillKind::Bit { id, .. } => Some(aloud::id_of(("bit", self.zone, id))),
            PillKind::Notice(_) => Some(aloud::id_of("notice")),
            PillKind::Blob { .. } => None,
        }
    }

    fn key(&self, hit: usize) -> Option<&str> {
        self.laid.hits.get(hit).and_then(controls::item_key)
    }
}

fn resolve_effects(theme: &Theme, effects: Option<&EffectOverrides>) -> Option<Box<Theme>> {
    effects.filter(|e| !e.is_empty()).map(|e| Box::new(theme.with_effects(e)))
}

#[derive(PartialEq)]
struct Backdrop {
    rect: RectF,
    /// First pill of the group, or None for the rail.
    pill: Option<usize>,
    /// None when the group can share the glass rail, but still needs its own outline.
    fill: Option<Fill>,
}

fn backdrops(
    pills: &[Pill],
    joined: bool,
    rail: Rail,
    bounds: RectF,
    base: &Theme,
    rail_theme: &Theme,
    scale: f32,
) -> Vec<Backdrop> {
    let mut panels = Vec::new();
    let rail_fill = match rail {
        Rail::Transparent => None,
        Rail::Glass => Some(Fill::glass(rail_theme, scale)),
        Rail::Solid => Some(Fill::Solid(rail_theme.palette.surface.with_alpha(255))),
    };
    if rail_fill.is_some() {
        panels.push(Backdrop { rect: bounds, pill: None, fill: rail_fill });
    }
    if base.material != Material::Transparent {
        let mut start = 0;
        for group in pills.chunk_by(|a, b| joined && a.joins(b)) {
            let pill = &group[0];
            if !pill.is_blob() {
                let first = pill.rect;
                let last = group[group.len() - 1].rect;
                let rect = RectF::new(first.x, first.y, last.right() - first.x, last.bottom() - first.y);
                let effects = pill.effects();
                let fill = Fill::panel(effects.unwrap_or(base), scale);
                let share = rail == Rail::Glass
                    && base.material == Material::Glass
                    && effects.is_none()
                    && rail_fill == Some(fill);
                panels.push(Backdrop { rect, pill: Some(start), fill: (!share).then_some(fill) });
            }
            start += group.len();
        }
    }
    panels
}

pub(crate) struct Bar {
    pub id: u32,
    pub monitor: Monitor,
    pub config: BarConfig,
    window: Window,
    /// None until Explorer takes the registration.
    appbar: Option<AppBar>,
    /// The strip Explorer granted, for a Bar that keeps windows off it.
    strip: Option<Rect>,
    layer: Layer,
    surface: Surface,
    panels: Vec<Panel>,
    backdrops: Vec<Backdrop>,
    rail_theme: Option<Box<Theme>>,
    pills: Vec<Pill>,
    hover: Option<Spot>,
    pointer: Option<(i32, i32)>,
    wheel: Wheel,
    ignore_release: bool,
    focus: Option<Spot>,
    /// Where keyboard focus was when a popover took it, to go back there when the popover closes.
    resume: Option<Spot>,
    press: Option<Press>,
    drag: Option<Dragging>,
    /// The window that had focus before the Bar took it, to give it back on Escape.
    previous: Option<WindowId>,
    /// Behind a fullscreen app. A new Bar starts so, until `hide` shows it.
    hidden: bool,
    /// Where the Blob's gap was last laid out, to tell the app when it moves.
    blob_gap: Option<Rect>,
    /// A side Bar anchors the Blob at a horizontal screen edge instead of leaving a gap.
    detached_blob: Option<Slot>,
}

impl Bar {
    /// A Bar on `monitor`; only the main screen receives the Blob settings.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        env: &Env,
        id: u32,
        monitor: Monitor,
        config: BarConfig,
        name: &str,
        glaze: &GlazeConfig,
        blob: Option<&BlobConfig>,
        specs: &BTreeMap<String, Spec>,
        theme: &Theme,
        locale: &LocaleNames,
    ) -> mochi_windows::Result<Self> {
        let mut pills = Vec::new();
        let mut detached_blob = None;
        for (zone, ids) in [&config.left, &config.centre, &config.right].into_iter().enumerate() {
            for id in ids {
                if id.get_ref() == BLOB {
                    let Some(blob) = blob else { continue };
                    if config.edge.is_vertical() {
                        detached_blob = Some(geometry::detached_blob(
                            monitor.rect,
                            monitor.work,
                            monitor.scale(),
                            *blob.edge.get_ref(),
                            *config.thickness.get_ref(),
                            *blob.width.get_ref(),
                        ));
                    } else {
                        let length = if blob.style == BlobStyle::Hidden { 0.0 } else { *blob.width.get_ref() };
                        pills.push(Pill {
                            kind: PillKind::Blob { length },
                            zone,
                            look: Node::Spacer(0.0),
                            laid: Laid::default(),
                            rect: RectF::default(),
                            fit: 1.0,
                            dirty: false,
                        });
                    }
                    continue;
                }
                let Some(spec) = specs.get(id.get_ref()) else { continue };
                if let Some(pill) = Pill::from_spec(spec, zone, locale, theme, glaze) {
                    pills.push(pill);
                }
            }
        }
        let spec = WindowSpec { title: "Mochi Bar", kind: WindowKind::Overlay, rect: monitor.rect };
        let window = Window::create(&spec, env.handler(Target::Bar(id)))?;
        // Explorer may be too busy at sign-in; `Host::keep_space` tries again.
        let appbar = AppBar::register(&window).ok();
        let layer = Layer::attach(&env.compositor, &window)?;
        let surface = env.painter.surface(1, 1)?;
        layer.add_surface(&surface, 0.0, 0.0)?;
        let mut bar = Self {
            id,
            monitor,
            config,
            window,
            appbar,
            strip: None,
            layer,
            surface,
            panels: Vec::new(),
            backdrops: Vec::new(),
            rail_theme: resolve_effects(theme, glaze.bar.get(name)),
            pills,
            hover: None,
            pointer: None,
            wheel: Wheel::default(),
            ignore_release: false,
            focus: None,
            resume: None,
            press: None,
            drag: None,
            previous: None,
            hidden: true,
            blob_gap: None,
            detached_blob,
        };
        bar.place()?;
        bar.layout(env, theme);
        Ok(bar)
    }

    /// Hides the Bar behind a fullscreen app on its screen, or shows it again.
    pub fn hide(&mut self, env: &Env, hide: bool) -> Request {
        if hide == self.hidden {
            return Request::Nothing;
        }
        self.hidden = hide;
        if hide {
            self.pointer = None;
            self.hover = None;
            self.press = None;
            self.cancel_drag();
            self.window.hide();
        } else {
            self.window.show();
            self.window.raise();
        }
        env.emit(Outgoing::Rearranged);
        if hide { Request::Hidden } else { Request::Repositioned }
    }

    /// Keeps the Bar below the Blob's window, which is wider than its gap at times: a click on the Bar would bring it
    /// up over the rest of the Blob.
    pub fn keep_below(&self, blob: Option<WindowId>) {
        self.window.keep_below(blob);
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
            let strip = appbar.reserve(edge, self.monitor.rect, thickness + margin);
            self.strip = Some(strip);
            strip
        } else {
            self.strip = None;
            geometry::strip(self.monitor.work, edge, thickness + margin)
        };
        // A rail goes from end to end and only the pills on it keep to `max_width` (`layout`). Without one the window
        // is no wider than they are.
        let limit = if self.config.rail == Rail::Transparent { *self.config.max_width.get_ref() } else { 0.0 };
        let max_width = (limit * scale).round() as i32;
        self.window.set_rect(geometry::bar_rect(strip, edge, margin, max_width))
    }

    /// Whether Explorer does not have the Bar or its strip, as after it started again: `work` is the work area of the
    /// Bar's screen now.
    pub fn lost_space(&self, work: Rect) -> bool {
        self.appbar.is_none() || self.config.reserve && self.strip.is_none_or(|strip| strip.overlaps(&work))
    }

    pub fn visible(&self) -> bool {
        !self.hidden
    }

    pub fn can_focus(&self) -> bool {
        self.visible() && self.pills.iter().any(|p| !p.is_blob())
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

    /// The Blob follows its Bar's visibility even when anchored separately.
    pub fn blob_slot(&self) -> Option<Slot> {
        if self.hidden {
            return None;
        }
        if let Some(slot) = self.detached_blob {
            return Some(slot);
        }
        let gap = self.blob_gap?;
        let edge = self.config.edge;
        Some(Slot { screen: self.monitor.rect, bar: self.window.rect(), gap, edge, scale: self.scale() })
    }

    /// Gives `event` to every Bit; returns whether one changed, be it only in its open look or its tooltip.
    pub fn event(&mut self, env: &Env, theme: &Theme, event: &Event) -> bool {
        let mut changed = false;
        for pill in &mut self.pills {
            if let PillKind::Bit { bit, .. } = &mut pill.kind
                && bit.update(event)
            {
                pill.dirty |= bit.closed() != pill.look;
                changed = true;
            }
        }
        if self.pills.iter().any(|pill| pill.dirty) {
            self.layout(env, theme);
        } else if changed {
            self.window.tell(|| self.scene());
        }
        changed
    }

    /// Gives new Bits the last state of everything (see `mochi_bits::catch_up`).
    pub fn catch_up(&mut self, env: &Env, theme: &Theme, known: &HashMap<String, Event>) {
        for pill in &mut self.pills {
            if let PillKind::Bit { bit, .. } = &mut pill.kind {
                mochi_bits::catch_up(bit.as_mut(), known.values());
                pill.dirty = true;
            }
        }
        self.layout(env, theme);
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
        let old = self.pills.iter().position(|p| matches!(p.kind, PillKind::Notice(_)));
        if let Some(at) = old {
            self.pills.remove(at);
        }
        let at = self.pills.iter().position(|p| p.zone == 2).unwrap_or(self.pills.len());
        if let Some(message) = notice {
            let pill = Pill {
                kind: PillKind::Notice(message.to_string()),
                zone: 2,
                look: Node::Spacer(0.0),
                laid: Laid::default(),
                rect: RectF::default(),
                fit: 1.0,
                dirty: true,
            };
            self.pills.insert(at, pill);
        }
        self.wheel = Wheel::default();
        self.ignore_release |= self.press.take().is_some();
        self.cancel_drag();
        // Inserting or removing the notice shifts the right zone, not its keyboard selection.
        for (pill, hit) in [&mut self.focus, &mut self.resume].into_iter().flatten() {
            if *pill >= at {
                match (old, notice) {
                    (None, Some(_)) => *pill += 1,
                    (Some(_), None) if *pill > at => *pill -= 1,
                    (Some(_), None) => *hit = None,
                    _ => {}
                }
            }
        }
        self.layout(env, theme);
    }

    pub fn pill_theme<'a>(&'a self, pill: usize, base: &'a Theme) -> &'a Theme {
        self.pills[pill].effects().unwrap_or(base)
    }

    /// The Bit of a pill.
    pub fn bit(&self, pill: usize) -> Option<&dyn Bit> {
        match &self.pills.get(pill)?.kind {
            PillKind::Bit { bit, .. } => Some(bit.as_ref()),
            PillKind::Notice(_) | PillKind::Blob { .. } => None,
        }
    }

    /// Where item `key` of a pill is on screen, while its closed look shows it.
    pub fn item_anchor(&self, pill: usize, key: &str) -> Option<Rect> {
        let p = self.pills.get(pill)?;
        let hit = p.items().find(|&i| p.key(i) == Some(key))?;
        Some(self.to_screen(p.hit_rect(hit)?))
    }

    /// The pill and key of the item under the pointer.
    pub fn hovered_item(&self) -> Option<(usize, &str)> {
        let (pill, hit) = self.hover?;
        Some((pill, self.pills[pill].key(hit?)?))
    }

    fn horizontal(&self) -> bool {
        !self.config.edge.is_vertical()
    }

    pub fn screen_rect(&self, pill: usize) -> Rect {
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
        let mut cancel = false;
        for (i, pill) in self.pills.iter_mut().enumerate().filter(|(_, p)| p.dirty) {
            let theme = pill.effects().unwrap_or(theme);
            let look = pill.node();
            let laid = if horizontal {
                layout(&look, MAX_PILL, theme, measure)
            } else {
                // Give a padded Tasks icon its full width before fitting; otherwise the row clips its last child.
                layout(&upright(look.clone()), (inner - 2.0).max(32.0), theme, measure)
            };
            for (index, hit) in [&mut self.focus, &mut self.resume].into_iter().flatten() {
                if *index == i {
                    *hit = controls::remap_focus(&pill.laid, &laid, *hit);
                }
            }
            // Never drop or release onto a replacement item at the same hit index.
            let replaced = |hit| pill.key(hit) != laid.hits.get(hit).and_then(controls::item_key);
            cancel |= self.drag.as_ref().is_some_and(|d| d.pill == i && replaced(d.hit))
                || self.press.as_ref().is_some_and(|p| p.pill == i && replaced(p.hit));
            pill.look = look;
            pill.laid = laid;
            pill.dirty = false;
        }
        let limit = if horizontal { *self.config.max_width.get_ref() } else { 0.0 };
        let (from, length) = geometry::content(length, limit);
        let (lengths, gap) = fit_pills(&mut self.pills, horizontal, inner, length, theme.gap);
        // Pill storage and placement are both in zone order, including the notice.
        let centre = self.pills.partition_point(|p| p.zone == 0);
        let right = self.pills.partition_point(|p| p.zone < 2);
        let zones = [&lengths[..centre], &lengths[centre..right], &lengths[right..]];
        for (pill, (start, len)) in self.pills.iter_mut().zip(geometry::place_pills(zones, length, gap)) {
            pill.rect = if horizontal {
                RectF::new(from + start, PILL_INSET, len, inner)
            } else {
                RectF::new(PILL_INSET, start, inner, len)
            };
        }
        self.update_panels(theme, scale, RectF::new(0.0, 0.0, w as f32 / scale, h as f32 / scale));
        if !self.config.reserve && self.config.rail == Rail::Transparent {
            let rects: Vec<Rect> = if theme.material == Material::Transparent {
                self.pills.iter().filter(|p| !p.is_blob()).map(|p| px(p.rect, scale)).collect()
            } else {
                self.backdrops.iter().map(|panel| px(panel.rect, scale)).collect()
            };
            self.window.set_region(Some(&rects));
        } else {
            self.window.set_region(None);
        }
        self.fix_focus();
        if cancel {
            self.ignore_release = true;
            self.press = None;
            self.cancel_drag();
        }
        if self.drag.is_none() {
            self.hover = self.pointer.and_then(|(x, y)| self.spot_at(x, y));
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

    /// Pills that would touch are one pill.
    fn joined(&self, theme: &Theme) -> bool {
        self.config.pills == Pills::Joined || theme.gap <= 0.0
    }

    fn corner_radius(&self, theme: &Theme) -> f32 {
        self.config.radius.as_ref().map_or(theme.radius, |r| *r.get_ref())
    }

    fn panel_radius(&self, theme: &Theme, rect: RectF, rail: bool) -> f32 {
        if rail && self.config.radius.is_none() && *self.config.margin.get_ref() == 0.0 {
            return 0.0;
        }
        self.corner_radius(theme).min(rect.h / 2.0).min(rect.w / 2.0)
    }

    fn update_panels(&mut self, theme: &Theme, scale: f32, bounds: RectF) {
        let rail_theme = self.rail_theme.as_deref().unwrap_or(theme);
        let joined = self.joined(theme);
        let panels = backdrops(&self.pills, joined, self.config.rail, bounds, theme, rail_theme, scale);
        if panels == self.backdrops {
            return;
        }
        let _ = self.layer.clear_panels();
        self.panels.clear();
        for panel in &panels {
            let Some(fill) = panel.fill else { continue };
            let r = panel.rect;
            let radius = self.panel_radius(theme, r, panel.pill.is_none());
            match self.layer.add_panel(r.x * scale, r.y * scale, r.w * scale, r.h * scale, radius * scale, fill) {
                Ok(panel) => self.panels.push(panel),
                Err(error) => eprintln!("mochi: bar panel: {error}"),
            }
        }
        self.backdrops = panels;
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
        let bar_radius = self.corner_radius(theme);
        let item_radius = (bar_radius * 0.6).round();
        let dragged = self.drag.as_ref().map(|d| (d.pill, Some(d.hit)));
        let mut ops = Vec::new();
        for panel in &self.backdrops {
            let r = panel.rect;
            let radius = self.panel_radius(theme, r, panel.pill.is_none());
            // A rail is lit as a whole; pills on it stand out by their fill alone.
            if panel.pill.is_none() || self.config.rail == Rail::Transparent {
                ops.extend(DrawOp::wash(r, radius, theme));
            }
            let effects = match panel.pill {
                None => self.rail_theme.as_deref().unwrap_or(theme),
                Some(i) => {
                    let solid_on_rail = self.config.rail != Rail::Transparent && theme.material == Material::Solid;
                    if panel.fill.is_none() || solid_on_rail {
                        ops.push(DrawOp::Fill { rect: r, radius, colour: p.raised.with_alpha(12) });
                    }
                    self.pill_theme(i, theme)
                }
            };
            ops.extend(DrawOp::border(r, radius, effects));
        }
        if theme.material != Material::Transparent && self.joined(theme) {
            for pair in self.pills.windows(2).filter(|pair| pair[0].joins(&pair[1])) {
                let rect = divider(pair[0].rect, pair[1].rect, horizontal, scale);
                ops.push(DrawOp::Fill { rect, radius: 0.0, colour: p.text.with_alpha(46) });
            }
        }
        for (i, pill) in self.pills.iter().enumerate().filter(|(_, p)| !p.is_blob()) {
            let r = pill.rect.inset(2.0);
            let radius = (bar_radius * 0.8).min(r.h / 2.0).min(r.w / 2.0);
            // An item pill lights up item by item, not as a whole.
            let hovered = self.hover == Some((i, None)) && !pill.has_items();
            if hovered || self.focus == Some((i, None)) {
                ops.push(DrawOp::Fill { rect: r, radius, colour: p.accent.with_alpha(32) });
            }
            for hit in pill.items() {
                let spot = Some((i, Some(hit)));
                if (self.hover == spot || self.focus == spot || dragged == spot)
                    && let Some(rect) = pill.hit_rect(hit)
                {
                    ops.push(DrawOp::Fill { rect: rect.inset(1.0), radius: item_radius, colour: p.raised });
                }
            }
            let (dx, dy) = pill.origin();
            ops.extend(pill.laid.ops.iter().cloned().map(|op| fit_op(op, pill.fit).offset(dx, dy)));
            match self.focus {
                Some((f, None)) if f == i => {
                    ops.push(DrawOp::Stroke { rect: r.inset(1.0), radius, colour: p.focus, width: 2.0 });
                }
                Some((f, Some(hit))) if f == i => {
                    if let Some(rect) = pill.hit_rect(hit) {
                        ops.push(DrawOp::Stroke {
                            rect: rect.inset(1.0),
                            radius: item_radius,
                            colour: p.focus,
                            width: 2.0,
                        });
                    }
                }
                _ => {}
            }
        }
        if let Some(drag) = &self.drag {
            let pill = &self.pills[drag.pill];
            let rect = pill.laid.hits[drag.hit].rect;
            let (mut dx, mut dy) = pill.origin();
            let r = scaled(rect, pill.fit).offset(dx, dy);
            if horizontal {
                dx += geometry::drag_offset(r.x, r.w, drag.grab, drag.pointer, w as f32 / scale);
            } else {
                dy += geometry::drag_offset(r.y, r.h, drag.grab, drag.pointer, h as f32 / scale);
            }
            let preview = mochi_ui::preview::item(&pill.laid.ops, rect, (0.0, 0.0), item_radius, theme);
            ops.extend(preview.map(|op| fit_op(op, pill.fit).offset(dx, dy)));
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
        env.painter.draw(&self.surface, &ops, scale)?;
        self.window.tell(|| self.scene());
        Ok(())
    }

    /// The Bar in words: a button per pill, or a group with what answers on its own in it.
    fn scene(&self) -> Scene {
        let mut scene = Scene::window("Mochi Bar");
        let scale = self.scale();
        let on_bar = Place { scale, ..Place::default() };
        for (index, pill) in self.pills.iter().enumerate() {
            let Some(id) = pill.aloud_id() else { continue };
            let (name, tip) = match &pill.kind {
                PillKind::Bit { bit, .. } => (bit.title(), bit.tooltip()),
                PillKind::Notice(message) => ("Notice from Mochi".into(), Some(message.clone())),
                PillKind::Blob { .. } => continue,
            };
            let node = aloud::Node { id, name, rect: on_bar.pixels(pill.rect), ..aloud::Node::default() };
            if pill.has_items() {
                let parent = scene.push(aloud::Node { role: Role::Group, ..node });
                let (dx, dy) = pill.origin();
                let offset = (dx / pill.fit, dy / pill.fit);
                let place = Place { parent, seed: id, offset, scale: scale * pill.fit, clip: None };
                let (laid, items) = pill.items_laid();
                let focus = self.focus.filter(|(at, _)| *at == index).and_then(|(_, hit)| hit);
                scene.add(&laid, &place, focus.and_then(|hit| items.iter().position(|&item| item == hit)));
                continue;
            }
            let content = pill.node();
            let texts = content.texts();
            // What a mistake is stands in its tip only.
            let help = match (&pill.kind, tip) {
                (PillKind::Notice(_), Some(tip)) => tip,
                (_, Some(tip)) if texts.is_empty() => tip,
                _ => texts.join(", "),
            };
            let help = help.replace('\n', ", ");
            scene.push(aloud::Node { role: Role::Button, help, focusable: true, acts: true, ..node });
            if self.focus == Some((index, None)) {
                scene.focus = Some(id);
            }
        }
        scene
    }

    /// Does what a screen reader wants with a pill or an item.
    fn heard(&mut self, env: &Env, theme: &Theme) -> Request {
        self.window.tell(|| self.scene());
        let Some((id, act)) = self.window.take_act() else { return Request::Nothing };
        let spot = self.pills.iter().enumerate().find_map(|(index, pill)| {
            let own = pill.aloud_id()?;
            if own == id {
                return Some((index, None));
            }
            let (laid, items) = pill.items_laid();
            let at = aloud::ids(&laid.hits, own).iter().position(|item| *item == id)?;
            Some((index, Some(items[at])))
        });
        match (spot, act) {
            (Some(spot), Act::Do) => self.click(env, spot, MouseButton::Left, self.focus.is_some()),
            (Some(spot), Act::Focus) if self.stops().contains(&spot) => {
                if self.focus.is_none() {
                    self.resume = Some(spot);
                    self.take_focus(env, theme, false);
                } else {
                    self.focus = Some(spot);
                    let _ = self.paint(env, theme);
                }
                Request::Quiet
            }
            _ => Request::Nothing,
        }
    }

    /// Where keyboard focus can rest: every item of a pill with items, and every other pill but the Blob's gap,
    /// which the Blob covers (`blob.open` reaches it).
    fn stops(&self) -> Vec<Spot> {
        let pills: Vec<_> = self.pills.iter().map(|p| (!p.is_blob()).then(|| p.items().count())).collect();
        let mut stops = geometry::focus_stops(&pills);
        // Hits can include other controls alongside items. Map each item number once.
        let mut hits = self.pills.iter().flat_map(Pill::items);
        for (_, item) in &mut stops {
            if item.is_some() {
                *item = hits.next();
            }
        }
        stops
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
        let (dx, dy) = p.origin();
        let (x, y) = ((x - dx) / p.fit, (y - dy) / p.fit);
        let item = p.items().find(|&i| p.laid.hits[i].rect.contains(x, y));
        Some((pill, item))
    }

    /// An item's key and where it is on screen.
    fn item_at(&self, (pill, hit): Spot) -> Option<(String, Rect)> {
        let p = self.pills.get(pill)?;
        let hit = hit?;
        Some((p.key(hit)?.to_string(), self.to_screen(p.hit_rect(hit)?)))
    }

    /// Where each item of a pill is along the Bar: start and length, DIPs.
    fn spans(&self, pill: usize) -> Vec<(f32, f32)> {
        let p = &self.pills[pill];
        let horizontal = self.horizontal();
        let rects = p.items().filter_map(|i| p.hit_rect(i));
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
        let Some(from) = self.pills[press.pill].items().position(|i| i == press.hit) else { return false };
        let Some(rect) = self.pills[press.pill].hit_rect(press.hit) else { return false };
        let pointer = self.along(px, py);
        let grab = pointer - if self.horizontal() { rect.x } else { rect.y };
        self.drag = Some(Dragging { pill: press.pill, hit: press.hit, from, to: from, grab, pointer });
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
        let pointer = self.along(x, y);
        if pointer == drag.pointer {
            return;
        }
        let to = geometry::drop_index(&self.spans(drag.pill), drag.from, pointer);
        if let Some(drag) = &mut self.drag {
            drag.pointer = pointer;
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
            self.ignore_release = true;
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

    pub fn take_focus(&mut self, env: &Env, theme: &Theme, from_popover: bool) {
        let stops = self.stops();
        let Some(first) = stops.first().copied() else { return };
        let resume = self.resume.take().filter(|s| stops.contains(s));
        if !from_popover && self.focus.is_none() {
            self.previous = toplevel::foreground().filter(|w| *w != self.window.id());
        }
        self.window.set_activatable(true);
        if !self.window.activate() && !self.window.is_active() {
            self.window.set_activatable(false);
            return;
        }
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
            toplevel::give_back(previous);
        }
        if let Err(error) = self.paint(env, theme) {
            eprintln!("mochi: bar paint: {error}");
        }
    }

    pub fn hovered_tooltip(&self) -> Option<(usize, String)> {
        let (pill, None) = self.hover? else { return None };
        let text = match &self.pills[pill].kind {
            PillKind::Bit { bit, .. } => bit.tooltip()?,
            PillKind::Notice(message) => format!("{message}\nClick to open mochi.toml"),
            PillKind::Blob { .. } => return None,
        };
        Some((pill, text))
    }

    pub fn window_event(&mut self, env: &Env, theme: &Theme, event: WindowEvent) -> Request {
        match event {
            WindowEvent::MouseDown { button: MouseButton::Left, x, y, .. } => {
                self.ignore_release = false;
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
                self.drag_to(env, theme, x, y);
                Request::Quiet
            }
            WindowEvent::MouseMove { x, y } => {
                self.pointer = Some((x, y));
                let spot = self.spot_at(x, y);
                if spot == self.hover {
                    return Request::Nothing;
                }
                self.hover = spot;
                let _ = self.paint(env, theme);
                Request::Pointer(spot.and_then(|s| self.item_at(s).map(|(key, anchor)| (s.0, key, anchor))))
            }
            WindowEvent::Hover { x, y } if self.drag.is_none() && self.press.is_none() => {
                let Some(spot) = self.spot_at(x, y).filter(|s| Some(*s) == self.hover) else { return Request::Nothing };
                if let Some((key, anchor)) = self.item_at(spot) {
                    return Request::Rest { pill: spot.0, key, anchor };
                }
                Request::Tooltip(self.hovered_tooltip())
            }
            // With the capture held, the drag goes on outside the window; moves outside the Bar cancel it.
            WindowEvent::MouseLeave if self.drag.is_some() => Request::Nothing,
            WindowEvent::MouseLeave => {
                self.pointer = None;
                self.wheel = Wheel::default();
                self.hover = None;
                self.press = None;
                let _ = self.paint(env, theme);
                Request::Pointer(None)
            }
            WindowEvent::Click { button: MouseButton::Left, x, y } if self.drag.is_some() => {
                self.drag_to(env, theme, x, y);
                self.finish_drag(env);
                self.pointer = Some((x, y));
                self.hover = self.spot_at(x, y);
                let _ = self.paint(env, theme);
                Request::Nothing
            }
            WindowEvent::Click { button: MouseButton::Left, .. } if self.ignore_release => Request::Nothing,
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
                    let steps = self.wheel.steps(pill, delta);
                    if steps == 0 {
                        return Request::Nothing;
                    }
                    let overridden = if steps > 0 { &overrides.wheel_up } else { &overrides.wheel_down };
                    if let Some(action) = overridden.clone().or_else(|| bit.wheel(steps)) {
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
                    return Request::Quiet;
                }
                let focus = self.focus.unwrap_or((0, None));
                match vk {
                    VK_RETURN | VK_SPACE => self.click(env, focus, MouseButton::Left, true),
                    VK_APPS => self.click(env, focus, MouseButton::Right, true),
                    VK_F10 if modifiers.shift => self.click(env, focus, MouseButton::Right, true),
                    VK_ESCAPE => {
                        self.release_focus(env, theme, true);
                        Request::Quiet
                    }
                    _ => Request::Nothing,
                }
            }
            WindowEvent::Reader => self.heard(env, theme),
            WindowEvent::Activated(false) if self.focus.is_some() => {
                self.release_focus(env, theme, false);
                Request::Nothing
            }
            WindowEvent::AppBar { notification: appbar::POSITION_CHANGED, .. } => {
                if self.place().is_ok() {
                    self.layout(env, theme);
                    return Request::Repositioned;
                }
                Request::Nothing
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

/// Fit each Bit across the Bar first. Only if the zones would overlap, shrink their lengths and gaps
/// together. The Blob owns its own window, so its slot stays fixed.
fn fit_pills(pills: &mut [Pill], horizontal: bool, inner: f32, length: f32, gap: f32) -> (Vec<f32>, f32) {
    let mut room = length - 2.0 * geometry::END_PAD;
    let mut used = gap * pills.len().saturating_sub(1) as f32;
    let mut lengths = Vec::with_capacity(pills.len());
    for pill in pills.iter_mut() {
        if let PillKind::Blob { length } = pill.kind {
            room -= length;
            lengths.push(length);
            continue;
        }
        let (across, along, pad) = if horizontal {
            (pill.laid.height, pill.laid.width, PILL_PAD)
        } else {
            (pill.laid.width, pill.laid.height, 2.0 * PILL_INSET)
        };
        pill.fit = if across > inner { inner / across } else { 1.0 };
        let size = along * pill.fit + 2.0 * pad;
        lengths.push(size);
        used += size;
    }
    if used <= room || used == 0.0 {
        return (lengths, gap);
    }
    let factor = room.max(0.0) / used;
    for (pill, size) in pills.iter_mut().zip(&mut lengths) {
        if !pill.is_blob() {
            pill.fit *= factor;
            *size *= factor;
        }
    }
    (lengths, gap * factor)
}

fn scaled(r: RectF, factor: f32) -> RectF {
    RectF::new(r.x * factor, r.y * factor, r.w * factor, r.h * factor)
}

/// Keep glyphs, bitmap icons, badges and progress marks in the same coordinate system as item hits.
fn fit_op(mut op: DrawOp, factor: f32) -> DrawOp {
    if factor == 1.0 {
        return op;
    }
    let rect = match &mut op {
        DrawOp::Text { rect, font, .. } => {
            font.size *= factor;
            rect
        }
        DrawOp::Fill { rect, radius, .. } => {
            *radius *= factor;
            rect
        }
        DrawOp::Stroke { rect, radius, width, .. } => {
            *radius *= factor;
            *width *= factor;
            rect
        }
        DrawOp::Picture { rect, radius, .. } => {
            *radius *= factor;
            rect
        }
        DrawOp::Ring { rect, width, .. } => {
            *width *= factor;
            rect
        }
        DrawOp::AppIcon { rect, .. }
        | DrawOp::Mark { rect, .. }
        | DrawOp::Thumbnail { rect, .. }
        | DrawOp::Glow { rect, .. }
        | DrawOp::Bars { rect, .. } => rect,
    };
    *rect = scaled(*rect, factor);
    op
}

/// A pill's content for a vertical Bar: what a Bit lays out as one row is stacked and centred instead.
fn upright(node: Node) -> Node {
    match node {
        Node::Row { children, .. } => Node::Column { children, gap: Some(2.0), align: mochi_ui::Align::Centre },
        other => other,
    }
}

/// A single physical pixel centred in the configured gap, aligned to the monitor's pixel grid.
fn divider(a: RectF, b: RectF, horizontal: bool, scale: f32) -> RectF {
    let snap = |value: f32| (value * scale).round() / scale;
    if horizontal {
        RectF::new(snap((a.right() + b.x) / 2.0), snap(a.y + a.h * 0.23), 1.0 / scale, snap(a.h * 0.54))
    } else {
        RectF::new(snap(a.x + a.w * 0.23), snap((a.bottom() + b.y) / 2.0), snap(a.w * 0.54), 1.0 / scale)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_overridden_bits_split_a_zone_and_draw_their_own_glass() {
        let text = "
            [bar.main]
            left = ['clock', 'power', 'work', 'system', 'window']
            [bit.work]
            type = 'clock'
            [glaze.bit.power]
            [glaze.bit.work]
            border_width = 0
            [glaze.bar.main]
            blur = 0
            tint_opacity = 20
        ";
        let config = mochi_core::config::Config::parse(text).unwrap();
        let locale = LocaleNames::english();
        let specs = mochi_bits::resolve::resolve(&config, text, &locale).unwrap();
        let base = Theme::default();
        let pills: Vec<_> = config.bar["main"]
            .left
            .iter()
            .enumerate()
            .map(|(i, id)| {
                let mut pill = Pill::from_spec(&specs[id.get_ref()], 0, &locale, &base, &config.glaze).unwrap();
                pill.rect = RectF::new(4.0, i as f32 * 15.0, 16.0, 12.0);
                pill
            })
            .collect();
        let bounds = RectF::new(0.0, 0.0, 24.0, 80.0);
        let apart = backdrops(&pills, false, Rail::Transparent, bounds, &base, &base, 1.5);
        assert_eq!(apart.iter().map(|p| p.rect).collect::<Vec<_>>(), pills.iter().map(|p| p.rect).collect::<Vec<_>>());
        let shared = backdrops(&pills, true, Rail::Glass, bounds, &base, &base, 1.5);
        let inherited = Fill::glass(&base, 1.5);
        assert_eq!(shared.iter().map(|p| p.fill).collect::<Vec<_>>(), [Some(inherited), None, Some(inherited), None]);
        assert_eq!(shared[1].rect, RectF::new(4.0, 0.0, 16.0, 27.0));
        assert_eq!(shared[2].rect, pills[2].rect);
        assert_eq!(shared[3].rect, RectF::new(4.0, 45.0, 16.0, 27.0));
        let work = pills[shared[2].pill.unwrap()].effects().unwrap();
        assert!(DrawOp::border(shared[2].rect, 6.0, work).is_none());

        // A differently tinted rail cannot supply the inherited Bits' glass.
        let rail = base.with_effects(&config.glaze.bar["main"]);
        let separate = backdrops(&pills, true, Rail::Glass, bounds, &base, &rail, 1.5);
        assert_eq!(separate[0].fill, Some(Fill::Glass { tint: base.palette.surface.with_alpha(51), blur: 0.0 }));
        assert!(separate[1..].iter().all(|p| p.fill == Some(inherited)));
    }

    #[test]
    fn compact_icons_and_hits_fit_together_and_recover_when_room_returns() {
        use mochi_core::events::IconRef;
        use mochi_ui::{ItemState, Measure};

        let icon = Node::AppIcon { icon: IconRef::borrowed(1), size: 18.0 };
        let item = Node::item(icon, "app", "App", ItemState::Active);
        let theme = Theme::default();
        struct IconsOnly;
        impl Measure for IconsOnly {
            fn text(&self, _: &str, _: &mochi_ui::Font) -> (f32, f32) {
                unreachable!()
            }
        }
        let mut pills = [Pill {
            kind: PillKind::Notice(String::new()),
            zone: 0,
            look: Node::Spacer(0.0),
            laid: layout(&item, MAX_PILL, &theme, &IconsOnly),
            rect: RectF::default(),
            fit: 1.0,
            dirty: false,
        }];
        for horizontal in [true, false] {
            for inner in [16.0, 20.0, 28.0] {
                let (lengths, _) = fit_pills(&mut pills, horizontal, inner, 800.0, 6.0);
                let p = &mut pills[0];
                let len = lengths[0];
                p.rect = if horizontal { RectF::new(0.0, 0.0, len, inner) } else { RectF::new(0.0, 0.0, inner, len) };
                let hit = p.hit_rect(0).unwrap();
                assert!(hit.x >= 0.0 && hit.y >= 0.0 && hit.right() <= p.rect.w && hit.bottom() <= p.rect.h);
                let (x, y) = p.origin();
                let DrawOp::AppIcon { rect, .. } = fit_op(p.laid.ops[1].clone(), p.fit) else { panic!() };
                assert_eq!(rect.w, rect.h);
                assert_eq!(rect.w, 18.0 * inner.min(24.0) / 24.0);
                assert!(hit.contains(x + rect.x, y + rect.y) && hit.contains(x + rect.right(), y + rect.bottom()));
            }
        }
    }

    #[test]
    fn crowded_zones_fit_without_rescaling_cached_glyphs_or_the_blob() {
        let pill = |zone, kind| Pill {
            kind,
            zone,
            look: Node::Spacer(0.0),
            laid: Laid { width: 100.0, height: 20.0, ..Laid::default() },
            rect: RectF::default(),
            fit: 1.0,
            dirty: false,
        };
        let mut pills = [
            pill(0, PillKind::Notice(String::new())),
            pill(1, PillKind::Blob { length: 160.0 }),
            pill(2, PillKind::Notice(String::new())),
        ];
        let glyph = DrawOp::Text {
            rect: RectF::new(0.0, 0.0, 20.0, 20.0),
            text: glyph::APP.to_string(),
            font: mochi_ui::Font { family: Theme::default().icon_font, size: 16.0, bold: false },
            colour: Theme::default().palette.text,
            centre: true,
        };
        for width in [320.0, 800.0] {
            let (lengths, gap) = fit_pills(&mut pills, true, 28.0, width, 6.0);
            let placed = geometry::place_pills([&lengths[..1], &lengths[1..2], &lengths[2..]], width, gap);
            assert_eq!(placed[1].1, 160.0);
            assert!(placed.windows(2).all(|p| p[0].0 + p[0].1 <= p[1].0));
            let DrawOp::Text { rect, font, .. } = fit_op(glyph.clone(), pills[0].fit) else { panic!() };
            assert!((font.size - rect.h * 0.8).abs() < 0.001);
            if width == 320.0 {
                assert!(font.size < 16.0 && font.size > 0.0);
            } else {
                assert_eq!(font.size, 16.0);
            }
        }
    }

    #[test]
    fn separators_stay_between_controls_at_each_scale() {
        let first = RectF::new(4.0, 4.0, 27.0, 27.0);
        for scale in [1.0, 1.5, 2.0] {
            let right = first.offset(33.0, 0.0);
            let down = first.offset(0.0, 33.0);
            let v = divider(first, right, true, scale);
            let h = divider(first, down, false, scale);
            assert!(v.x >= first.right() && v.right() <= right.x);
            assert!(h.y >= first.bottom() && h.bottom() <= down.y);
            assert_eq!(v.w * scale, 1.0);
            assert_eq!(h.h * scale, 1.0);
            assert_eq!((v.x * scale).fract(), 0.0);
            assert_eq!((h.y * scale).fract(), 0.0);
        }
    }

    #[test]
    fn precision_wheel_accumulates_only_on_the_same_pill() {
        let mut wheel = Wheel::default();
        assert_eq!(wheel.steps(0, 60), 0);
        assert_eq!(wheel.steps(0, 60), 1);
        assert_eq!(wheel.steps(0, -90), 0);
        assert_eq!(wheel.steps(1, -30), 0);
        assert_eq!(wheel.steps(1, -210), -2);
    }
}
