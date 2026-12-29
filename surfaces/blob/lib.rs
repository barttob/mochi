//! Mochi Blob: one shape in a Bar's gap that rests, shows what is running, peeks at what just happened, and opens
//! into tabs of Bits.
//!
//! Like the Bar's `Host`, `Blob` runs on the interface thread, takes events and commands through its methods, and
//! hands what users ask for to the app as `Outgoing` items; its window handler never calls back into the app. The
//! Blob is placed by the app from the `Slot` a Bar keeps for it, and has no window while it has no slot.
//!
//! While a Bit in it takes drops (Pocket), the Blob's window is a drop target: dragging something over it opens
//! that Bit's tab, and a drop goes to the app as `Outgoing::Dropped`. Buttons laid out with a `Drag` can be dragged
//! out; the drag runs only once nothing here is borrowed, since it runs a message loop until the drop.
//!
//! Items (`Node::Item`) in a look answer through their Bit's `item_click`; an item look it asks for
//! (`Response::OpenItem`) takes the place of the open tab's content until Escape or another tab.

pub mod geometry;
pub mod logic;
pub mod view;

mod island;

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::rc::{Rc, Weak};
use std::time::Instant;

use mochi_bits::resolve::Spec;
use mochi_bits::{Activity, Bit, Click, Level, Response};
use mochi_core::command::{Action, Invocation, Outgoing};
use mochi_core::config::{BlobConfig, BlobStyle, Config};
use mochi_core::drag::Drag;
use mochi_core::events::{Event, Need};
use mochi_core::geometry::{Rect, Slot};
use mochi_core::time::LocaleNames;
use mochi_glaze::{Motion, Theme};
use mochi_ui::aloud::{self, Act, Role, Scene, Spot, Wish};
use mochi_ui::controls::{self, SLIDER_STEP};
use mochi_ui::{DrawOp, HitTarget, Laid, Node, RectF, layout};
use mochi_windows::composition::{Compositor, Fill, Swap};
use mochi_windows::dragdrop::{self, DropEvent, DropTarget};
use mochi_windows::paint::Painter;
use mochi_windows::toplevel::{self, WindowId};
use mochi_windows::window::{MouseButton, Waker, Window, WindowEvent};

use geometry::{Placement, Viewport};
use island::{Island, Look, REGION_TIMER};
use logic::{Mode, Peeks, Sourced};

const PEEK_TIMER: usize = 1;
/// Hides a revealed hidden-style Blob a moment after the pointer leaves.
const LEAVE_TIMER: usize = 2;
const LEAVE_MS: u32 = 500;
/// How long a Blob opened by hover waits for the pointer to come back before it closes.
const LINGER_MS: u32 = 400;
/// How far the pointer moves with the button down before a press becomes a drag, in DIPs.
const DRAG_START: f32 = 4.0;

const VK_TAB: u16 = 0x09;
const VK_RETURN: u16 = 0x0D;
const VK_ESCAPE: u16 = 0x1B;
const VK_SPACE: u16 = 0x20;
const VK_PRIOR: u16 = 0x21;
const VK_NEXT: u16 = 0x22;
const VK_LEFT: u16 = 0x25;
const VK_UP: u16 = 0x26;
const VK_RIGHT: u16 = 0x27;
const VK_DOWN: u16 = 0x28;
const VK_APPS: u16 = 0x5D;
const VK_F10: u16 = 0x79;

/// The closed Blob, for screen readers.
fn closed_id() -> u64 {
    aloud::id_of("closed")
}

struct Entry {
    id: String,
    kind: &'static str,
    bit: Box<dyn Bit>,
    /// A tab when open; false for the Bit shown only at rest.
    tab: bool,
}

/// What was drawn last, to skip drawing it again.
#[derive(Clone, PartialEq)]
struct Drawn {
    node: Node,
    mode: Mode,
    tab: usize,
    shown: bool,
    /// Wider because the pointer is on it.
    swollen: bool,
}

struct Shared {
    inner: RefCell<Inner>,
    /// Window events that arrived while `inner` was busy, with the window generation they are for.
    pending: RefCell<VecDeque<(u32, WindowEvent)>>,
    out: RefCell<Vec<Outgoing>>,
    waker: Waker,
    /// A drag out of the Blob is running: its own drops are refused.
    dragging: Cell<bool>,
}

struct Inner {
    compositor: Rc<Compositor>,
    painter: Rc<Painter>,
    shared: Weak<Shared>,
    /// None when no Bar holds the Blob.
    config: Option<BlobConfig>,
    theme: Theme,
    locale: LocaleNames,
    entries: Vec<Entry>,
    /// The entry shown at rest, or None for the line.
    rest: Option<usize>,
    /// The last event of each kind, replayed to Bits created later.
    latest: HashMap<String, Event>,
    island: Option<Island>,
    /// Counts windows, so events for one already closed are dropped.
    generation: u32,
    open: bool,
    /// Opened by resting the pointer on it: closes when the pointer leaves, and has no keyboard focus.
    by_hover: bool,
    /// The tab shown when open, as an index among the tabs.
    tab: usize,
    /// The item whose look (`Bit::item_look`) shows in place of the open tab's content.
    item: Option<String>,
    peeks: Peeks,
    /// A hidden Blob the pointer has found.
    revealed: bool,
    /// The window that had focus before the Blob took it, to give it back on Escape.
    previous: Option<WindowId>,
    laid: Laid,
    /// Where `laid` sits in the visible box, DIPs.
    offset: (f32, f32),
    rim: RectF,
    radius: f32,
    pointer_inside: bool,
    viewport: Viewport,
    hover: Option<usize>,
    /// The row with quiet buttons under the pointer.
    row: Option<RectF>,
    focus: Option<usize>,
    drawn: Option<Drawn>,
    start: Instant,
    /// A draggable control pressed, and where (window pixels), until the pointer moves far enough to drag it.
    press: Option<(usize, i32, i32)>,
    slider: Option<controls::SliderDrag>,
    field: controls::Field,
    /// A drag to start once the window event that began it has been handled.
    drag: Option<(Window, Drag)>,
    /// Opened because something is being dragged over it: closes if it leaves without a drop.
    by_drop: bool,
}

/// The Blob. Cheap to clone.
#[derive(Clone)]
pub struct Blob {
    shared: Rc<Shared>,
}

