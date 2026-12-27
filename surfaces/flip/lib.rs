//! Mochi Flip: the window switcher on Alt+Tab, with live previews, a filter typed while it shows, and close,
//! minimise and pin.
//!
//! `Flip` runs on the interface thread. The Flip service owns the keyboard hook and the window list and sends
//! `FlipNews`; Flip keeps the choice and the filter (`logic`), and draws (`view`). An Alt+Tab released within
//! `[flip] delay` switches without drawing anything; held longer, Flip shows and takes the keyboard, so letters
//! typed with Alt still held filter. The window is made when Flip is switched on and kept, hidden, between
//! Alt+Tabs, so showing it is quick; it goes when Flip is switched off. When the window cannot be made, the
//! Alt+Tab goes to Windows (`ServiceCommand::FlipHandOver`). Window events that arrive while Flip is busy are
//! queued and handled afterwards, as in Pop.

pub mod aloud;
pub mod geometry;
pub mod logic;
pub mod view;

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::{Rc, Weak};
use std::time::Instant;

use mochi_core::command::{Invocation, Outgoing};
use mochi_core::config::Config;
use mochi_core::events::{FlipNews, FlipSettings, Need, ServiceCommand};
use mochi_core::flip::Layout;
use mochi_core::geometry::Rect;
use mochi_glaze::Theme;
use mochi_ui::{DrawOp, RectF};
use mochi_windows::composition::{Compositor, Fill, Layer, Panel};
use mochi_windows::monitors::{self, Monitor};
use mochi_windows::paint::{Painter, Surface};
use mochi_windows::thumbnails::Previews;
use mochi_windows::tiles;
use mochi_windows::toplevel::{self, WindowId};
use mochi_windows::window::{MouseButton, Waker, Window, WindowEvent, WindowKind, WindowSpec};

use logic::{Button, Effect, State};
use view::{ButtonHit, Hover, TileHit};

/// Fires when an Alt+Tab has been held for `[flip] delay`.
const SHOW_TIMER: usize = 1;

struct Shared {
    inner: RefCell<Inner>,
    /// Window events that arrived while `inner` was busy, with the window generation they are for.
    pending: RefCell<VecDeque<(u32, WindowEvent)>>,
    out: RefCell<Vec<Outgoing>>,
    waker: Waker,
}

struct Inner {
    compositor: Rc<Compositor>,
    painter: Rc<Painter>,
    shared: Weak<Shared>,
    /// What the Flip service lists; None while Flip is off.
    settings: Option<FlipSettings>,
    layout: Layout,
    delay_ms: u32,
    theme: Theme,
    state: State,
    hover: Hover,
    /// An Alt+Tab (or `flip.open`) is under way.
    open: bool,
    /// Flip is on screen; false while an Alt+Tab is within its delay.
    shown: bool,
    /// When the Alt+Tab was pressed.
    at: Option<Instant>,
    /// The window that was in front when the Alt+Tab began, to give the keyboard back to.
    previous: Option<WindowId>,
    popup: Option<Popup>,
    /// Counts windows, so events for one already gone are dropped.
    generation: u32,
    /// Partial wheel notches from high-resolution mice and touchpads.
    wheel: i32,
}

/// Flip's window, made when Flip is switched on and kept, hidden, between Alt+Tabs.
struct Popup {
    window: Window,
    layer: Layer,
    surface: Surface,
    panel: Option<Panel>,
    previews: Previews,
    /// The screen Flip shows on.
    monitor: Option<Monitor>,
    tiles: Vec<TileHit>,
    buttons: Vec<ButtonHit>,
    /// Pixels, and the scale the panel was made for.
    size: (i32, i32),
    scale: f32,
}

/// The window switcher. Runs on the interface thread; cheap to clone.
#[derive(Clone)]
pub struct Flip {
    shared: Rc<Shared>,
}

impl Flip {
    pub fn new(compositor: Rc<Compositor>, painter: Rc<Painter>, waker: Waker) -> Self {
        let shared = Rc::new_cyclic(|weak: &Weak<Shared>| Shared {
            inner: RefCell::new(Inner {
                compositor,
                painter,
                shared: weak.clone(),
                settings: None,
                layout: Layout::default(),
                delay_ms: 0,
                theme: Theme::default(),
                state: State::default(),
                hover: Hover::default(),
                open: false,
                shown: false,
                at: None,
                previous: None,
                popup: None,
                generation: 0,
                wheel: 0,
            }),
            pending: RefCell::new(VecDeque::new()),
            out: RefCell::new(Vec::new()),
            waker,
        });
        Self { shared }
    }

    fn with<R>(&self, f: impl FnOnce(&mut Inner) -> R) -> R {
        let result = f(&mut self.shared.inner.borrow_mut());
        Shared::drain(&self.shared);
        result
    }

