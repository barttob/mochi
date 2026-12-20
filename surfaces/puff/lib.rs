//! Mochi Puff: short pop-ups for volume, brightness, microphone, Caps Lock, battery and devices.
//!
//! `Puff` runs on the interface thread. The app gives it the settings and each `PuffNews`; it either leaves the
//! news to the Blob (`in_blob`) or shows it in a bubble: a click-through overlay on the main screen that never takes
//! focus, stays hidden between pop-ups and goes when Puff is switched off. Window events that arrive while Puff is
//! busy are queued and handled afterwards, as in the Blob.

pub mod geometry;
pub mod logic;
pub mod view;

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::{Rc, Weak};

use mochi_core::config::{Config, PuffConfig, PuffPosition};
use mochi_core::events::{Need, PuffKind, PuffNews};
use mochi_core::geometry::Rect;
use mochi_glaze::{Material, Theme};
use mochi_ui::{DrawOp, RectF, layout};
use mochi_windows::composition::{Compositor, Fill, Layer, Panel};
use mochi_windows::monitors;
use mochi_windows::paint::{Painter, Surface};
use mochi_windows::window::{Window, WindowEvent, WindowKind, WindowSpec};

use geometry::{MainBar, Side};

/// Hides the bubble once its news has stayed long enough.
const STAY_TIMER: usize = 1;
/// Hides the window once the bubble has faded out.
const GONE_TIMER: usize = 2;
const FADE_MS: u32 = 160;
/// Space between the bubble's edge and its content, DIPs.
pub const PAD: f32 = 12.0;
/// How far the bubble slides in and out, DIPs.
const SLIDE: f32 = 8.0;

struct Shared {
    inner: RefCell<Inner>,
    /// Window events that arrived while `inner` was busy, with the window generation they are for.
    pending: RefCell<VecDeque<(u32, WindowEvent)>>,
}

struct Inner {
    compositor: Rc<Compositor>,
    painter: Rc<Painter>,
    shared: Weak<Shared>,
    config: PuffConfig,
    kinds: Vec<PuffKind>,
    position: PuffPosition,
    bar: Option<MainBar>,
    theme: Theme,
    bubble: Option<Bubble>,
    /// Counts windows, so events for one already closed are dropped.
    generation: u32,
}

/// The bubble's window, made on first use and kept, hidden, between pop-ups.
struct Bubble {
    window: Window,
    layer: Layer,
    surface: Surface,
    panel: Option<Panel>,
    /// The news on show; None while hidden or fading out.
    news: Option<PuffNews>,
    /// Size of the window, pixels, and the scale it was made for.
    size: (i32, i32),
    scale: f32,
    /// Whether the bubble sits at the top of the screen, so it slides from and to there.
    at_top: bool,
    /// Fading out: the window hides when `GONE_TIMER` fires.
    leaving: bool,
}

/// Puff's pop-up bubble and settings. Runs on the interface thread; cheap to clone.
#[derive(Clone)]
pub struct Puff {
    shared: Rc<Shared>,
}

impl Puff {
    pub fn new(compositor: Rc<Compositor>, painter: Rc<Painter>) -> Self {
        let config = PuffConfig::default();
        let shared = Rc::new_cyclic(|weak: &Weak<Shared>| Shared {
            inner: RefCell::new(Inner {
                compositor,
                painter,
                shared: weak.clone(),
                kinds: config.kinds(),
                position: config.position(),
                config,
                bar: None,
                theme: Theme::default(),
                bubble: None,
                generation: 0,
            }),
            pending: RefCell::new(VecDeque::new()),
        });
        Self { shared }
    }

    fn with<R>(&self, f: impl FnOnce(&mut Inner) -> R) -> R {
        let result = f(&mut self.shared.inner.borrow_mut());
        Shared::drain(&self.shared);
        result
    }

    /// Takes the `[puff]` settings, and the main Bar's edge for `position = "bar"`; closes a bubble on show.
    pub fn apply(&self, config: &Config, theme: Theme) {
        self.with(|inner| inner.apply(config, theme));
    }

    pub fn set_theme(&self, theme: Theme) {
        self.with(|inner| inner.set_theme(theme));
    }

    /// The Puff service, while anything pops up; nothing when `show` is empty.
    pub fn needs(&self) -> Vec<Need> {
        logic::needs(&self.shared.inner.borrow().config)
    }

