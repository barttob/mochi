//! Mochi Spread: every window at once as live previews, with the virtual desktops along one edge and a filter.
//!
//! `Spread` runs on the interface thread. `spread.open` asks the Spread service for the windows
//! (`ServiceCommand::SpreadList`); its answer opens Spread over the work area of the screen under the pointer, and
//! later answers (after a window moved to another desktop) refresh it. Enter with nothing found hands the text to
//! Pop. The window is made on the first open and kept, hidden, between opens, its picture given back meanwhile.
//! Window events that arrive while Spread is busy are queued and handled afterwards, as in Flip.

pub mod aloud;
pub mod logic;
pub mod view;

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::{Rc, Weak};

use mochi_core::command::{Action, Invocation, Outgoing};
use mochi_core::config::{Config, Edge};
use mochi_core::events::{Need, ServiceCommand, SpreadNews, SpreadSettings};
use mochi_core::geometry::Rect;
use mochi_flip::logic::Button;
use mochi_flip::view::Hover;
use mochi_glaze::Theme;
use mochi_windows::composition::{Compositor, Fill, Layer};
use mochi_windows::monitors::{self, Monitor};
use mochi_windows::paint::{Painter, Surface};
use mochi_windows::thumbnails::Previews;
use mochi_windows::tiles;
use mochi_windows::toplevel::{self, WindowId};
use mochi_windows::window::{MouseButton, Waker, Window, WindowEvent, WindowKind, WindowSpec};

use logic::{Effect, State};
use view::{Look, Pointed};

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
    /// What the Spread service does; None while Spread is off.
    settings: Option<SpreadSettings>,
    edge: Edge,
    theme: Theme,
    state: State,
    pointed: Pointed,
    /// Asked for the windows, and opens when they come.
    opening: bool,
    open: bool,
    /// The window that had focus before Spread took it.
    previous: Option<WindowId>,
    /// The window that had focus before the Pop or Box that Spread is about to take over from.
    returns_to: Option<WindowId>,
    popup: Option<Popup>,
    /// Counts windows, so events for one already gone are dropped.
    generation: u32,
    /// Partial wheel notches from high-resolution mice and touchpads.
    wheel: i32,
}

struct Popup {
    window: Window,
    layer: Layer,
    surface: Surface,
    previews: Previews,
    monitor: Monitor,
    look: Look,
    /// The panel's size, pixels; None when it must be made anew.
    panel: Option<(i32, i32)>,
}

/// The window overview. Runs on the interface thread; cheap to clone.
#[derive(Clone)]
pub struct Spread {
    shared: Rc<Shared>,
}