    /// Takes `[flip]` and the theme; makes the window when Flip is on, and drops it when Flip is off.
    pub fn apply(&self, config: &Config, theme: Theme) {
        self.with(|inner| inner.apply(config, theme));
    }

    pub fn set_theme(&self, theme: Theme) {
        self.with(|inner| inner.set_theme(theme));
    }

    /// `[Need::Flip(settings)]` while enabled, else empty.
    pub fn needs(&self) -> Vec<Need> {
        self.shared.inner.borrow().settings.iter().map(|settings| Need::Flip(*settings)).collect()
    }

    /// `flip.open` (open, staying open, or close when open) and `flip.close`; false for other names and while
    /// Flip is off.
    pub fn command(&self, invocation: &Invocation) -> bool {
        self.with(|inner| {
            if inner.settings.is_none() {
                return false;
            }
            match invocation.name.as_str() {
                "flip.open" if inner.open => inner.hide(true),
                "flip.open" => inner.emit(Outgoing::Request(ServiceCommand::FlipList)),
                "flip.close" => inner.hide(true),
                _ => return false,
            }
            true
        })
    }

    /// Alt+Tab and the windows from the Flip service.
    pub fn news(&self, news: FlipNews) {
        self.with(|inner| inner.news(news));
    }

    pub fn take_outgoing(&self) -> Vec<Outgoing> {
        std::mem::take(&mut *self.shared.out.borrow_mut())
    }