    /// Whether news goes to the Blob first (`position = "blob"`).
    pub fn in_blob(&self) -> bool {
        self.shared.inner.borrow().position == PuffPosition::Blob
    }

    /// How long a pop-up stays, in milliseconds.
    pub fn stay_ms(&self) -> u32 {
        self.shared.inner.borrow().config.stay_ms()
    }

    /// Shows `news` in the bubble, or updates the one on show; `blob` falls back to the place `bar` uses.
    pub fn show(&self, news: &PuffNews) {
        self.with(|inner| inner.show(news));
    }

    /// Closes the bubble.
    pub fn close(&self) {
        self.with(Inner::close);
    }
}

impl Shared {
    fn window_event(shared: &Rc<Shared>, generation: u32, event: WindowEvent) {
        match shared.inner.try_borrow_mut() {
            Ok(mut inner) => inner.window_event(generation, event),
            Err(_) => {
                shared.pending.borrow_mut().push_back((generation, event));
                return;
            }
        }
        Shared::drain(shared);
    }

    fn drain(shared: &Rc<Shared>) {
        loop {
            let Some((generation, event)) = shared.pending.borrow_mut().pop_front() else { break };
            let Ok(mut inner) = shared.inner.try_borrow_mut() else { break };
            inner.window_event(generation, event);
        }
    }
}

impl Inner {
    fn apply(&mut self, config: &Config, theme: Theme) {
        let position = config.puff.position();
        let kinds = config.puff.kinds();
        let shown_kind = self.bubble.as_ref().and_then(|b| b.news.as_ref()).map(|news| news.kind);
        if kinds.is_empty() || position != self.position || shown_kind.is_some_and(|kind| !kinds.contains(&kind)) {
            self.close();
        }
        self.config = config.puff.clone();
        self.kinds = kinds;
        self.position = position;
        self.bar = logic::main_bar(config);
        self.set_theme(theme);
    }

    fn set_theme(&mut self, theme: Theme) {
        let motion_changed = theme.motion != self.theme.motion;
        self.theme = theme;
        let Some(bubble) = &mut self.bubble else { return };
        // The next pop-up can have exactly the previous one's dimensions, even after a theme change.
        bubble.panel = None;
        if bubble.news.is_none() {
            if motion_changed {
                // A bubble that faded out stays faded; without motion nothing would fade it back in.
                self.close();
            }
            return;
        }
        self.refresh(false);
    }

    fn close(&mut self) {
        self.bubble = None;
        self.generation += 1;
    }

    fn show(&mut self, news: &PuffNews) {
        if !self.kinds.contains(&news.kind) {
            return;
        }
        if self.bubble.is_none() {
            match self.create() {
                Ok(bubble) => self.bubble = Some(bubble),
                Err(error) => {
                    eprintln!("mochi: puff: {error}");
                    return;
                }
            }
        }
        if let Some(bubble) = &mut self.bubble {
            bubble.news = Some(news.clone());
        }
        self.refresh(true);
    }

    fn create(&self) -> mochi_windows::Result<Bubble> {
        let shared = self.shared.clone();
        let generation = self.generation;
        let handler = move |_, event| {
            if let Some(shared) = shared.upgrade() {
                Shared::window_event(&shared, generation, event);
            }
        };
        let spec = WindowSpec { title: "Mochi Puff", kind: WindowKind::Overlay, rect: Rect::new(0, 0, 1, 1) };
        let window = Window::create(&spec, handler)?;
        window.set_click_through();
        let layer = Layer::attach(&self.compositor, &window)?;
        let surface = self.painter.surface(1, 1)?;
        layer.add_surface(&surface, 0.0, 0.0)?;
        Ok(Bubble {
            window,
            layer,
            surface,
            panel: None,
            news: None,
            size: (0, 0),
            scale: 1.0,
            at_top: true,
            leaving: false,
        })
    }

    /// Lays out, places and paints the news on show; `arrived` brings the bubble in (if hidden) and restarts its
    /// stay. Logs what fails: a missing pop-up is no reason to stop.
    fn refresh(&mut self, arrived: bool) {
        if let Err(error) = self.try_refresh(arrived) {
            eprintln!("mochi: puff: {error}");
        }
    }