impl Spread {
    pub fn new(compositor: Rc<Compositor>, painter: Rc<Painter>, waker: Waker) -> Self {
        let shared = Rc::new_cyclic(|weak: &Weak<Shared>| Shared {
            inner: RefCell::new(Inner {
                compositor,
                painter,
                shared: weak.clone(),
                settings: None,
                edge: Edge::Top,
                theme: Theme::default(),
                state: State::default(),
                pointed: Pointed::default(),
                opening: false,
                open: false,
                previous: None,
                returns_to: None,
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

    /// Takes `[spread]` and the theme; drops the window when Spread is switched off.
    pub fn apply(&self, config: &Config, theme: Theme) {
        self.with(|inner| inner.apply(config, theme));
    }

    pub fn set_theme(&self, theme: Theme) {
        self.with(|inner| inner.set_theme(theme));
    }

    /// `[Need::Spread(…)]` while enabled, else empty.
    pub fn needs(&self) -> Vec<Need> {
        self.shared.inner.borrow().settings.map(Need::Spread).into_iter().collect()
    }

    /// `spread.open` (or close when open) and `spread.close`; false for other names and while Spread is off.
    pub fn command(&self, invocation: &Invocation) -> bool {
        self.with(|inner| {
            if inner.settings.is_none() {
                return false;
            }
            match invocation.name.as_str() {
                "spread.open" if !inner.open => {
                    inner.opening = true;
                    inner.emit(Outgoing::Request(ServiceCommand::SpreadList));
                }
                "spread.open" | "spread.close" => inner.hide(true),
                _ => return false,
            }
            true
        })
    }

    /// The windows and desktops from the service.
    pub fn news(&self, news: SpreadNews) {
        self.with(|inner| inner.news(news));
    }

    /// Gives the keyboard back to `window` when Spread closes: Spread is opening over Pop or Box, which are about
    /// to hide.
    pub fn returns_to(&self, window: WindowId) {
        self.shared.inner.borrow_mut().returns_to = Some(window);
    }

    /// The window that had the keyboard before Spread, while Spread is open.
    pub fn previous(&self) -> Option<WindowId> {
        let inner = self.shared.inner.borrow();
        inner.previous.filter(|_| inner.open)
    }

    pub fn take_outgoing(&self) -> Vec<Outgoing> {
        std::mem::take(&mut *self.shared.out.borrow_mut())
    }

    /// Closes Spread and drops its window, as the shell exits.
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
        let settings = config.spread.enabled.then(|| config.spread.settings());
        if settings != self.settings {
            // Another service takes over; this one's icons go with it.
            self.hide(true);
        }
        self.settings = settings;
        if settings.is_none() {
            self.drop_window();
        }
        self.edge = config.spread.edge;
        self.state.can_move = config.spread.move_windows;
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

    fn news(&mut self, news: SpreadNews) {
        if self.open {
            self.state.take(news, false);
            self.refresh();
        } else if std::mem::take(&mut self.opening) && self.settings.is_some() {
            self.state.take(news, true);
            self.show();
        }
    }

    /// Opens over the work area of the screen under the pointer.
    fn show(&mut self) {
        let own = self.popup.as_ref().map(|popup| popup.window.id());
        let previous = toplevel::foreground().filter(|w| Some(*w) != own);
        let monitor = monitors::at_cursor()
            .or_else(|| previous.and_then(monitors::of_window))
            .or_else(|| monitors::all().into_iter().next());
        // Without a screen there is nowhere to show.
        let Some(monitor) = monitor else { return };
        match &mut self.popup {
            Some(popup) => popup.monitor = monitor,
            None => match self.create(monitor) {
                Ok(popup) => self.popup = Some(popup),
                Err(error) => {
                    eprintln!("mochi: spread: {error}");
                    return;
                }
            },
        }
        self.previous = self.returns_to.take().or(previous);
        self.pointed = Pointed::default();
        self.wheel = 0;
        self.open = true;
        self.refresh();
        let Some(popup) = &self.popup else { return };
        // Windows refuses focus unless Mochi had the last input, which the keyboard hook may have taken.
        if !popup.window.activate() {
            toplevel::force_to_front(popup.window.id());
        }
    }

    fn create(&self, monitor: Monitor) -> mochi_windows::Result<Popup> {
        let shared = self.shared.clone();
        let generation = self.generation;
        let handler = move |_, event| {
            if let Some(shared) = shared.upgrade() {
                Shared::window_event(&shared, generation, event);
            }
        };
        let spec = WindowSpec { title: "Mochi Spread", kind: WindowKind::Popup, rect: Rect::new(0, 0, 1, 1) };
        let window = Window::create(&spec, handler)?;
        let layer = Layer::attach(&self.compositor, &window)?;
        let surface = self.painter.surface(1, 1)?;
        layer.add_surface(&surface, 0.0, 0.0)?;
        let (previews, look) = (Previews::default(), Look::default());
        Ok(Popup { window, layer, surface, previews, monitor, look, panel: None })
    }

    /// Hides Spread; `give_back` returns focus to the window that had it.
    fn hide(&mut self, give_back: bool) {
        self.opening = false;
        self.returns_to = None;
        if !self.open {
            return;
        }
        if let Some(previous) = self.previous.take()
            && give_back
        {
            toplevel::give_back(previous);
        }
        self.leave();
        if let Some(popup) = &self.popup {
            popup.window.hide();
        }
    }

    /// Stops being open. The window itself hides once woken: hiding it while Windows is taking the keyboard from it
    /// would have some third window activated for a moment, and a key typed then would be lost.
    fn leave(&mut self) {
        self.open = false;
        self.previous = None;
        self.state = State { can_move: self.state.can_move, ..State::default() };
        if let Some(popup) = &mut self.popup {
            popup.window.release_capture();
            popup.window.waker().wake();
        }
    }

    /// After hiding: gives back what a picture the size of a screen takes.
    fn rest(&mut self) {
        let Some(popup) = &mut self.popup else { return };
        popup.window.hide();
        popup.previews.clear();
        popup.look = Look::default();
        if popup.surface.size() != (1, 1)
            && let Err(error) = popup.surface.resize(1, 1)
        {
            eprintln!("mochi: spread: {error}");
        }
    }

    fn effect(&mut self, effect: Effect) {
        match effect {
            Effect::None => {}
            Effect::Redraw => self.refresh(),
            Effect::Close => self.hide(true),
            Effect::Switch(id) => {
                // Before hiding: while Spread has the keyboard, Windows lets Mochi pass it on.
                tiles::switch_to(WindowId::from_raw(id));
                self.hide(false);
            }
            Effect::Leave(action) => {
                let to_pop = matches!(&action, Action::Command(invocation) if invocation.name == "pop.open");
                self.emit(Outgoing::Action(action));
                // Pop takes the keyboard from Spread, which closes it; anything else happens behind it.
                if !to_pop {
                    self.hide(true);
                }
            }
            Effect::Run(action) => {
                self.emit(Outgoing::Action(action));
                self.refresh();
            }
            Effect::NewDesktop => {
                self.emit(Outgoing::Action(Action::command("desktops.new")));
                // Windows shows the new desktop, and Spread closes with the one it was opened on.
                self.hide(false);
            }
            Effect::Move { window, desktop } => {
                self.emit(Outgoing::Request(ServiceCommand::SpreadMove { window, desktop }));
                self.refresh();
            }
        }
    }

    /// Lays out, places and paints Spread while open. Logs what fails: a missing overview is no reason to stop.
    fn refresh(&mut self) {
        if let Err(error) = self.try_refresh() {
            eprintln!("mochi: spread: {error}");
        }
    }

    fn try_refresh(&mut self) -> mochi_windows::Result<()> {
        if !self.open {
            return Ok(());
        }
        let Some(popup) = &mut self.popup else { return Ok(()) };
        let s = popup.monitor.scale();
        let work = popup.monitor.work;
        let size = (work.width as f32 / s, work.height as f32 / s);
        let look = view::look(&self.state, self.edge, self.pointed, size, &self.theme, self.painter.measurer());
        self.state.flip.columns = look.columns;
        if popup.window.rect() != work {
            popup.window.set_rect(work)?;
        }
        if popup.panel != Some((work.width, work.height)) {
            let _ = popup.layer.clear_panels();
            let fill = Fill::Solid(view::backdrop(&self.theme));
            popup.layer.add_panel(0.0, 0.0, work.width as f32, work.height as f32, 0.0, fill)?;
            popup.panel = Some((work.width, work.height));
        }
        let pixels = (work.width.max(1) as u32, work.height.max(1) as u32);
        if popup.surface.size() != pixels {
            popup.surface.resize(pixels.0, pixels.1)?;
        }
        self.painter.draw(&popup.surface, &look.ops, s)?;
        popup.previews.sync(&popup.window, &look.ops, s);
        popup.look = look;
        self.tell();
        Ok(())
    }

    fn tell(&self) {
        if let Some(popup) = &self.popup {
            popup.window.tell(|| aloud::scene(&self.state, &popup.look, popup.monitor.scale()));
        }
    }

    /// A screen reader asks, or wants something done.
    fn heard(&mut self) {
        let Some(popup) = &self.popup else { return };
        if let Some((id, act)) = popup.window.take_act() {
            let effect = aloud::act(&mut self.state, &popup.look, id, &act);
            self.effect(effect);
        }
        if self.open {
            self.tell();
        }
    }

    /// The point in DIPs, and what is under it.
    fn under(&self, x: i32, y: i32) -> (f32, f32, Pointed) {
        let Some(popup) = &self.popup else { return (0.0, 0.0, Pointed::default()) };
        let s = popup.monitor.scale();
        let (x, y) = (x as f32 / s, y as f32 / s);
        let look = &popup.look;
        let spot = look.spots.iter().find(|hit| hit.rect.contains(x, y)).map(|hit| hit.spot);
        let button = look.buttons.iter().find(|hit| hit.rect.contains(x, y));
        let tile = look.tiles.iter().find(|tile| tile.rect.contains(x, y)).map(|tile| tile.index);
        let window = Hover { window: button.map(|hit| hit.index).or(tile), button: button.map(|hit| hit.button) };
        (x, y, Pointed { window, spot })
    }

    fn point(&mut self, pointed: Pointed) {
        if pointed != self.pointed {
            self.pointed = pointed;
            self.refresh();
        }
    }

    fn window_event(&mut self, generation: u32, event: WindowEvent) {
        if generation != self.generation {
            return;
        }
        if !self.open {
            if event == WindowEvent::Wake {
                self.rest();
            }
            return;
        }
        if let Some(popup) = &self.popup {
            let (filter, scale) = (&mut self.state.flip.filter, popup.monitor.scale());
            match popup.window.text_mouse(filter, &event, scale, (0.0, 0.0), self.painter.measurer()) {
                Some(true) => return self.refresh(),
                Some(false) => return,
                None => {}
            }
        }
        match event {
            WindowEvent::Activated(false) => self.leave(),
            WindowEvent::Reader => self.heard(),
            WindowEvent::Char(ch) => {
                let effect = self.state.type_char(ch);
                self.effect(effect);
            }
            WindowEvent::Key { vk, modifiers } => {
                let effect = match (self.state.edit_key(vk, modifiers), &self.popup) {
                    (Some(edit), Some(popup)) => self.state.edit(edit, &popup.window),
                    _ => self.state.key(vk, modifiers),
                };
                self.effect(effect);
            }
            WindowEvent::MouseDown { button: MouseButton::Left, x, y, .. } => {
                let (x, y, pointed) = self.under(x, y);
                self.state.press(pointed.window.window.filter(|_| pointed.window.button.is_none()), x, y);
            }
            WindowEvent::MouseMove { x, y } => {
                let (x, y, pointed) = self.under(x, y);
                let (was, over) = (self.state.drag.is_some(), self.state.drag.as_ref().and_then(|drag| drag.over));
                if !self.state.moved(x, y, pointed.spot) {
                    self.point(pointed);
                    return;
                }
                if !was && let Some(popup) = &self.popup {
                    popup.window.capture();
                }
                if !was || over != self.state.drag.as_ref().and_then(|drag| drag.over) {
                    self.refresh();
                }
            }
            WindowEvent::MouseLeave if self.state.drag.is_none() => self.point(Pointed::default()),
            WindowEvent::CaptureLost => {
                let effect = self.state.cancel_drag();
                self.effect(effect);
            }
            WindowEvent::Click { button, x, y } => {
                if button == MouseButton::Left
                    && let Some(effect) = self.state.release()
                {
                    if let Some(popup) = &self.popup {
                        popup.window.release_capture();
                    }
                    self.effect(effect);
                    return;
                }
                let (_, _, pointed) = self.under(x, y);
                let effect = match (button, pointed.window, pointed.spot) {
                    (MouseButton::Left, _, Some(spot)) => self.state.click_spot(spot),
                    (MouseButton::Left, Hover { window: Some(index), button: Some(button) }, _) => {
                        self.state.button(button, index)
                    }
                    (MouseButton::Left, Hover { window: Some(index), .. }, _) => self.state.click_window(index),
                    (MouseButton::Middle, Hover { window: Some(index), .. }, _) => {
                        self.state.button(Button::Close, index)
                    }
                    // Beside everything: back to where the user was.
                    (MouseButton::Left, ..) => Effect::Close,
                    _ => Effect::None,
                };
                // What is under the pointer may have moved.
                self.pointed = Pointed::default();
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

    /// Finds Spread's screen again after screens or their scales changed.
    fn replace(&mut self) {
        let Some(popup) = &mut self.popup else { return };
        match monitors::all().into_iter().find(|m| m.name == popup.monitor.name) {
            Some(monitor) => {
                popup.monitor = monitor;
                self.refresh();
            }
            None => self.hide(false),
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