    /// Closes Flip and drops its window, as the shell exits.
    pub fn close(&self) {
        self.with(Inner::drop_window);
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
    fn emit(&self, item: Outgoing) {
        if let Some(shared) = self.shared.upgrade() {
            shared.out.borrow_mut().push(item);
            shared.waker.wake();
        }
    }

    fn apply(&mut self, config: &Config, theme: Theme) {
        let settings = config.flip.enabled.then(|| config.flip.settings());
        if self.open && settings != self.settings {
            // The controller will replace the service and release its icons. Don't leave them on show.
            self.hide(true);
        }
        self.settings = settings;
        self.layout = config.flip.layout();
        self.delay_ms = config.flip.delay_ms();
        if settings.is_none() {
            self.drop_window();
        } else if self.popup.is_none() {
            match self.create() {
                Ok(popup) => self.popup = Some(popup),
                // Tried again at the next Alt+Tab, which goes to Windows if this keeps failing.
                Err(error) => eprintln!("mochi: flip: {error}"),
            }
        }
        self.set_theme(theme);
    }

    fn set_theme(&mut self, theme: Theme) {
        self.theme = theme;
        if let Some(popup) = &mut self.popup {
            popup.panel = None;
        }
        self.refresh();
    }

    fn drop_window(&mut self) {
        self.hide(false);
        self.popup = None;
        self.generation += 1;
    }

    fn create(&self) -> mochi_windows::Result<Popup> {
        let shared = self.shared.clone();
        let generation = self.generation;
        let handler = move |_, event| {
            if let Some(shared) = shared.upgrade() {
                Shared::window_event(&shared, generation, event);
            }
        };
        let spec = WindowSpec { title: "Mochi Flip", kind: WindowKind::Popup, rect: Rect::new(0, 0, 1, 1) };
        let window = Window::create(&spec, handler)?;
        let layer = Layer::attach(&self.compositor, &window)?;
        let surface = self.painter.surface(1, 1)?;
        layer.add_surface(&surface, 0.0, 0.0)?;
        Ok(Popup {
            window,
            layer,
            surface,
            panel: None,
            previews: Previews::default(),
            monitor: None,
            tiles: Vec::new(),
            buttons: Vec::new(),
            size: (0, 0),
            scale: 0.0,
        })
    }

    fn news(&mut self, news: FlipNews) {
        if self.settings.is_none() {
            return;
        }
        match news {
            FlipNews::Open { windows, reverse, sticky, at } => {
                if self.popup.is_none() {
                    match self.create() {
                        Ok(popup) => self.popup = Some(popup),
                        Err(error) => {
                            eprintln!("mochi: flip: {error}; Windows' switcher takes Alt+Tab");
                            self.emit(Outgoing::Request(ServiceCommand::FlipHandOver));
                            return;
                        }
                    }
                }
                self.emit(Outgoing::Request(ServiceCommand::FlipAck));
                self.hide(false);
                let own = self.popup.as_ref().map(|popup| popup.window.id());
                self.previous = toplevel::foreground().filter(|w| Some(*w) != own);
                let front = self.previous.map(|w| toplevel::root_owner(w).raw());
                let in_front = windows.first().is_some_and(|w| Some(w.id) == front);
                self.state.open(windows, reverse, sticky, in_front);
                self.hover = Hover::default();
                self.wheel = 0;
                self.open = true;
                self.at = Some(at);
                if sticky || self.delay_ms == 0 {
                    self.show();
                } else if let Some(popup) = &self.popup {
                    popup.window.set_timer(SHOW_TIMER, self.delay_ms);
                }
            }
            FlipNews::Step { reverse } if self.open => {
                let effect = self.state.step(if reverse { -1 } else { 1 });
                self.effect(effect);
            }
            FlipNews::Commit if self.open && !self.state.sticky => {
                let effect = self.state.switch();
                self.effect(effect);
            }
            FlipNews::Cancel if self.open => self.hide(true),
            _ => {}
        }
    }

    /// Shows Flip on the screen under the pointer and takes the keyboard.
    fn show(&mut self) {
        if !self.open || self.shown {
            return;
        }
        let Some(popup) = &mut self.popup else { return };
        popup.window.kill_timer(SHOW_TIMER);
        popup.monitor = monitors::at_cursor()
            .or_else(|| self.previous.and_then(monitors::of_window))
            .or_else(|| monitors::all().into_iter().next());
        self.shown = true;
        self.refresh();
        let Some(popup) = &self.popup else { return };
        // Windows refuses focus unless Mochi had the last input, which the keyboard hook took.
        if !popup.window.activate() {
            toplevel::force_to_front(popup.window.id());
        }
        if let Some(at) = self.at.take() {
            println!("flip shown_ms={} delay_ms={}", at.elapsed().as_millis(), self.delay_ms);
        }
    }

    /// Hides Flip; `give_back` returns the keyboard to the window that had it, when Flip had taken it.
    fn hide(&mut self, give_back: bool) {
        if !self.open {
            return;
        }
        let shown = std::mem::take(&mut self.shown);
        self.open = false;
        self.at = None;
        self.hover = Hover::default();
        self.state = State { columns: self.state.columns, ..State::default() };
        if let Some(popup) = &mut self.popup {
            popup.window.kill_timer(SHOW_TIMER);
            popup.previews.clear();
            popup.window.release_capture();
            popup.window.hide();
        }
        if let Some(previous) = self.previous.take()
            && give_back
            && shown
        {
            toplevel::give_back(previous);
        }
    }

    /// Brings the window to the front and closes.
    fn switch(&mut self, id: isize) {
        // Before hiding: while Flip has the keyboard (or has just had a key), Windows lets Mochi pass it on.
        tiles::switch_to(WindowId::from_raw(id));
        self.previous = None;
        self.hide(false);
    }

    fn effect(&mut self, effect: Effect) {
        match effect {
            Effect::None => {}
            Effect::Redraw => self.refresh(),
            Effect::Switch(id) => self.switch(id),
            Effect::Close => self.hide(true),
            Effect::Run(action) => {
                self.emit(Outgoing::Action(action));
                self.refresh();
            }
        }
    }

    /// Lays out, places and paints Flip while on screen. Logs what fails: a missing switcher is no reason to stop.
    fn refresh(&mut self) {
        if let Err(error) = self.try_refresh() {
            eprintln!("mochi: flip: {error}");
        }
    }

    fn try_refresh(&mut self) -> mochi_windows::Result<()> {
        if !self.shown {
            return Ok(());
        }
        let Some(popup) = &mut self.popup else { return Ok(()) };
        let Some(monitor) = &popup.monitor else { return Ok(()) };
        let theme = &self.theme;
        let s = monitor.scale();
        let work = monitor.work;
        let room = geometry::room(work, s);
        let look = view::look(&self.state, self.layout, self.hover, room, theme, self.painter.measurer());
        self.state.columns = look.columns;
        let rect = geometry::place(work, s, look.width, look.height);
        if popup.window.rect() != rect {
            popup.window.set_rect(rect)?;
        }
        let size = (rect.width, rect.height);
        let (w, h) = (size.0 as f32, size.1 as f32);
        match &popup.panel {
            Some(panel) if popup.scale == s => {
                if popup.size != size {
                    panel.set_rect(0.0, 0.0, w, h)?;
                }
            }
            _ => {
                let _ = popup.layer.clear_panels();
                let fill = Fill::panel(theme, s);
                popup.panel = Some(popup.layer.add_panel(0.0, 0.0, w, h, theme.radius * s, fill)?);
            }
        }
        popup.size = size;
        popup.scale = s;
        let pixels = (size.0.max(1) as u32, size.1.max(1) as u32);
        if popup.surface.size() != pixels {
            popup.surface.resize(pixels.0, pixels.1)?;
        }
        let bounds = RectF::new(0.0, 0.0, w / s, h / s);
        let mut ops = DrawOp::wash(bounds, theme.radius, theme);
        ops.extend(look.ops);
        ops.extend(DrawOp::border(bounds, theme.radius, theme));
        popup.tiles = look.tiles;
        popup.buttons = look.buttons;
        self.painter.draw(&popup.surface, &ops, s)?;
        if self.layout.previews() {
            popup.previews.sync(&popup.window, &ops, s);
        }
        self.tell();
        Ok(())
    }

    fn tell(&self) {
        if let Some(popup) = &self.popup {
            popup.window.tell(|| aloud::scene(&self.state, &popup.tiles, popup.scale));
        }
    }

    /// A screen reader asks, or wants something done.
    fn heard(&mut self) {
        if let Some((id, act)) = self.popup.as_ref().and_then(|popup| popup.window.take_act()) {
            let effect = aloud::act(&mut self.state, id, &act);
            self.effect(effect);
        }
        self.tell();
    }

    /// What is under a point in the window, pixels.
    fn hover_at(&self, x: i32, y: i32) -> Hover {
        let Some(popup) = &self.popup else { return Hover::default() };
        let s = popup.scale.max(0.1);
        let (x, y) = (x as f32 / s, y as f32 / s);
        let window = popup.tiles.iter().find(|tile| tile.rect.contains(x, y)).map(|tile| tile.index);
        let button = popup.buttons.iter().find(|hit| hit.rect.contains(x, y));
        Hover { window: button.map(|hit| hit.index).or(window), button: button.map(|hit| hit.button) }
    }

    fn set_hover(&mut self, hover: Hover) {
        if hover != self.hover {
            self.hover = hover;
            self.refresh();
        }
    }

    /// Finds Flip's screen again after screens or their scales changed, and places Flip on it.
    fn replace(&mut self) {
        let Some(popup) = &mut self.popup else { return };
        let name = popup.monitor.as_ref().map(|monitor| monitor.name.clone());
        popup.monitor = monitors::all()
            .into_iter()
            .find(|m| Some(&m.name) == name.as_ref())
            .or_else(|| monitors::of_window(popup.window.id()));
        if popup.monitor.is_some() {
            self.refresh();
        } else {
            self.hide(false);
        }
    }

    fn window_event(&mut self, generation: u32, event: WindowEvent) {
        if generation != self.generation || !self.open {
            return;
        }
        if event == WindowEvent::Timer(SHOW_TIMER) {
            self.show();
            return;
        }
        if !self.shown {
            return;
        }
        if let Some(popup) = &self.popup {
            let (filter, scale) = (&mut self.state.filter, popup.scale.max(0.1));
            match popup.window.text_mouse(filter, &event, scale, (0.0, 0.0), self.painter.measurer()) {
                Some(true) => return self.refresh(),
                Some(false) => return,
                None => {}
            }
        }
        match event {
            WindowEvent::Activated(false) => self.hide(false),
            WindowEvent::Reader => self.heard(),
            WindowEvent::Char(ch) => {
                let effect = self.state.type_char(ch);
                self.effect(effect);
            }
            WindowEvent::Key { vk, modifiers } => {
                let effect = if let Some(ch) = logic::typed_with_alt(vk, modifiers) {
                    self.state.type_char(ch)
                } else if let Some(edit) = self.state.edit_key(vk, modifiers)
                    && let Some(popup) = &self.popup
                {
                    self.state.edit(edit, &popup.window)
                } else if let Some(key) = logic::key(vk, modifiers) {
                    self.state.key(key)
                } else {
                    return;
                };
                self.effect(effect);
            }
            WindowEvent::MouseMove { x, y } => {
                let hover = self.hover_at(x, y);
                self.set_hover(hover);
            }
            WindowEvent::MouseLeave => self.set_hover(Hover::default()),
            WindowEvent::Click { button, x, y } => {
                let Hover { window: Some(index), button: pressed } = self.hover_at(x, y) else { return };
                let effect = match (button, pressed) {
                    (MouseButton::Left, Some(pressed)) => self.state.press(pressed, Some(index)),
                    (MouseButton::Left, None) => self.state.click(index),
                    (MouseButton::Middle, _) => self.state.press(Button::Close, Some(index)),
                    (MouseButton::Right, _) => Effect::None,
                };
                // The buttons and tiles under the pointer may have moved.
                self.hover = Hover::default();
                self.effect(effect);
            }
            WindowEvent::Wheel { delta, .. } => {
                self.wheel -= delta;
                let notches = self.wheel / 120;
                self.wheel %= 120;
                if notches != 0 {
                    let effect = self.state.step(notches as isize);
                    self.effect(effect);
                }
            }
            WindowEvent::DpiChanged { .. } | WindowEvent::DisplayChanged | WindowEvent::SettingChanged => {
                self.replace();
            }
            _ => {}
        }
    }
}

impl Drop for Popup {
    fn drop(&mut self) {
        // Previews go before the window they are drawn in.
        self.previews.clear();
        self.window.destroy();
    }
}