impl Blob {
    pub fn new(compositor: Rc<Compositor>, painter: Rc<Painter>, waker: Waker) -> Self {
        let shared = Rc::new_cyclic(|weak: &Weak<Shared>| Shared {
            inner: RefCell::new(Inner {
                compositor,
                painter,
                shared: weak.clone(),
                config: None,
                theme: Theme::default(),
                locale: LocaleNames::english(),
                entries: Vec::new(),
                rest: None,
                latest: HashMap::new(),
                island: None,
                generation: 0,
                open: false,
                by_hover: false,
                tab: 0,
                item: None,
                peeks: Peeks::default(),
                revealed: false,
                previous: None,
                laid: Laid::default(),
                offset: (0.0, 0.0),
                rim: RectF::default(),
                radius: 0.0,
                pointer_inside: false,
                viewport: Viewport::default(),
                hover: None,
                row: None,
                focus: None,
                drawn: None,
                start: Instant::now(),
                press: None,
                slider: None,
                field: controls::Field::default(),
                drag: None,
                by_drop: false,
            }),
            pending: RefCell::new(VecDeque::new()),
            out: RefCell::new(Vec::new()),
            waker,
            dragging: Cell::new(false),
        });
        Self { shared }
    }

    fn with<R>(&self, f: impl FnOnce(&mut Inner) -> R) -> R {
        let result = f(&mut self.shared.inner.borrow_mut());
        Shared::drain(&self.shared);
        result
    }

    /// Takes the `[blob]` settings and creates its Bits from `specs`; the Blob shows once `place` gives it a slot.
    pub fn apply(&self, config: &Config, specs: &BTreeMap<String, Spec>, theme: Theme, locale: LocaleNames) {
        self.with(|inner| inner.apply(config, specs, theme, locale));
    }

    /// Puts the Blob in a Bar's gap and above the Bars, or removes its window when there is no gap.
    pub fn place(&self, slot: Option<Slot>) {
        self.with(|inner| inner.place(slot));
    }

    pub fn set_theme(&self, theme: Theme) {
        self.with(|inner| {
            inner.theme = theme;
            if let Some(island) = &inner.island
                && let Err(error) = island.set_theme(&inner.theme)
            {
                eprintln!("mochi: blob: {error}");
            }
            inner.drawn = None;
            inner.refresh();
        });
    }

    /// Gives an event to every Bit in the Blob and shows what changed.
    pub fn event(&self, event: &Event) {
        self.with(|inner| inner.event(event));
    }

    /// Handles `blob.*`, and `bit.<id>.*` for the Blob's Bits; returns false when it has nothing to do with them, or
    /// why it could not.
    pub fn command(&self, invocation: &Invocation) -> Result<bool, String> {
        self.with(|inner| inner.command(invocation))
    }

    /// Whether Bit `id` is in the Blob.
    pub fn has(&self, id: &str) -> bool {
        self.with(|inner| inner.entries.iter().any(|e| e.id == id))
    }

    /// Shows a Puff pop-up as a peek for `stay_ms`, replacing the one on show. False when the Blob cannot show it
    /// (no window, or open), so the caller shows it elsewhere.
    pub fn puff(&self, look: Node, stay_ms: u32) -> bool {
        self.with(|inner| {
            if inner.open || inner.island.is_none() || inner.config.is_none() {
                return false;
            }
            inner.say(&look);
            let now = inner.now();
            inner.peeks.puff(Activity { look, level: Level::Running }, now, u64::from(stay_ms));
            inner.schedule_peek();
            inner.refresh();
            true
        })
    }

    /// Every service the Blob's Bits need while it is on screen.
    pub fn needs(&self) -> Vec<Need> {
        self.with(|inner| {
            if inner.island.is_none() {
                return Vec::new();
            }
            let shown = inner.tabs().get(inner.tab).copied().filter(|_| inner.open);
            let open = shown.into_iter().flat_map(|i| inner.entries[i].bit.open_needs());
            inner.entries.iter().flat_map(|e| e.bit.needs()).chain(open).collect()
        })
    }

    /// Whether a Bit in the Blob is in a focus session's focus phase.
    pub fn focusing(&self) -> bool {
        self.with(|inner| inner.entries.iter().any(|e| e.bit.focusing()))
    }

    /// The Blob's window, while it is on screen.
    pub fn window(&self) -> Option<toplevel::WindowId> {
        self.with(|inner| inner.island.as_ref().map(|island| island.window.id()))
    }

    /// The services Bit `id` in the Blob needs.
    pub fn needs_of(&self, id: &str) -> Vec<Need> {
        self.with(|inner| inner.entries.iter().filter(|e| e.id == id).flat_map(|e| e.bit.needs()).collect())
    }

    pub fn take_outgoing(&self) -> Vec<Outgoing> {
        std::mem::take(&mut self.shared.out.borrow_mut())
    }

    /// Closes the window.
    pub fn close(&self) {
        self.with(|inner| inner.place(None));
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
        Shared::drag_out(shared);
    }

    /// Something dragged over the window; returns whether the Blob takes it.
    fn drop_event(shared: &Rc<Shared>, generation: u32, event: DropEvent) -> bool {
        if shared.dragging.get() {
            // Dropping what is being dragged out of the Blob back into it would only duplicate it.
            return false;
        }
        let taken = match shared.inner.try_borrow_mut() {
            Ok(mut inner) => inner.drop_event(generation, event),
            Err(_) => false,
        };
        Shared::drain(shared);
        taken
    }

    /// Runs the drag a window event asked for, with nothing borrowed, then reports how it ended.
    fn drag_out(shared: &Rc<Shared>) {
        let Some((window, drag)) = shared.inner.try_borrow_mut().ok().and_then(|mut inner| inner.drag.take()) else {
            return;
        };
        shared.dragging.set(true);
        let effect = dragdrop::drag_out(&window, &drag.items, drag.moves);
        shared.dragging.set(false);
        if let Ok(mut inner) = shared.inner.try_borrow_mut() {
            inner.dragged();
        }
        match effect {
            Ok(effect) => {
                if let Some(after) = drag.after_drop(effect) {
                    shared.out.borrow_mut().push(Outgoing::Action(Action::Command(after)));
                    shared.waker.wake();
                }
            }
            Err(error) => eprintln!("mochi: blob: cannot drag that out: {error}"),
        }
        Shared::drain(shared);
    }