    fn try_refresh(&mut self, arrived: bool) -> mochi_windows::Result<()> {
        let Some(bubble) = &mut self.bubble else { return Ok(()) };
        let Some(news) = &bubble.news else { return Ok(()) };
        // The main screen comes first; without a screen there is nowhere to pop up.
        let Some(monitor) = monitors::all().into_iter().next() else { return Ok(()) };
        let theme = &self.theme;
        let s = monitor.scale();
        let laid = layout(&view::look(news), view::WIDTH, theme, self.painter.measurer());
        let mut size = (((laid.width + 2.0 * PAD) * s).ceil() as i32, ((laid.height + 2.0 * PAD) * s).ceil() as i32);
        let on_show = bubble.window.is_visible() && !bubble.leaving;
        if on_show && bubble.scale == s && news.level.is_some() {
            // Grow, never shrink, while on show, so the level does not jump about as its percent changes width.
            size.0 = size.0.max(bubble.size.0);
        }
        let rect = geometry::place(self.position, self.bar.as_ref(), monitor.work, s, size);
        bubble.at_top = geometry::sides(self.position, self.bar.as_ref()).1 == Side::Start;
        bubble.window.set_rect(rect)?;
        if bubble.panel.is_none() || bubble.size != size || bubble.scale != s {
            let _ = bubble.layer.clear_panels();
            let surface = theme.palette.surface;
            let fill = match theme.material {
                Material::Solid => Fill::Solid(surface.with_alpha(255)),
                Material::Glass | Material::Transparent => Fill::Glass(surface.with_alpha(215)),
            };
            let (w, h) = (size.0 as f32, size.1 as f32);
            bubble.panel = Some(bubble.layer.add_panel(0.0, 0.0, w, h, theme.radius * s, fill)?);
        }
        bubble.size = size;
        bubble.scale = s;
        let pixels = (size.0.max(1) as u32, size.1.max(1) as u32);
        if bubble.surface.size() != pixels {
            bubble.surface.resize(pixels.0, pixels.1)?;
        }
        let p = &theme.palette;
        let bounds = RectF::new(0.0, 0.0, size.0 as f32 / s, size.1 as f32 / s);
        // Centred in the bubble, which may be wider than its content.
        let dy = ((bounds.h - laid.height) / 2.0).round();
        let dx = ((bounds.w - laid.width) / 2.0).round();
        let mut ops: Vec<DrawOp> = laid.ops.into_iter().map(|op| op.offset(dx, dy)).collect();
        ops.push(DrawOp::Stroke { rect: bounds.inset(0.5), radius: theme.radius, colour: p.border, width: 1.0 });
        self.painter.draw(&bubble.surface, &ops, s)?;
        if !arrived {
            return Ok(());
        }
        let window = &bubble.window;
        if !on_show {
            window.kill_timer(GONE_TIMER);
            bubble.leaving = false;
            if theme.motion {
                let from = if bubble.at_top { -SLIDE } else { SLIDE };
                bubble.layer.reveal(from * s, theme.springs.open)?;
            }
            window.show();
        }
        // Bars and the Blob are always on top too, and may have come later.
        window.raise();
        window.set_timer(STAY_TIMER, self.config.stay_ms().max(1));
        Ok(())
    }

    /// Takes the bubble away: a short fade and slide with motion, at once without.
    fn hide(&mut self) {
        let Some(bubble) = &mut self.bubble else { return };
        bubble.window.kill_timer(STAY_TIMER);
        bubble.news = None;
        if !self.theme.motion {
            bubble.window.hide();
            return;
        }
        let to = if bubble.at_top { -SLIDE } else { SLIDE };
        match bubble.layer.conceal(to * bubble.scale, FADE_MS) {
            Ok(()) => {
                bubble.leaving = true;
                bubble.window.set_timer(GONE_TIMER, FADE_MS + 40);
            }
            Err(error) => {
                eprintln!("mochi: puff: {error}");
                bubble.window.hide();
            }
        }
    }

    fn window_event(&mut self, generation: u32, event: WindowEvent) {
        if generation != self.generation {
            return;
        }
        let Some(bubble) = &mut self.bubble else { return };
        match event {
            WindowEvent::Timer(STAY_TIMER) => self.hide(),
            WindowEvent::Timer(GONE_TIMER) if bubble.leaving => {
                bubble.window.kill_timer(GONE_TIMER);
                bubble.leaving = false;
                bubble.window.hide();
            }
            WindowEvent::DisplayChanged | WindowEvent::DpiChanged { .. } if bubble.news.is_some() => {
                self.refresh(false);
            }
            _ => {}
        }
    }
}

impl Drop for Bubble {
    fn drop(&mut self) {
        self.window.destroy();
    }
}
