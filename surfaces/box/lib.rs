//! Mochi Box: the start menu, opened with the Win key. Pinned apps in groups and folders, every app, the files opened
//! last, the account and power.
//!
//! `BoxMenu` runs on the interface thread. The Box service reads and keeps what is shown and tells it in `BoxNews`;
//! changes to the pins show at once and go to the service as `ServiceCommand::BoxEdit`. Typing opens Pop with what
//! was typed: Box stays until Pop has the keyboard, so no key is lost between them. The window is made on the first
//! open and kept, hidden, between opens. Window events that arrive while Box is busy are queued and handled
//! afterwards, as in Pop.

pub mod aloud;
pub mod geometry;
pub mod layout;
pub mod logic;
pub mod view;

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::{Rc, Weak};

use mochi_core::command::{Action, Invocation, Outgoing};
use mochi_core::config::{BoxPosition, Config};
use mochi_core::events::{BoxNews, BoxSettings, Need, ServiceCommand};
use mochi_core::geometry::Rect;
use mochi_glaze::Theme;
use mochi_ui::{DrawOp, RectF, edit};
use mochi_windows::composition::{Compositor, Fill, Layer, Panel};
use mochi_windows::monitors::{self, Monitor};
use mochi_windows::paint::{Painter, Surface};
use mochi_windows::toplevel::{self, WindowId};
use mochi_windows::window::{MouseButton, Waker, Window, WindowEvent, WindowKind, WindowSpec};

use logic::{Effect, State};
use view::Look;

/// How far the window slides as it opens, DIPs.
const SLIDE: f32 = 8.0;
const VK_RETURN: u16 = 0x0D;
const VK_SPACE: u16 = 0x20;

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
    /// What the Box service does; None while Box is off.
    settings: Option<BoxSettings>,
    position: BoxPosition,
    /// DIPs, from `[box] width` and `height`.
    size: (f32, f32),
    theme: Theme,
    state: State,
    open: bool,
    /// The window that had focus before Box took it.
    previous: Option<WindowId>,
    /// Partial wheel notches from high-resolution mice and touchpads.
    wheel: i32,
    popup: Option<Popup>,
    /// Counts windows, so events for one already gone are dropped.
    generation: u32,
}

/// Box's window, made on the first open and kept, hidden, between opens.
struct Popup {
    window: Window,
    layer: Layer,
    surface: Surface,
    panel: Option<Panel>,
    monitor: Monitor,
    look: Option<Look>,
    /// Pixels, and the scale the panel was made for.
    size: (i32, i32),
    scale: f32,
}

/// The start menu. Runs on the interface thread; cheap to clone.
#[derive(Clone)]
pub struct BoxMenu {
    shared: Rc<Shared>,
}

