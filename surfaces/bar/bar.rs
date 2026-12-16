//! One Bar on one screen: its window, app bar registration, pills, hover and keyboard focus, and the gap it keeps
//! for the Blob.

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
use mochi_windows::window::{MouseButton, Window, WindowEvent, WindowKind, WindowSpec};

use crate::geometry::{self, PILL_INSET, PILL_PAD};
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

/// What the Host must do after a window event on this Bar.
pub(crate) enum Request {
    Nothing,
    Toggle {
        pill: usize,
        from_keyboard: bool,
    },
    /// Show this text for the pill at this screen rectangle, or hide the tooltip.
    Tooltip(Option<(String, Rect)>),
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
    hover: Option<usize>,
    focus: Option<usize>,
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

    pub fn event(&mut self, env: &Env, theme: &Theme, event: &Event) {
        let mut changed = false;
        for pill in &mut self.pills {
            if let PillKind::Bit { bit, .. } = &mut pill.kind
                && bit.update(event)
            {
                pill.dirty = true;
                changed = true;
            }
        }
        if changed {
            self.layout(env, theme);
        }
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
        self.focus = self.focus.map(|f| f.min(self.pills.len().saturating_sub(1)));
        self.layout(env, theme);
    }

    /// The open look of a pill, with what is needed to place a popover for it.
    pub fn open_look(&self, pill: usize) -> Option<(Node, Rect, Monitor, Edge)> {
        let Pill { kind: PillKind::Bit { bit, .. }, .. } = self.pills.get(pill)? else { return None };
        Some((bit.open()?, self.screen_rect(pill), self.monitor.clone(), self.config.edge))
    }

    fn screen_rect(&self, pill: usize) -> Rect {
        let origin = self.window.rect();
        let s = self.scale();
        let r = self.pills[pill].rect;
        Rect::new(
            origin.x + (r.x * s).round() as i32,
            origin.y + (r.y * s).round() as i32,
            (r.w * s).round() as i32,
            (r.h * s).round() as i32,
        )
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
        let horizontal = !self.config.edge.is_vertical();
        let p = &theme.palette;
        let mut ops = Vec::new();
        for (i, pill) in self.pills.iter().enumerate().filter(|(_, p)| !p.is_blob()) {
            let r = pill.rect;
            let radius = theme.radius.min(r.h / 2.0).min(r.w / 2.0);
            if self.hover == Some(i) || self.focus == Some(i) {
                ops.push(DrawOp::Fill { rect: r, radius, colour: p.raised });
            }
            let dx = if horizontal { r.x + PILL_PAD } else { r.x + (r.w - pill.laid.width) / 2.0 };
            let dy = r.y + ((r.h - pill.laid.height) / 2.0).round();
            ops.extend(pill.laid.ops.iter().cloned().map(|op| op.offset(dx.round(), dy)));
            if self.focus == Some(i) {
                ops.push(DrawOp::Stroke { rect: r.inset(1.0), radius, colour: p.focus, width: 2.0 });
            }
        }
        env.painter.draw(&self.surface, &ops, scale)
    }

    /// Pills keyboard focus can rest on: all but the Blob's gap, which the Blob covers (`blob.open` reaches it).
    fn focusable(&self) -> Vec<usize> {
        (0..self.pills.len()).filter(|&i| !self.pills[i].is_blob()).collect()
    }

    fn pill_at(&self, x: i32, y: i32) -> Option<usize> {
        let s = self.scale();
        let (x, y) = (x as f32 / s, y as f32 / s);
        self.pills.iter().position(|p| p.rect.contains(x, y))
    }

    fn click(&mut self, env: &Env, pill: usize, button: MouseButton, from_keyboard: bool) -> Request {
        let Some(p) = self.pills.get(pill) else { return Request::Nothing };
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
                    mochi_bits::Response::Nothing => Request::Tooltip(None),
                }
            }
        }
    }

    pub fn take_focus(&mut self, env: &Env, theme: &Theme) {
        let Some(first) = self.focusable().first().copied() else { return };
        if self.focus.is_none() {
            self.previous = toplevel::foreground().filter(|w| *w != self.window.id());
        }
        self.window.set_activatable(true);
        self.window.activate();
        self.focus = Some(self.focus.unwrap_or(first));
        if let Err(error) = self.paint(env, theme) {
            eprintln!("mochi: bar paint: {error}");
        }
    }

    fn release_focus(&mut self, env: &Env, theme: &Theme, give_back: bool) {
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
            WindowEvent::MouseMove { x, y } => {
                let pill = self.pill_at(x, y);
                if pill != self.hover {
                    self.hover = pill;
                    let _ = self.paint(env, theme);
                    return Request::Tooltip(None);
                }
                Request::Nothing
            }
            WindowEvent::Hover { x, y } => {
                let Some(pill) = self.pill_at(x, y) else { return Request::Nothing };
                let text = match &self.pills[pill].kind {
                    PillKind::Bit { bit, .. } => bit.tooltip(),
                    PillKind::Notice(message) => Some(format!("{message}\nClick to open mochi.toml")),
                    PillKind::Blob { .. } => None,
                };
                Request::Tooltip(text.map(|t| (t, self.screen_rect(pill))))
            }
            WindowEvent::MouseLeave => {
                self.hover = None;
                let _ = self.paint(env, theme);
                Request::Tooltip(None)
            }
            WindowEvent::Click { button, x, y } => match self.pill_at(x, y) {
                Some(pill) => self.click(env, pill, button, false),
                None => Request::Nothing,
            },
            WindowEvent::Wheel { delta, x, y } => {
                let Some(pill) = self.pill_at(x, y) else { return Request::Nothing };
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
                    let focusable = self.focusable();
                    let at = self.focus.and_then(|f| focusable.iter().position(|&i| i == f));
                    self.focus = controls::step_focus(at, step, focusable.len()).map(|k| focusable[k]);
                    let _ = self.paint(env, theme);
                    return Request::Nothing;
                }
                let focus = self.focus.unwrap_or(0);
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