    fn drain(shared: &Rc<Shared>) {
        while let Ok(mut inner) = shared.inner.try_borrow_mut() {
            let Some((generation, event)) = shared.pending.borrow_mut().pop_front() else { break };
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

    /// Another tab shows, or none: the app asks for needs again.
    fn needs_changed(&self) {
        if let Some(shared) = self.shared.upgrade() {
            shared.waker.wake();
        }
    }

    fn now(&self) -> u64 {
        self.start.elapsed().as_millis() as u64
    }

    fn apply(&mut self, config: &Config, specs: &BTreeMap<String, Spec>, theme: Theme, locale: LocaleNames) {
        self.close(false);
        self.theme = theme;
        self.locale = locale;
        self.entries.clear();
        self.rest = None;
        self.peeks.clear();
        self.drawn = None;
        if !config.has_blob() {
            self.config = None;
            return;
        }
        let blob = config.blob.clone();
        for id in blob.bit_ids() {
            let Some(spec) = specs.get(id.get_ref()) else { continue };
            match spec.create(&self.locale) {
                Ok(mut bit) => {
                    mochi_bits::catch_up(bit.as_mut(), self.latest.values());
                    // What happened before the Bit existed is not news.
                    bit.take_peek();
                    let tab = blob.bits.iter().any(|b| b == id);
                    self.entries.push(Entry { id: spec.id.clone(), kind: spec.kind.name, bit, tab });
                }
                Err(error) => eprintln!("mochi: bit {}: {error}", spec.id),
            }
        }
        self.rest = blob.rest_bit().and_then(|id| self.entries.iter().position(|e| e.id == id));
        self.tab = self.tab.min(self.tabs().len().saturating_sub(1));
        self.config = Some(blob);
        if let Some(island) = &self.island
            && let Err(error) = island.set_theme(&self.theme)
        {
            eprintln!("mochi: blob: {error}");
        }
        self.take_drops();
    }

    /// The tab whose Bit takes drops, if any.
    fn drop_tab(&self) -> Option<usize> {
        self.tabs().iter().position(|&i| self.entries[i].bit.takes_drops())
    }

    /// Makes the window a drop target while a tab takes drops, and stops it otherwise.
    fn take_drops(&mut self) {
        let wanted = self.drop_tab().is_some();
        let generation = self.generation;
        let shared = self.shared.clone();
        let Some(island) = &mut self.island else { return };
        if wanted == island.drops.is_some() {
            return;
        }
        if !wanted {
            island.drops = None;
            return;
        }
        let handler =
            move |event| shared.upgrade().is_some_and(|shared| Shared::drop_event(&shared, generation, event));
        match DropTarget::register(&island.window, handler) {
            Ok(target) => island.drops = Some(target),
            Err(error) => eprintln!("mochi: blob: cannot take drops: {error}"),
        }
    }

    /// A drag out has ended: the pointer has left for the drop, so a Blob opened by hover closes.
    fn dragged(&mut self) {
        (self.hover, self.row) = (None, None);
        if self.open && self.by_hover {
            self.close(false);
        } else {
            self.repaint();
        }
    }

    fn drop_event(&mut self, generation: u32, event: DropEvent) -> bool {
        if generation != self.generation || self.island.is_none() {
            return false;
        }
        let Some(tab) = self.drop_tab() else { return false };
        match event {
            DropEvent::Enter => {
                if let Some(island) = &self.island {
                    island.window.kill_timer(LEAVE_TIMER);
                }
                if !self.open {
                    self.revealed |= self.config.as_ref().is_some_and(|c| c.style == BlobStyle::Hidden);
                    self.open_at(Some(tab), true);
                    self.by_drop = true;
                } else {
                    self.switch_tab(tab);
                }
            }
            DropEvent::Over => {}
            DropEvent::Leave => {
                if std::mem::take(&mut self.by_drop) && self.open && self.by_hover {
                    self.close(false);
                    if self.revealed
                        && let Some(island) = &self.island
                    {
                        island.window.set_timer(LEAVE_TIMER, LEAVE_MS);
                    }
                }
            }
            DropEvent::Drop(items) => {
                // Stays open, as if opened by hover, so what was dropped can be seen; leaving closes it.
                self.by_drop = false;
                if !items.is_empty() {
                    self.emit(Outgoing::Dropped(items));
                }
            }
        }
        true
    }

    fn place(&mut self, slot: Option<Slot>) {
        let placement = slot.zip(self.config.as_ref()).map(|(slot, config)| geometry::place(&slot, config.style));
        let Some(placement) = placement else {
            self.close(false);
            self.island = None;
            self.revealed = false;
            self.peeks.clear();
            return;
        };
        let same_edge = self.island.as_ref().is_some_and(|i| i.placement.from_bottom == placement.from_bottom);
        if same_edge {
            if let Some(island) = self.island.as_mut().filter(|i| i.placement != placement)
                && let Err(error) = island.move_to(&self.painter, placement, &self.theme)
            {
                eprintln!("mochi: blob: {error}");
            }
        } else {
            // The shape grows from its edge for good: a Blob that changes edge gets a new window.
            self.close(false);
            self.island = None;
            self.generation += 1;
            let shared = self.shared.clone();
            let generation = self.generation;
            let handler = move |_, event| {
                if let Some(shared) = shared.upgrade() {
                    Shared::window_event(&shared, generation, event);
                }
            };
            match Island::new(&self.compositor, &self.painter, placement, &self.theme, handler) {
                Ok(island) => self.island = Some(island),
                Err(error) => eprintln!("mochi: blob: {error}"),
            }
            self.take_drops();
        }
        if let Some(island) = &self.island {
            // Bars made after the Blob would cover it.
            island.window.raise();
        }
        self.drawn = None;
        self.refresh();
    }

    fn tabs(&self) -> Vec<usize> {
        (0..self.entries.len()).filter(|&i| self.entries[i].tab).collect()
    }

    fn muted(&self, id: &str) -> bool {
        self.config.as_ref().is_some_and(|c| c.mute.iter().any(|m| m.get_ref() == id))
    }

    fn event(&mut self, event: &Event) {
        if let Some(key) = event.state_key() {
            self.latest.insert(key, event.clone());
        }
        let mut changed = false;
        let mut peeks = Vec::new();
        for entry in &mut self.entries {
            if entry.bit.update(event) {
                changed = true;
                if let Some(peek) = entry.bit.take_peek()
                    && entry.tab
                {
                    peeks.push(Sourced { id: Some(entry.id.clone()), activity: peek });
                }
            }
        }
        for peek in peeks {
            if !peek.id.as_deref().is_some_and(|id| self.muted(id)) {
                self.peek(peek);
            }
        }
        if changed {
            self.refresh();
        }
    }

    /// Has screen readers read a pop-up that takes no focus.
    fn say(&self, look: &Node) {
        if let Some(island) = &self.island {
            island.window.say(look.texts().join(", "));
        }
    }

    /// Shows `peek` now or after the ones before it; dropped while the Blob is open or off screen.
    fn peek(&mut self, peek: Sourced) {
        let Some(config) = &self.config else { return };
        if self.open || self.island.is_none() {
            return;
        }
        let stay = u64::from(config.peek_ms());
        let now = self.now();
        self.peeks.push(peek, now, stay);
        self.schedule_peek();
        self.refresh();
    }

    fn schedule_peek(&self) {
        let Some(island) = &self.island else { return };
        island.window.kill_timer(PEEK_TIMER);
        if let Some(deadline) = self.peeks.deadline() {
            let wait = deadline.saturating_sub(self.now()).clamp(1, u64::from(u32::MAX));
            island.window.set_timer(PEEK_TIMER, wait as u32);
        }
    }

    fn command(&mut self, invocation: &Invocation) -> Result<bool, String> {
        let arg = invocation.arg.as_deref();
        let name = invocation.name.as_str();
        if name.starts_with("blob.") && self.island.is_none() {
            return Err("the Blob is not on screen; put \"blob\" in a Bar zone".into());
        }
        Ok(match name {
            "blob.open" => {
                let tab = match arg.map(|id| self.tab_of(id)) {
                    None => None,
                    Some(Some(tab)) => Some(tab),
                    Some(None) => return Err(format!("the Blob has no tab \"{}\"", arg.unwrap_or_default())),
                };
                if self.open && !self.by_hover && tab.is_none_or(|t| t == self.tab) {
                    self.close(true);
                } else {
                    self.open_at(tab, false);
                }
                true
            }
            "blob.close" => {
                self.close(true);
                true
            }
            "blob.tab" => {
                let count = self.tabs().len().max(1);
                let tab = match arg {
                    Some("next") => Some((self.tab + 1) % count),
                    Some("previous") => Some((self.tab + count - 1) % count),
                    Some(id) => self.tab_of(id),
                    None => None,
                };
                match tab {
                    Some(tab) if self.open => self.switch_tab(tab),
                    Some(tab) => self.open_at(Some(tab), false),
                    None => return Err("needs a tab's Bit id, next or previous".into()),
                }
                true
            }
            "blob.peek" => {
                match arg.map(str::trim).filter(|text| !text.is_empty()) {
                    Some(text) => {
                        let activity = view::text_peek(text);
                        self.say(&activity.look);
                        self.peek(Sourced { id: None, activity });
                    }
                    None => return Err("needs text to show".into()),
                }
                true
            }
            _ => {
                let Some((id, name)) = name.strip_prefix("bit.").and_then(|rest| rest.rsplit_once('.')) else {
                    return Ok(false);
                };
                if !self.entries.iter().any(|e| e.id == id) {
                    return Ok(false);
                }
                match name {
                    "open" => match self.tab_of(id) {
                        Some(tab) if self.open && !self.by_hover && tab == self.tab => {
                            self.close(true);
                            true
                        }
                        Some(tab) => {
                            self.open_at(Some(tab), false);
                            true
                        }
                        None => false,
                    },
                    "refresh" => false,
                    _ => {
                        let mut changed = false;
                        for entry in self.entries.iter_mut().filter(|e| e.id == id) {
                            changed |= entry.bit.command(name, arg);
                        }
                        if changed {
                            self.refresh();
                        }
                        true
                    }
                }
            }
        })
    }

    /// The tab index of Bit `id`.
    fn tab_of(&self, id: &str) -> Option<usize> {
        self.tabs().iter().position(|&i| self.entries[i].id == id)
    }

    /// Whether the home tab is the chosen one.
    fn at_home(&self) -> bool {
        self.tabs().get(self.tab).is_some_and(|&i| self.entries[i].kind == mochi_bits::home::KIND.name)
    }

    /// Tells the shown tab's Bit its open look is being opened, so it can reset what it shows, and refreshes its
    /// services' data when it asks for that. The home tab shows something of every tab, so all of them are told.
    fn opening(&mut self) {
        let tabs = self.tabs();
        let shown = if self.at_home() { tabs } else { tabs.get(self.tab).copied().into_iter().collect() };
        for index in shown {
            let entry = &mut self.entries[index];
            let event = Event::Command(Invocation::new(format!("bit.{}.open", entry.id)));
            entry.bit.update(&event);
            if entry.bit.refresh_on_open() {
                let refresh = Action::command(format!("bit.{}.refresh", entry.id));
                self.emit(Outgoing::Action(refresh));
            }
        }
    }

    /// Opens on `tab`, else on the tab of the Bit shown at rest, else on the last one shown; `by_hover` opens without
    /// taking keyboard focus.
    fn open_at(&mut self, tab: Option<usize>, by_hover: bool) {
        let resting = || self.rest.filter(|_| !self.open).and_then(|rest| self.tabs().iter().position(|&i| i == rest));
        let tab = tab.or_else(resting);
        let Some(island) = &self.island else { return };
        if !by_hover && (!self.open || self.by_hover) {
            self.previous = toplevel::foreground().filter(|w| *w != island.window.id());
            island.window.set_activatable(true);
            island.window.activate();
        }
        let switching = tab.is_some_and(|t| t != self.tab);
        if let Some(tab) = tab {
            self.tab = tab;
        }
        if !self.open || switching {
            self.opening();
            self.focus = None;
            self.item = None;
        }
        self.open = true;
        self.by_hover = by_hover;
        self.needs_changed();
        self.peeks.clear();
        self.schedule_peek();
        self.refresh();
    }

    fn switch_tab(&mut self, tab: usize) {
        if tab != self.tab || self.item.is_some() {
            self.tab = tab;
            self.needs_changed();
            self.opening();
            self.focus = None;
            self.item = None;
            self.viewport.top = 0.0;
            self.refresh();
        }
    }

    /// Closes the open Blob; `give_back` returns keyboard focus to the window that had it.
    fn close(&mut self, give_back: bool) {
        self.item = None;
        if !self.open {
            return;
        }
        self.open = false;
        self.needs_changed();
        // It is about to shrink away from the pointer; the next move says whether it is still on it.
        self.pointer_inside = false;
        self.by_hover = false;
        self.by_drop = false;
        self.press = None;
        self.focus = None;
        if let Some(island) = &self.island {
            if self.slider.take().is_some() | self.field.release() {
                island.window.release_capture();
            }
            island.window.set_activatable(false);
        }
        if let Some(previous) = self.previous.take()
            && give_back
        {
            toplevel::give_back(previous);
        }
        self.refresh();
    }

    /// The activities that get the room.
    fn lives(&self) -> Vec<Sourced> {
        let Some(config) = &self.config else { return Vec::new() };
        let candidates = self
            .entries
            .iter()
            .filter(|e| e.tab)
            .filter_map(|e| e.bit.live().map(|activity| Sourced { id: Some(e.id.clone()), activity }))
            .collect();
        let priority: Vec<String> = config.priority.iter().map(|s| s.get_ref().clone()).collect();
        let mute: Vec<String> = config.mute.iter().map(|s| s.get_ref().clone()).collect();
        logic::rank(candidates, &priority, &mute)
    }

    /// Works out the look for the current state and shows it if it changed.
    fn refresh(&mut self) {
        let (Some(config), Some(island)) = (&self.config, &self.island) else { return };
        let placement: Placement = island.placement;
        let peek = self.peeks.current();
        let lives = if !self.open && peek.is_none() { self.lives() } else { Vec::new() };
        let mode = logic::mode(self.open, peek.is_some(), lives.len());
        let shown = logic::shown(config.style, mode, self.revealed);
        let node = match (mode, peek) {
            (Mode::Open, _) => {
                let tabs = self.tabs();
                let titles: Vec<_> = tabs
                    .iter()
                    .map(|&i| {
                        let entry = &self.entries[i];
                        view::Tab { id: &entry.id, kind: entry.kind, title: entry.bit.title() }
                    })
                    .collect();
                let bit = tabs.get(self.tab).map(|&i| &self.entries[i].bit);
                let item = self.item.as_deref().and_then(|key| bit?.item_look(key));
                if item.is_none() && self.item.take().is_some() {
                    // Its item went away: back to the tab's own look.
                    self.viewport.top = 0.0;
                    self.focus = None;
                }
                let content = match (item, bit) {
                    (Some(look), _) => look,
                    (None, Some(bit)) if self.at_home() => {
                        let cards = tabs.iter().flat_map(|&i| {
                            let entry = &self.entries[i];
                            entry.bit.glance().into_iter().map(|card| (entry.id.clone(), card))
                        });
                        mochi_bits::home::with_cards(bit.open().unwrap_or(Node::Spacer(0.0)), cards)
                    }
                    (None, Some(bit)) => {
                        bit.open().unwrap_or_else(|| view::without_open_look(bit.closed(), bit.tooltip()))
                    }
                    (None, None) => Node::text("No Bits to show").into(),
                };
                let room = geometry::content_room(mode, placement.room());
                let width = layout(&content, room, &self.theme, self.painter.measurer()).width;
                view::open(&titles, self.tab, content, geometry::open_width(width))
            }
            (Mode::Peek, Some(peek)) => view::peek(peek),
            (Mode::Live, _) => {
                let rest = self.rest.filter(|_| config.keep_rest).map(|index| &self.entries[index]);
                match rest.filter(|entry| !lives.iter().any(|s| s.id.as_ref() == Some(&entry.id))) {
                    Some(entry) => {
                        let room = geometry::content_room(mode, placement.room());
                        view::live_beside(&lives, entry.bit.closed(), room, &self.theme, self.painter.measurer())
                    }
                    None => view::live(&lives),
                }
            }
            _ => match self.rest {
                Some(index) => self.entries[index].bit.closed(),
                None => {
                    let mut tabs = self.entries.iter().filter(|e| e.tab);
                    let count = tabs.clone().count();
                    let kind = tabs.nth(self.tab).map(|e| e.kind);
                    view::line(kind, count, self.tab, *config.width.get_ref())
                }
            },
        };
        let swollen = self.pointer_inside && shown && matches!(mode, Mode::Rest | Mode::Live);
        let drawn = Drawn { node, mode, tab: self.tab, shown, swollen };
        if self.drawn.as_ref() == Some(&drawn) {
            return;
        }
        let fade = self.drawn.as_ref().is_some_and(|d| d.mode != mode || d.tab != self.tab || d.shown != shown);
        let room = placement.room();
        let s = placement.scale;
        let laid = layout(&drawn.node, geometry::content_room(mode, room), &self.theme, self.painter.measurer());
        let size = (laid.width, laid.height);
        let base = placement.base / s;
        let boxed = geometry::boxed(mode, size, base, *config.width.get_ref(), room, placement.is_notch());
        let boxed = if swollen { boxed.swollen(room) } else { boxed };
        // Whole, even pixel widths keep the content on whole pixels in a shape centred on the gap.
        let width = ((boxed.width * s / 2.0).round() * 2.0).max(2.0);
        let height = (boxed.height * s).round().max(1.0);
        let radius = boxed.radius * s;
        self.focus = controls::remap_focus(&self.laid, &laid, self.focus);
        if self.slider.as_mut().is_some_and(|drag| fade || !drag.remap(&self.laid, &laid)) {
            self.slider = None;
            if let Some(island) = &self.island {
                island.window.release_capture();
            }
        }
        self.hover = self
            .hover
            .filter(|&i| !fade && self.laid.hits.get(i).zip(laid.hits.get(i)).is_some_and(|(a, b)| a.rect == b.rect));
        self.row = self.row.filter(|row| !fade && laid.rows().any(|new| new == *row));
        self.press = self.press.filter(|&(i, ..)| {
            !fade && self.laid.hits.get(i).zip(laid.hits.get(i)).is_some_and(|(a, b)| a.drag == b.drag)
        });
        self.laid = laid;
        self.offset = boxed.offset;
        if mode == Mode::Open {
            if fade {
                self.viewport.top = 0.0;
            }
            self.viewport.fit(boxed, self.laid.height);
            if let Some(i) = self.focus {
                self.viewport.reveal(self.laid.hits[i].rect);
            }
        } else {
            self.viewport = Viewport::default();
        }
        let top = if placement.from_bottom { 0.0 } else { -placement.overlap / s };
        self.rim = RectF::new(0.0, top, width / s, (height + placement.overlap) / s);
        self.radius = boxed.radius;
        let ops = self.ops(mode);
        let strip = (config.style == BlobStyle::Hidden).then(|| *config.width.get_ref() * s);
        // A shadow would show through glass.
        let lifted = shown && mode == Mode::Open && Fill::panel(&self.theme, s).is_opaque();
        let look = Look { width, height, radius, shown, open: mode == Mode::Open, lifted, ops, strip };
        let previous = self.drawn.as_ref().map(|d| d.shown);
        let lively = matches!(mode, Mode::Open | Mode::Peek) || swollen || (shown && previous != Some(true));
        let swap = fade.then_some(match &self.drawn {
            // The tabs above the content stay.
            Some(d) if d.mode == Mode::Open && mode == Mode::Open => Swap::Over,
            _ => Swap::InTurn,
        });
        let painter = self.painter.clone();
        let Some(island) = &mut self.island else { return };
        let before = (island.boxed.width as f32, island.boxed.height as f32);
        let spring = if lively { Motion::BLOB.between(before, (width, height)) } else { Motion::BLOB.close };
        if let Err(error) = island.show(&painter, &look, self.theme.motion.then_some(spring), swap) {
            eprintln!("mochi: blob: {error}");
        }
        self.drawn = Some(drawn);
        self.tell();
    }

    fn tell(&self) {
        if let Some(island) = &self.island {
            island.window.tell(|| self.scene(island));
        }
    }

    /// The open Blob in words, by its tab's name; the closed one is a button that opens it.
    fn scene(&self, island: &Island) -> Scene {
        let s = island.placement.scale;
        let boxed = island.boxed;
        let clip = RectF::new(boxed.x as f32 / s, boxed.y as f32 / s, boxed.width as f32 / s, boxed.height as f32 / s);
        let spot = Spot { scale: s, ..Spot::default() };
        if !self.open {
            let mut scene = Scene::window("Blob");
            if let Some(drawn) = self.drawn.as_ref().filter(|drawn| drawn.shown) {
                scene.push(aloud::Node {
                    id: closed_id(),
                    role: Role::Button,
                    name: "Open the Blob".into(),
                    help: drawn.node.texts().join(", "),
                    rect: spot.pixels(clip),
                    acts: true,
                    ..aloud::Node::default()
                });
            }
            return scene;
        }
        let tab = self.tabs().get(self.tab).map(|&i| self.entries[i].bit.title());
        let mut scene = Scene::window(tab.unwrap_or_else(|| "Blob".into()));
        let offset = (clip.x + self.offset.0, clip.y + self.offset.1 - self.viewport.top);
        scene.add(&self.laid, &Spot { offset, clip: Some(clip), ..spot }, self.focus);
        scene
    }

    /// Does what a screen reader wants with a control.
    fn heard(&mut self) {
        self.tell();
        let Some((id, act)) = self.island.as_ref().and_then(|island| island.window.take_act()) else { return };
        if !self.open {
            if id == closed_id() && act == Act::Do {
                self.open_at(None, false);
            }
            return;
        }
        let Some(wish) = aloud::wish(&self.laid, 0, id, &act) else { return };
        if self.by_hover {
            // Whoever uses it is here to stay, as with a click.
            self.open_at(None, false);
        }
        match wish {
            Wish::Focus(index) => self.set_focus(Some(index)),
            Wish::Press(index) => {
                self.focus = Some(index);
                self.activate(index, None, 0.0);
            }
            Wish::Run(action) => self.emit(Outgoing::Action(action)),
        }
    }

    fn ops(&self, mode: Mode) -> Vec<DrawOp> {
        let offset = (self.offset.0, self.offset.1 - self.viewport.top);
        let radius = (self.theme.radius * 0.6).round();
        let mut ops = controls::draw(&self.laid, self.hover, self.row, self.focus, offset, radius, &self.theme);
        self.field.draw(&self.laid, self.focus, &mut ops, offset, &self.theme, self.painter.measurer());
        if let Some(drag) = &self.slider {
            drag.preview(&self.laid, &mut ops, offset, &self.theme);
        }
        ops.extend(view::rim(self.rim, self.radius, mode, self.pointer_inside, &self.theme));
        // A closed notch stays as black as the edge of the screen it hangs from.
        if mode == Mode::Open || !self.island.as_ref().is_some_and(|i| i.placement.is_notch()) {
            ops.splice(0..0, DrawOp::wash(self.rim, self.radius, &self.theme));
        }
        if let Some(rect) = self.viewport.thumb(self.offset.0 + self.laid.width + 5.0) {
            ops.push(DrawOp::Fill { rect, radius: 1.5, colour: self.theme.palette.text_muted });
        }
        ops
    }

    fn repaint(&self) {
        if let Some(island) = &self.island
            && let Some(drawn) = self.drawn.as_ref().filter(|d| d.shown)
            && let Err(error) = island.repaint(&self.painter, &self.ops(drawn.mode))
        {
            eprintln!("mochi: blob: {error}");
        }
        self.tell();
    }

    fn set_focus(&mut self, focus: Option<usize>) {
        self.focus = focus;
        if let Some(i) = focus {
            self.viewport.reveal(self.laid.hits[i].rect);
        }
        self.repaint();
    }

    fn scroll(&mut self, by: f32, pointer: Option<(i32, i32)>) {
        if self.viewport.scroll(by) {
            self.press = None;
            self.hover = pointer.and_then(|(x, y)| self.hit_at(x, y));
            self.row = pointer.and_then(|(x, y)| self.row_at(x, y));
            self.focus = self.focus.filter(|&i| {
                let rect = self.laid.hits[i].rect;
                rect.y >= self.viewport.top && rect.bottom() <= self.viewport.top + self.viewport.height
            });
            self.repaint();
        }
    }

    /// Whether the pointer, at window pixels (`x`, `y`), has moved far enough from a pressed draggable control to
    /// drag it.
    fn dragged_far(&self, x: i32, y: i32) -> bool {
        let (Some((_, px, py)), Some(island)) = (self.press, &self.island) else { return false };
        let reach = DRAG_START * island.placement.scale;
        ((x - px) as f32).hypot((y - py) as f32) >= reach
    }

    /// Whether window pixels (`x`, `y`) are on the Blob itself, or beside a closed one on the Bar, not on its shadow
    /// or where it was before it shrank.
    fn is_over(&self, x: i32, y: i32) -> bool {
        let on = |r: &Rect| x >= r.x && x < r.right() && y >= r.y && y < r.bottom();
        self.island.as_ref().is_some_and(|island| island.reach.iter().any(on))
    }

    fn hit_at(&self, x: i32, y: i32) -> Option<usize> {
        let (x, y) = self.in_content(x, y)?;
        self.laid.hit_at(x, y).map(|(i, _)| i)
    }

    fn row_at(&self, x: i32, y: i32) -> Option<RectF> {
        let (x, y) = self.in_content(x, y)?;
        self.laid.row_at(x, y)
    }

    /// Window pixels (`x`, `y`) in the content's DIPs; None beside the Blob. What is above or below a closed one
    /// counts as its nearest part, so a song is hit there too.
    fn in_content(&self, x: i32, y: i32) -> Option<(f32, f32)> {
        if !self.is_over(x, y) {
            return None;
        }
        let island = self.island.as_ref()?;
        let s = island.placement.scale;
        let rect = island.boxed;
        let x = (x - rect.x) as f32 / s - self.offset.0;
        let mut y = (y - rect.y) as f32 / s - self.offset.1 + self.viewport.top;
        if !self.open {
            y = y.clamp(0.0, (self.laid.height - 1.0).max(0.0));
        }
        Some((x, y))
    }

    /// The entry whose look shows the items: the open tab's Bit, or the Bit shown at rest, also beside activities.
    fn item_owner(&self) -> Option<usize> {
        match self.drawn.as_ref()?.mode {
            Mode::Open => self.tabs().get(self.tab).copied(),
            Mode::Rest | Mode::Live => self.rest,
            Mode::Peek => None,
        }
    }

    /// Clicks item control `index` (`Node::Item`); returns false when it is not an item.
    fn item_click(&mut self, index: usize, click: Click) -> bool {
        let Some(key) = self.laid.hits.get(index).and_then(controls::item_key) else { return false };
        let Some(owner) = self.item_owner() else { return true };
        match self.entries[owner].bit.item_click(key, click) {
            Response::Nothing => {}
            Response::Do(action) => {
                if self.open && !controls::keeps_open(&action) {
                    self.close(true);
                }
                self.emit(Outgoing::Action(action));
            }
            Response::OpenItem { key, fetch } => {
                if let Some(fetch) = fetch {
                    self.emit(Outgoing::Action(fetch));
                }
                if !self.open || self.by_hover {
                    self.open_at(self.tabs().iter().position(|&i| i == owner), false);
                }
                self.item = Some(key);
                self.focus = None;
                self.viewport.top = 0.0;
                self.refresh();
            }
            Response::ToggleOpen if self.open => {
                // Back from an item look to the tab's own.
                self.item = None;
                self.focus = None;
                self.viewport.top = 0.0;
                self.refresh();
            }
            Response::ToggleOpen => self.open_at(self.tabs().iter().position(|&i| i == owner), false),
        }
        true
    }

    /// Does control `index`: clicked at window x `at_x`, or from the keyboard with a slider moved by `step`.
    fn activate(&mut self, index: usize, at_x: Option<i32>, step: f32) {
        if self.item_click(index, Click::Left) {
            return;
        }
        if let Some((field, actions)) = controls::enter(&self.laid, index) {
            self.set_focus(Some(field));
            for action in actions {
                self.emit(Outgoing::Action(action));
            }
            return;
        }
        let Some(island) = &self.island else { return };
        let Some(hit) = self.laid.hits.get(index) else { return };
        let s = island.placement.scale;
        let x = at_x.map(|x| (x as f32 - island.boxed.x as f32) / s - self.offset.0);
        let Some(action) = controls::action(hit, x, step) else {
            // A text field: clicking it gives it focus.
            self.set_focus(Some(index));
            return;
        };
        if self.open && !controls::keeps_open(&action) {
            // Back to the window the user came from, so a copy can be pasted there.
            self.close(true);
        }
        self.emit(Outgoing::Action(action));
    }

    fn window_event(&mut self, generation: u32, event: WindowEvent) {
        if generation != self.generation || self.island.is_none() {
            return;
        }
        let hidden_style = self.config.as_ref().is_some_and(|c| c.style == BlobStyle::Hidden);
        let open_on_hover = self.config.as_ref().is_some_and(|c| c.open_on_hover);
        let island = self.island.as_ref().expect("checked above");
        let window = island.window;
        let local_x = |x: i32| (x - island.boxed.x) as f32 / island.placement.scale - self.offset.0;
        let local = |x: i32, y: i32| {
            let y = (y - island.boxed.y) as f32 / island.placement.scale - self.offset.1 + self.viewport.top;
            (local_x(x), y)
        };
        match event {
            WindowEvent::MouseDown { button: MouseButton::Left, x, y, press }
                if self.open && self.hit_at(x, y).is_some_and(|i| controls::is_input(&self.laid.hits[i])) =>
            {
                let at = local(x, y);
                if self.by_hover {
                    // The field needs the keyboard.
                    self.open_at(None, false);
                }
                let hit = self.hit_at(x, y);
                if self.field.press(&self.laid, &mut self.focus, hit, at, press, self.painter.measurer()) {
                    window.capture();
                    self.repaint();
                }
            }
            WindowEvent::MouseMove { x, y }
                if let Some(changed) =
                    self.field.drag(&self.laid, self.focus, local(x, y), self.painter.measurer()) =>
            {
                if changed {
                    self.repaint();
                }
            }
            WindowEvent::Click { button: MouseButton::Left, .. }
            | WindowEvent::MouseDown { .. }
            | WindowEvent::CaptureLost
                if self.field.release() =>
            {
                window.release_capture();
            }
            WindowEvent::MouseDown { button: MouseButton::Left, x, y, .. } => {
                let hit = self.hit_at(x, y);
                self.press = hit.filter(|&i| self.laid.hits[i].drag.is_some()).map(|i| (i, x, y));
                self.slider = hit.and_then(|i| controls::SliderDrag::begin(&self.laid, i, local_x(x)));
                if self.slider.is_some() {
                    if self.by_hover {
                        self.open_at(None, false);
                    }
                    window.capture();
                    self.repaint();
                }
            }
            WindowEvent::MouseMove { x, .. } if let Some(drag) = &mut self.slider => {
                if drag.move_to(local_x(x)) {
                    self.repaint();
                }
            }
            WindowEvent::Click { button: MouseButton::Left, x, y } if let Some(drag) = self.slider.take() => {
                window.release_capture();
                self.hover = self.hit_at(x, y);
                if !drag.is_timeline(&self.laid) {
                    self.repaint();
                }
                if let Some(action) = drag.finish(&self.laid, local_x(x)) {
                    self.emit(Outgoing::Action(action));
                }
            }
            WindowEvent::CaptureLost | WindowEvent::Key { vk: VK_ESCAPE, .. } | WindowEvent::MouseDown { .. }
                if self.slider.take().is_some() =>
            {
                window.release_capture();
                self.repaint();
            }
            WindowEvent::Hover { .. } | WindowEvent::Wheel { .. } | WindowEvent::Key { .. } | WindowEvent::Char(_)
                if self.slider.is_some() => {}
            WindowEvent::MouseMove { x, y } if self.dragged_far(x, y) => {
                if let Some((index, ..)) = self.press.take()
                    && let Some(drag) = self.laid.hits.get(index).and_then(|h| h.drag.clone())
                {
                    self.drag = Some((window, drag));
                }
            }
            WindowEvent::MouseMove { x, y } => {
                window.kill_timer(LEAVE_TIMER);
                let (hover, row) = (self.hit_at(x, y), self.row_at(x, y));
                window.set_text_cursor(self.open && hover.is_some_and(|i| controls::is_input(&self.laid.hits[i])));
                let over = self.is_over(x, y);
                let crossed = std::mem::replace(&mut self.pointer_inside, over) != over;
                let reveal = hidden_style && !self.revealed && !self.drawn.as_ref().is_some_and(|d| d.shown);
                self.revealed |= hidden_style;
                if reveal {
                    self.refresh();
                } else if hover != self.hover || row != self.row || (crossed && !self.open) {
                    (self.hover, self.row) = (hover, row);
                    self.refresh();
                    self.repaint();
                }
            }
            WindowEvent::Hover { .. } if open_on_hover && !self.open && self.pointer_inside => self.open_at(None, true),
            WindowEvent::MouseLeave => {
                let pointed = self.hover.take().is_some() | self.row.take().is_some();
                let hovered = pointed || (self.pointer_inside && !self.open);
                self.pointer_inside = false;
                self.press = None;
                if self.open && self.by_hover {
                    window.set_timer(LEAVE_TIMER, LINGER_MS);
                    return;
                }
                if hovered {
                    self.refresh();
                    self.repaint();
                }
                if self.open {
                    // A pinned Blob stays open, but must hide again when dismissed away from the edge.
                    self.revealed = false;
                } else if self.revealed {
                    window.set_timer(LEAVE_TIMER, LEAVE_MS);
                }
            }
            WindowEvent::Wheel { delta, x, y } if self.open => {
                let (hit, lines) = (self.hit_at(x, y), controls::wheel_lines(delta));
                if self.field.wheel(&self.laid, &mut self.focus, hit, lines, self.painter.measurer()) {
                    self.repaint();
                    return;
                }
                self.scroll(-delta as f32 * (72.0 / 120.0), Some((x, y)));
            }
            WindowEvent::Timer(LEAVE_TIMER) => {
                window.kill_timer(LEAVE_TIMER);
                if self.open && self.by_hover {
                    self.revealed = false;
                    self.close(false);
                } else if !self.open {
                    self.revealed = false;
                    self.refresh();
                }
            }
            WindowEvent::Timer(PEEK_TIMER) => {
                if self.peeks.tick(self.now()) {
                    self.refresh();
                }
                self.schedule_peek();
            }
            WindowEvent::Timer(REGION_TIMER) => {
                if let Some(island) = &self.island {
                    island.settle();
                }
            }
            WindowEvent::Click { button: button @ (MouseButton::Right | MouseButton::Middle), x, y }
                if let Some(index) = self.hit_at(x, y)
                    && controls::item_key(&self.laid.hits[index]).is_some() =>
            {
                let click = if button == MouseButton::Right { Click::Right } else { Click::Middle };
                self.item_click(index, click);
            }
            WindowEvent::Click { button: MouseButton::Left, x, y } if !self.is_over(x, y) => {
                // On the shadow, or where the Blob was before it shrank: a click elsewhere.
                self.press = None;
                self.close(false);
            }
            WindowEvent::Click { button: MouseButton::Left, x, y } => {
                self.press = None;
                match self.hit_at(x, y) {
                    Some(index) => {
                        if self.open && self.by_hover {
                            // A click means the user is here to stay: take keyboard focus, as for a text field.
                            self.open_at(None, false);
                        }
                        self.activate(index, Some(x), 0.0)
                    }
                    // Clicking the open Blob keeps it open; one opened by hover now stays.
                    None if !self.open || self.by_hover => self.open_at(None, false),
                    None => {}
                }
            }
            WindowEvent::Click { button: MouseButton::Middle, x, y } if !self.open => {
                // An activity's own middle click, such as play/pause for a song.
                let Some(id) = self.hit_at(x, y).map(|i| self.laid.hits[i].label.clone()) else { return };
                if let Some(entry) = self.entries.iter().find(|e| e.id == id)
                    && let Response::Do(action) = entry.bit.click(Click::Middle)
                {
                    self.emit(Outgoing::Action(action));
                }
            }
            WindowEvent::Activated(false) if self.open && !self.by_hover => self.close(false),
            WindowEvent::Reader => self.heard(),
            WindowEvent::Char(ch) if self.open => {
                let Some(target) = controls::character_target(&self.laid, self.focus, ch) else { return };
                self.focus = Some(target);
                if let Some(action) = self.field.type_char(&mut self.laid, target, ch) {
                    self.emit(Outgoing::Action(action));
                }
            }
            WindowEvent::Key { vk, modifiers }
                if self.open
                    && let Some(actions) = {
                        let measure = self.painter.measurer();
                        self.field.key(&mut self.laid, &mut self.focus, vk, modifiers, &window, measure)
                    } =>
            {
                if actions.is_empty() {
                    self.repaint();
                }
                for action in actions {
                    self.emit(Outgoing::Action(action));
                }
            }
            WindowEvent::Key { vk, modifiers } if self.open => {
                let count = self.laid.hits.len();
                let tabs = self.tabs().len();
                match vk {
                    VK_TAB if modifiers.ctrl && tabs > 0 => {
                        let tab = if modifiers.shift { (self.tab + tabs - 1) % tabs } else { (self.tab + 1) % tabs };
                        self.switch_tab(tab);
                    }
                    VK_PRIOR | VK_NEXT => {
                        let direction = if vk == VK_PRIOR { -1.0 } else { 1.0 };
                        self.scroll(direction * self.viewport.height, None);
                    }
                    VK_TAB | VK_DOWN | VK_UP => {
                        let step = if vk == VK_UP || (vk == VK_TAB && modifiers.shift) { -1 } else { 1 };
                        self.set_focus(controls::step_focus(self.focus, step, count));
                    }
                    VK_ESCAPE if self.item.is_some() => {
                        self.item = None;
                        self.focus = None;
                        self.viewport.top = 0.0;
                        self.refresh();
                    }
                    VK_ESCAPE => self.close(true),
                    VK_RETURN | VK_SPACE => {
                        if let Some(focus) = self.focus {
                            self.activate(focus, None, 0.0);
                        }
                    }
                    VK_APPS | VK_F10 if vk == VK_APPS || modifiers.shift => {
                        if let Some(focus) = self.focus {
                            self.item_click(focus, Click::Right);
                        }
                    }
                    VK_LEFT | VK_RIGHT => {
                        let delta = if vk == VK_LEFT { -SLIDER_STEP } else { SLIDER_STEP };
                        let on_slider = self
                            .focus
                            .and_then(|i| self.laid.hits.get(i))
                            .is_some_and(|h| matches!(h.target, HitTarget::Slider { .. }));
                        match self.focus {
                            Some(focus) if on_slider => self.activate(focus, None, delta),
                            _ => {
                                self.set_focus(controls::step_focus(self.focus, delta.signum() as i32, count));
                            }
                        }
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }
}