impl BoxMenu {
    pub fn new(compositor: Rc<Compositor>, painter: Rc<Painter>, waker: Waker) -> Self {
        let shared = Rc::new_cyclic(|weak: &Weak<Shared>| Shared {
            inner: RefCell::new(Inner {
                compositor,
                painter,
                shared: weak.clone(),
                settings: None,
                position: BoxPosition::default(),
                size: (0.0, 0.0),
                theme: Theme::default(),
                state: State::default(),
                open: false,
                previous: None,
                wheel: 0,
                popup: None,
                generation: 0,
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

    /// Takes `[box]`, whether Pop is there to type into, and the theme; drops the window when Box is switched off.
    pub fn apply(&self, config: &Config, theme: Theme) {
        self.with(|inner| inner.apply(config, theme));
    }

    pub fn set_theme(&self, theme: Theme) {
        self.with(|inner| inner.set_theme(theme));
    }

    /// `[Need::Box(…)]` while enabled, else empty.
    pub fn needs(&self) -> Vec<Need> {
        self.shared.inner.borrow().settings.map(Need::Box).into_iter().collect()
    }

    /// `box.open` (or close when open) and `box.close`; false for other names and while Box is off.
    pub fn command(&self, invocation: &Invocation) -> bool {
        self.with(|inner| {
            if inner.settings.is_none() {
                return false;
            }
            match invocation.name.as_str() {
                "box.open" if !inner.open => inner.show(),
                "box.open" | "box.close" => inner.hide(true),
                _ => return false,
            }
            true
        })
    }

    pub fn news(&self, news: BoxNews) {
        self.with(|inner| {
            if inner.state.news(news) {
                inner.refresh();
            }
        });
    }

    /// The window that had the keyboard before Box, while Box is open.
    pub fn previous(&self) -> Option<WindowId> {
        let inner = self.shared.inner.borrow();
        inner.previous.filter(|_| inner.open)
    }

    /// Sets the window that gets the keyboard back from an open Box, when Box took it from another of Mochi's
    /// windows that has closed since.
    pub fn returns_to(&self, window: WindowId) {
        self.with(|inner| {
            if inner.open {
                inner.previous = Some(window);
            }
        });
    }

    pub fn take_outgoing(&self) -> Vec<Outgoing> {
        std::mem::take(&mut *self.shared.out.borrow_mut())
    }

    /// Closes Box and drops its window, as the shell exits.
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
        let settings = config.start.enabled.then(|| config.start.settings());
        if settings != self.settings {
            // Another service takes over; this one's icons go with it.
            self.hide(true);
            self.state.forget_service();
        }
        self.settings = settings;
        if settings.is_none() {
            self.drop_window();
        }
        self.state.pop = config.pop.enabled;
        self.state.recent_column = config.start.recent;
        self.position = config.start.position();
        self.size = (*config.start.width.get_ref(), *config.start.height.get_ref());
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

    /// Opens on the screen under the pointer.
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
                    eprintln!("mochi: box: {error}; opening Windows' Start");
                    self.emit(Outgoing::Request(ServiceCommand::BoxHandOver));
                    return;
                }
            },
        }
        self.previous = previous;
        self.state.open();
        self.wheel = 0;
        self.open = true;
        self.emit(Outgoing::Request(ServiceCommand::BoxOpened));
        self.refresh();
        let Some(popup) = &self.popup else { return };
        if self.theme.motion {
            let _ = popup.layer.reveal(SLIDE * popup.monitor.scale(), self.theme.springs.open);
        }
        // Windows refuses focus unless Mochi had the last input, which the keyboard hook has taken.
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
        let spec = WindowSpec { title: "Mochi Box", kind: WindowKind::Popup, rect: Rect::new(0, 0, 1, 1) };
        let window = Window::create(&spec, handler)?;
        let layer = Layer::attach(&self.compositor, &window)?;
        let surface = self.painter.surface(1, 1)?;
        layer.add_surface(&surface, 0.0, 0.0)?;
        Ok(Popup { window, layer, surface, panel: None, monitor, look: None, size: (0, 0), scale: 0.0 })
    }

    /// Hides Box; `give_back` returns focus to the window that had it.
    fn hide(&mut self, give_back: bool) {
        if !self.open {
            return;
        }
        self.open = false;
        self.state.close();
        if let Some(previous) = self.previous.take()
            && give_back
        {
            toplevel::give_back(previous);
        }
        if let Some(popup) = &self.popup {
            popup.window.release_capture();
            popup.window.hide();
        }
    }

    /// Another window is taking the keyboard. Hiding right here, in the middle of the switch, would have Windows
    /// activate some third window for a moment, and a key typed then (into Pop) would be lost: hide once woken.
    fn leave(&mut self) {
        self.open = false;
        self.previous = None;
        self.state.close();
        if let Some(popup) = &self.popup {
            popup.window.release_capture();
            popup.window.waker().wake();
        }
    }

    fn effect(&mut self, effect: Effect) {
        match effect {
            Effect::None => {}
            Effect::Redraw => self.refresh(),
            Effect::Edit(edit) => {
                self.emit(Outgoing::Request(ServiceCommand::BoxEdit(edit)));
                self.refresh();
            }
            Effect::Run(action) => {
                self.hide(false);
                self.emit(Outgoing::Action(action));
            }
            // Pop takes the keyboard, and losing it closes Box.
            Effect::Type(text) => {
                self.emit(Outgoing::Action(Action::Command(Invocation::with_arg("pop.open", text))));
            }
            Effect::Close => self.hide(true),
        }
    }

    /// Lays out, places and paints Box while open. Logs what fails: a missing menu is no reason to stop.
    fn refresh(&mut self) {
        if let Err(error) = self.try_refresh() {
            eprintln!("mochi: box: {error}");
        }
    }

    fn try_refresh(&mut self) -> mochi_windows::Result<()> {
        if !self.open {
            return Ok(());
        }
        let Some(popup) = &mut self.popup else { return Ok(()) };
        let theme = &self.theme;
        let s = popup.monitor.scale();
        let work = popup.monitor.work;
        let wanted = geometry::size(work, s, self.size);
        let mut look = view::look(&self.state, wanted, theme, self.painter.measurer());
        if self.state.shown_page(&look.layout) {
            look = view::look(&self.state, wanted, theme, self.painter.measurer());
        }
        let rect = geometry::place(work, s, self.position, wanted);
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
                popup.panel = Some(popup.layer.add_panel(0.0, 0.0, w, h, theme.radius * s, Fill::panel(theme, s))?);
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
        ops.append(&mut look.ops);
        ops.extend(DrawOp::border(bounds, theme.radius, theme));
        self.painter.draw(&popup.surface, &ops, s)?;

        let mut wanted = view::targets(&self.state, &look.layout);
        popup.look = Some(look);
        wanted.retain(|target| !self.state.icons.contains_key(target));
        if !wanted.is_empty() {
            self.state.icons.extend(wanted.iter().map(|target| (target.clone(), None)));
            self.emit(Outgoing::Request(ServiceCommand::BoxIcons(wanted)));
        }
        self.tell();
        Ok(())
    }

    fn tell(&self) {
        if let Some(popup) = &self.popup
            && let Some(look) = &popup.look
        {
            popup.window.tell(|| aloud::scene(&self.state, look, popup.monitor.scale()));
        }
    }

    /// A screen reader asks, or wants something done.
    fn heard(&mut self) {
        let Some(popup) = &self.popup else { return };
        if let Some((id, act)) = popup.window.take_act()
            && let Some(look) = &popup.look
        {
            let effect = aloud::act(&mut self.state, look, id, &act);
            self.effect(effect);
        }
        if self.open {
            self.tell();
        }
    }

    /// Finds Box's screen again after screens or their scales changed, and places Box on it.
    fn replace(&mut self) {
        let Some(popup) = &mut self.popup else { return };
        let found = monitors::all()
            .into_iter()
            .find(|m| m.name == popup.monitor.name)
            .or_else(|| monitors::of_window(popup.window.id()));
        match found {
            Some(monitor) => {
                popup.monitor = monitor;
                self.refresh();
            }
            None => self.hide(false),
        }
    }

    fn window_event(&mut self, generation: u32, event: WindowEvent) {
        if generation != self.generation {
            return;
        }
        if !self.open {
            // Left behind by `leave`.
            if event == WindowEvent::Wake
                && let Some(popup) = &self.popup
            {
                popup.window.hide();
            }
            return;
        }
        if event == WindowEvent::Reader {
            return self.heard();
        }
        // The look is put back below; drawing makes a new one.
        let Some((window, scale, look)) =
            self.popup.as_mut().and_then(|p| Some((p.window, p.monitor.scale(), p.look.take()?)))
        else {
            return;
        };
        let effect = self.answer(window, scale, &look, event);
        if let Some(popup) = &mut self.popup {
            popup.look.get_or_insert(look);
        }
        self.effect(effect);
    }

    fn answer(&mut self, window: Window, scale: f32, look: &Look, event: WindowEvent) -> Effect {
        let layout = &look.layout;
        let dips = |x: i32, y: i32| (x as f32 / scale, y as f32 / scale);
        let entry = |x: f32, y: f32| {
            let rows = look.menu.iter().flat_map(|menu| &menu.rows);
            rows.into_iter().find(|(_, rect)| rect.contains(x, y)).map(|(index, _)| *index)
        };
        let state = &mut self.state;
        if let Some(naming) = &mut state.naming
            && let Some(changed) =
                window.text_mouse(&mut naming.text, &event, scale, (0.0, 0.0), self.painter.measurer())
        {
            return if changed { Effect::Redraw } else { Effect::None };
        }
        if state.naming.is_none() && matches!(event, WindowEvent::MouseMove { .. }) {
            window.set_text_cursor(false);
        }
        match event {
            WindowEvent::Activated(false) => {
                self.leave();
                Effect::None
            }
            WindowEvent::Char(ch) => state.type_char(ch, layout),
            WindowEvent::Key { vk, modifiers } => {
                if vk == VK_RETURN
                    && let Some(effect) = state.enter()
                {
                    return effect;
                }
                if state.naming.is_some()
                    && let Some(edit) = edit::key(vk, modifiers)
                {
                    return state.edit_name(edit, &window);
                }
                // In a name, and once a search has begun, Space is a character.
                if vk == VK_SPACE && (state.naming.is_some() || state.is_typing()) {
                    return Effect::None;
                }
                match logic::key(vk, modifiers) {
                    Some(key) => {
                        window.release_capture();
                        state.key(key, layout)
                    }
                    None => Effect::None,
                }
            }
            WindowEvent::MouseDown { button: MouseButton::Left, x, y, .. } => {
                let (x, y) = dips(x, y);
                state.press(layout.hit(x, y), x, y);
                Effect::None
            }
            WindowEvent::MouseMove { x, y } => {
                let (x, y) = dips(x, y);
                if let Some(menu) = &mut state.menu {
                    return match entry(x, y) {
                        Some(index) if index != menu.selected => {
                            menu.selected = index;
                            Effect::Redraw
                        }
                        _ => Effect::None,
                    };
                }
                let was = state.drag.is_some();
                let effect = state.moved(x, y, layout);
                if !was && state.drag.is_some() {
                    window.capture();
                }
                effect
            }
            WindowEvent::MouseLeave if state.drag.is_none() && state.hover.take().is_some() => Effect::Redraw,
            WindowEvent::CaptureLost => state.cancel_drag(),
            WindowEvent::Click { button, x, y } => {
                let (x, y) = dips(x, y);
                if button == MouseButton::Left
                    && let Some(effect) = state.release()
                {
                    window.release_capture();
                    return effect;
                }
                if state.menu.is_some() {
                    return match entry(x, y) {
                        Some(index) => state.choose(index),
                        None => {
                            state.menu = None;
                            Effect::Redraw
                        }
                    };
                }
                let Some(id) = layout.hit(x, y) else { return Effect::None };
                state.naming = None;
                match button {
                    MouseButton::Left => state.activate(id, layout),
                    MouseButton::Right => state.open_menu(id, (x, y)),
                    MouseButton::Middle => Effect::None,
                }
            }
            WindowEvent::Wheel { delta, .. } => {
                self.wheel -= delta;
                let notches = self.wheel / 120;
                self.wheel %= 120;
                if notches == 0 { Effect::None } else { state.wheel(notches, layout) }
            }
            WindowEvent::DpiChanged { .. } | WindowEvent::DisplayChanged | WindowEvent::SettingChanged => {
                self.replace();
                Effect::None
            }
            _ => Effect::None,
        }
    }
}

impl Drop for Popup {
    fn drop(&mut self) {
        self.window.destroy();
    }
}
