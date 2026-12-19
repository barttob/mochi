//! Mochi Bar: rails along screen edges with left, centre and right zones of Bits, plus their popovers and tooltips.
//!
//! `Host` owns every Bar on every screen. It runs on the interface thread: services' events and commands come in
//! through its methods, and what users ask for (clicks, keys) goes out as `Outgoing` items, which the app collects
//! with `take_outgoing` after the Host wakes it. Window handlers never call back into the app directly. One Bar may
//! keep a gap for the Blob, which the app hands on to the Blob as a `Slot`. Items (`Node::Item`) in Bits' looks
//! answer on their own: clicks, resting the pointer (a peek beside them) and dragging go to their Bit's `item_*`.

pub mod geometry;

mod bar;
mod peek;
mod popover;
mod tooltip;

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::rc::{Rc, Weak};

use mochi_bits::resolve::Spec;
use mochi_bits::{Click, Response};
use mochi_core::command::{Action, Invocation, Outgoing};
use mochi_core::config::{BlobStyle, Config};
use mochi_core::events::{Event, Need};
use mochi_core::geometry::{Rect, Slot};
use mochi_core::time::LocaleNames;
use mochi_glaze::Theme;
use mochi_ui::{Node, controls};
use mochi_windows::composition::Compositor;
use mochi_windows::monitors;
use mochi_windows::paint::Painter;
use mochi_windows::window::{Waker, WindowEvent};

use bar::Bar;
use peek::{Peek, Place};
use popover::Popover;
use tooltip::Tooltip;

/// Which of the Host's windows an event is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Target {
    Bar(u32),
    Popover(u32),
    Peek(u32),
}

/// Where an item was clicked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Source {
    Bar { from_keyboard: bool },
    Popover,
    Peek,
}

/// The item the pointer rests on, of pill `pill` on Bar `bar`, shown in `owner` (that Bar or its popover).
struct Rest {
    owner: Target,
    bar: u32,
    pill: usize,
    key: String,
    place: Place,
}

/// Shared between the Host handle and its windows' handlers.
struct Shared {
    inner: RefCell<Inner>,
    /// Window events that arrived while `inner` was busy (a window call inside the Host sent one synchronously).
    pending: RefCell<VecDeque<(Target, WindowEvent)>>,
    out: RefCell<Vec<Outgoing>>,
    waker: Waker,
}

pub(crate) struct Env {
    pub compositor: Rc<Compositor>,
    pub painter: Rc<Painter>,
    shared: Weak<Shared>,
}

impl Env {
    fn emit(&self, item: Outgoing) {
        if let Some(shared) = self.shared.upgrade() {
            shared.out.borrow_mut().push(item);
            shared.waker.wake();
        }
    }

    /// A window handler that routes events to the Host.
    fn handler(&self, target: Target) -> impl FnMut(mochi_windows::window::Window, WindowEvent) + 'static {
        let shared = self.shared.clone();
        move |_, event| {
            if let Some(shared) = shared.upgrade() {
                Shared::window_event(&shared, target, event);
            }
        }
    }
}

struct Inner {
    env: Env,
    theme: Theme,
    locale: LocaleNames,
    config: Option<Config>,
    specs: BTreeMap<String, Spec>,
    notice: Option<String>,
    bars: Vec<Bar>,
    popover: Option<Popover>,
    tooltip: Option<Tooltip>,
    /// The item the pointer rests on, and the peek showing its `item_peek` (None when it has none).
    rest: Option<Rest>,
    peek: Option<Peek>,
    /// The last event of each kind, replayed to Bits created later.
    latest: HashMap<String, Event>,
    next_id: u32,
    /// The popover (Bar, pill, item) that just closed because its window lost focus, and when: a click on its own
    /// pill or item right after must not open it again.
    just_closed: Option<(u32, usize, Option<String>, std::time::Instant)>,
}

/// Every Bar, popover and tooltip. Cheap to clone.
#[derive(Clone)]
pub struct Host {
    shared: Rc<Shared>,
}

impl Host {
    pub fn new(compositor: Rc<Compositor>, painter: Rc<Painter>, waker: Waker) -> Self {
        let shared = Rc::new_cyclic(|weak: &Weak<Shared>| Shared {
            inner: RefCell::new(Inner {
                env: Env { compositor, painter, shared: weak.clone() },
                theme: Theme::default(),
                locale: LocaleNames::english(),
                config: None,
                specs: BTreeMap::new(),
                notice: None,
                bars: Vec::new(),
                popover: None,
                tooltip: None,
                rest: None,
                peek: None,
                latest: HashMap::new(),
                next_id: 1,
                just_closed: None,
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

    /// Shows the Bars `config` describes, with Bits made from `specs`, replacing any shown before.
    pub fn apply(&self, config: Config, specs: BTreeMap<String, Spec>, theme: Theme, locale: LocaleNames) {
        self.with(|inner| {
            inner.config = Some(config);
            inner.specs = specs;
            inner.theme = theme;
            inner.locale = locale;
            inner.rebuild();
        });
    }

    /// Screens were added, removed or rescaled: place every Bar again.
    pub fn screens_changed(&self) {
        self.with(Inner::rebuild);
    }

    pub fn set_theme(&self, theme: Theme) {
        self.with(|inner| {
            inner.theme = theme;
            inner.close_popover();
            inner.rebuild();
        });
    }

    /// A message shown as a warning pill on every Bar (a broken mochi.toml), or None to remove it.
    pub fn set_notice(&self, notice: Option<String>) {
        self.with(|inner| {
            if inner.notice != notice {
                inner.notice = notice;
                let (theme, notice) = (inner.theme.clone(), inner.notice.clone());
                for bar in &mut inner.bars {
                    bar.set_notice(&inner.env, &theme, notice.as_deref());
                }
            }
        });
    }

    /// Gives an event to every Bit and redraws what changed.
    pub fn event(&self, event: &Event) {
        self.with(|inner| {
            if let Some(key) = event.state_key() {
                inner.latest.insert(key, event.clone());
            }
            let theme = inner.theme.clone();
            let mut changed = Vec::new();
            for bar in &mut inner.bars {
                let pills = bar.event(&inner.env, &theme, event);
                changed.extend(pills.into_iter().map(|pill| (bar.id, pill)));
            }
            inner.refresh_popover();
            if inner.rest.as_ref().is_some_and(|r| changed.contains(&(r.bar, r.pill))) {
                inner.refresh_peek();
            }
        });
    }

    /// Handles `bar.focus` and `bit.<id>.*` for Bits on a Bar; returns false when it has nothing to do with them.
    pub fn command(&self, invocation: &Invocation) -> bool {
        self.with(|inner| inner.command(invocation))
    }

    /// The gap a visible Bar keeps for the Blob, if any.
    pub fn blob_slot(&self) -> Option<Slot> {
        self.with(|inner| inner.bars.iter().find_map(Bar::blob_slot))
    }

    /// Every service the Bits on visible Bars need.
    pub fn needs(&self) -> Vec<Need> {
        self.with(|inner| {
            let mut needs: Vec<Need> = inner.bars.iter().filter(|b| b.visible()).flat_map(Bar::needs).collect();
            needs.dedup();
            needs
        })
    }

    /// Whether a Bit on a Bar is in a focus session's focus phase.
    pub fn focusing(&self) -> bool {
        self.with(|inner| inner.bars.iter().any(Bar::focusing))
    }

    /// The services Bit `id` needs (to send it `ServiceCommand::Refresh`).
    pub fn needs_of(&self, id: &str) -> Vec<Need> {
        self.with(|inner| inner.bars.iter().flat_map(|b| b.needs_of(id)).collect())
    }

    pub fn take_outgoing(&self) -> Vec<Outgoing> {
        std::mem::take(&mut self.shared.out.borrow_mut())
    }

    /// Closes everything.
    pub fn close(&self) {
        self.with(|inner| {
            inner.close_popover();
            inner.end_rest();
            inner.tooltip = None;
            inner.bars.clear();
        });
    }
}

impl Shared {
    fn window_event(shared: &Rc<Shared>, target: Target, event: WindowEvent) {
        match shared.inner.try_borrow_mut() {
            Ok(mut inner) => inner.window_event(target, event),
            Err(_) => {
                shared.pending.borrow_mut().push_back((target, event));
                return;
            }
        }
        Shared::drain(shared);
    }

    fn drain(shared: &Rc<Shared>) {
        loop {
            let Some((target, event)) = shared.pending.borrow_mut().pop_front() else { break };
            let Ok(mut inner) = shared.inner.try_borrow_mut() else { break };
            inner.window_event(target, event);
        }
    }
}

impl Inner {
    fn fresh_id(&mut self) -> u32 {
        self.next_id += 1;
        self.next_id
    }

    fn rebuild(&mut self) {
        self.close_popover();
        self.end_rest();
        self.tooltip = None;
        self.bars.clear();
        let Some(config) = self.config.clone() else { return };
        let monitors = monitors::all();
        // The Blob's gap: on the main screen only, and as good as none when the Blob hides at rest.
        let gap = match config.blob.style {
            BlobStyle::Hidden => 0.0,
            BlobStyle::Pill | BlobStyle::Notch => *config.blob.width.get_ref(),
        };
        for bar_config in config.bar.values() {
            let screens: Vec<_> = match bar_config.screens {
                mochi_core::config::Screens::All => monitors.iter().collect(),
                mochi_core::config::Screens::Main => monitors.iter().take(1).collect(),
            };
            for (index, monitor) in screens.into_iter().enumerate() {
                let id = self.fresh_id();
                let blob = (index == 0).then_some(gap);
                match Bar::new(
                    &self.env,
                    id,
                    monitor.clone(),
                    bar_config.clone(),
                    blob,
                    &self.specs,
                    &self.theme,
                    &self.locale,
                ) {
                    Ok(mut bar) => {
                        for event in self.latest.values() {
                            bar.event(&self.env, &self.theme, event);
                        }
                        bar.set_notice(&self.env, &self.theme, self.notice.as_deref());
                        self.bars.push(bar);
                    }
                    Err(error) => eprintln!("mochi: bar on {}: {error}", monitor.name),
                }
            }
        }
        self.env.emit(Outgoing::Rearranged);
    }

    fn bar_index(&self, id: u32) -> Option<usize> {
        self.bars.iter().position(|b| b.id == id)
    }

    fn command(&mut self, invocation: &Invocation) -> bool {
        if invocation.name == "bar.focus" {
            if let Some(bar) = self.bars.first_mut() {
                bar.take_focus(&self.env, &self.theme);
            }
            return true;
        }
        let Some((id, name)) = invocation.name.strip_prefix("bit.").and_then(|rest| rest.rsplit_once('.')) else {
            return false;
        };
        match name {
            "open" => {
                // Prefer the Bar with keyboard focus, then the main screen's.
                let found = self
                    .bars
                    .iter()
                    .enumerate()
                    .find(|(_, b)| b.has_focus())
                    .map(|(i, _)| i)
                    .into_iter()
                    .chain(0..self.bars.len())
                    .find_map(|i| self.bars[i].pill_of(id).map(|p| (i, p)));
                let Some((bar, pill)) = found else { return false };
                self.toggle_popover(bar, pill, None, None, false);
                true
            }
            "refresh" => false,
            _ => {
                let theme = self.theme.clone();
                let mut found = false;
                for bar in &mut self.bars {
                    found |= bar.bit_command(&self.env, &theme, id, name, invocation.arg.as_deref());
                }
                self.refresh_popover();
                found
            }
        }
    }

    /// Opens the open look of pill `pill` on Bar `bar`, or with `item`, the look of that item at that place on
    /// screen (running `fetch` as it opens); closes it instead when it is showing.
    fn toggle_popover(
        &mut self,
        bar: usize,
        pill: usize,
        item: Option<(String, Rect)>,
        fetch: Option<Action>,
        from_keyboard: bool,
    ) {
        let bar_id = self.bars[bar].id;
        let key = item.as_ref().map(|(key, _)| key.clone());
        if let Some(open) = &self.popover
            && open.bar == bar_id
            && open.pill == pill
            && open.item == key
        {
            self.close_popover();
            return;
        }
        if let Some((b, p, k, at)) = &self.just_closed
            && *b == bar_id
            && *p == pill
            && *k == key
            && at.elapsed().as_millis() < 300
        {
            // The click that took focus from the popover was on its own pill or item: that click meant "close".
            self.just_closed = None;
            return;
        }
        self.close_popover();
        self.end_rest();
        self.tooltip = None;
        let (content, anchor, monitor, edge) = match item {
            None => {
                self.bars[bar].opening(&self.env, pill);
                let Some(look) = self.bars[bar].open_look(pill) else { return };
                look
            }
            Some((key, anchor)) => {
                if let Some(fetch) = fetch {
                    self.env.emit(Outgoing::Action(fetch));
                }
                let b = &self.bars[bar];
                let Some(content) = b.bit(pill).and_then(|bit| bit.item_look(&key)) else { return };
                (content, anchor, b.monitor.clone(), b.config.edge)
            }
        };
        let id = self.fresh_id();
        match Popover::open(&self.env, id, bar_id, pill, key, &content, anchor, &monitor, edge, &self.theme) {
            Ok(popover) => {
                let mut popover = popover;
                popover.return_to_bar = from_keyboard;
                self.popover = Some(popover);
            }
            Err(error) => eprintln!("mochi: popover: {error}"),
        }
    }

    fn close_popover(&mut self) {
        if let Some(popover) = self.popover.take()
            && self.rest.as_ref().is_some_and(|r| r.owner == Target::Popover(popover.id))
        {
            self.end_rest();
        }
    }

    /// The popover closed itself: Escape, a control that leaves, or (`lost_focus`) a click elsewhere.
    fn popover_closed(&mut self, lost_focus: bool) {
        let Some(popover) = self.popover.as_ref() else { return };
        let (bar, pill, item, return_to_bar) = (popover.bar, popover.pill, popover.item.clone(), popover.return_to_bar);
        self.close_popover();
        if lost_focus {
            self.just_closed = Some((bar, pill, item, std::time::Instant::now()));
        }
        if return_to_bar && let Some(bar) = self.bars.iter_mut().find(|b| b.id == bar) {
            bar.take_focus(&self.env, &self.theme);
        }
    }

    fn refresh_popover(&mut self) {
        let Some(popover) = &mut self.popover else { return };
        let Some(bar) = self.bars.iter().find(|b| b.id == popover.bar) else {
            self.popover = None;
            return;
        };
        let content = match &popover.item {
            Some(key) => bar.bit(popover.pill).and_then(|bit| bit.item_look(key)),
            None => bar.open_look(popover.pill).map(|(content, ..)| content),
        };
        match content {
            Some(content) => {
                if let Err(error) = popover.set_content(&self.env, &content, &self.theme) {
                    eprintln!("mochi: popover: {error}");
                }
            }
            None => self.close_popover(),
        }
    }

    /// What a click on item `key` of pill `pill` on Bar `bar`, at `anchor` on screen, does: whatever its Bit says.
    fn item(&mut self, bar: u32, pill: usize, key: &str, click: Click, anchor: Rect, source: Source) {
        let Some(index) = self.bar_index(bar) else { return };
        let Some(bit) = self.bars[index].bit(pill) else { return };
        let response = bit.item_click(key, click);
        self.end_rest();
        if let Some(tooltip) = &self.tooltip {
            tooltip.hide();
        }
        let from_keyboard = matches!(source, Source::Bar { from_keyboard: true });
        match response {
            Response::Nothing => {}
            Response::Do(action) => {
                if source == Source::Popover && !controls::keeps_open(&action) {
                    self.popover_closed(false);
                }
                self.env.emit(Outgoing::Action(action));
            }
            // Inside a popover, its content changes to the look asked for.
            Response::ToggleOpen if source == Source::Popover => {
                if let Some(popover) = &mut self.popover {
                    popover.item = None;
                }
                self.refresh_popover();
            }
            Response::OpenItem { key, fetch } if source == Source::Popover => {
                if let Some(fetch) = fetch {
                    self.env.emit(Outgoing::Action(fetch));
                }
                if let Some(popover) = &mut self.popover {
                    popover.item = Some(key);
                }
                self.refresh_popover();
            }
            Response::ToggleOpen => self.toggle_popover(index, pill, None, None, from_keyboard),
            Response::OpenItem { key, fetch } => {
                self.toggle_popover(index, pill, Some((key, anchor)), fetch, from_keyboard)
            }
        }
    }

    /// The pointer came to rest on item `key` of pill `pill` on Bar `bar`, shown in `owner` at `anchor`: its Bit
    /// hears about it, and its peek opens beside it.
    fn rest_on(&mut self, owner: Target, bar: u32, pill: usize, key: String, anchor: Rect) {
        if let Some(rest) = &self.rest
            && rest.owner == owner
            && rest.pill == pill
            && rest.key == key
        {
            if let Some(peek) = &self.peek {
                peek.leaving(false);
            }
            return;
        }
        self.leave_rest();
        if let Some(tooltip) = &self.tooltip {
            tooltip.hide();
        }
        let Some(index) = self.bar_index(bar) else { return };
        let b = &self.bars[index];
        let Some(bit) = b.bit(pill) else { return };
        if let Some(action) = bit.item_hover(&key, true) {
            self.env.emit(Outgoing::Action(action));
        }
        let content = bit.item_peek(&key);
        let place = match (owner, &self.popover) {
            (Target::Popover(_), Some(popover)) => Place::Beside { anchor, owner: popover.rect() },
            _ => Place::Bar { anchor, edge: b.config.edge },
        };
        let monitor = b.monitor.clone();
        match content {
            Some(content) => self.show_peek(&content, &place, &monitor),
            None => self.peek = None,
        }
        if let Some(peek) = &self.peek {
            peek.leaving(false);
        }
        self.rest = Some(Rest { owner, bar, pill, key, place });
    }

    fn show_peek(&mut self, content: &Node, place: &Place, monitor: &mochi_windows::monitors::Monitor) {
        let reveal = self.peek.is_none();
        if reveal {
            let id = self.fresh_id();
            match Peek::new(&self.env, id) {
                Ok(peek) => self.peek = Some(peek),
                Err(error) => {
                    eprintln!("mochi: peek: {error}");
                    return;
                }
            }
        }
        let Some(peek) = &mut self.peek else { return };
        if let Err(error) = peek.show(&self.env, content, place, monitor, &self.theme, reveal) {
            eprintln!("mochi: peek: {error}");
        }
    }

    /// Shows the resting item's peek again after its Bit changed: moved with its item, or closed when the item or
    /// its peek went away.
    fn refresh_peek(&mut self) {
        let Some(rest) = &self.rest else { return };
        if self.peek.is_none() {
            return;
        }
        let Some(bar) = self.bars.iter().find(|b| b.id == rest.bar) else { return self.end_rest() };
        let place = match (&rest.place, rest.owner) {
            (Place::Bar { edge, .. }, Target::Bar(_)) => match bar.item_anchor(rest.pill, &rest.key) {
                Some(anchor) => Place::Bar { anchor, edge: *edge },
                None => return self.end_rest(),
            },
            (place, _) => place.clone(),
        };
        let Some(content) = bar.bit(rest.pill).and_then(|bit| bit.item_peek(&rest.key)) else {
            return self.end_rest();
        };
        let monitor = bar.monitor.clone();
        self.show_peek(&content, &place, &monitor);
        if let Some(rest) = &mut self.rest {
            rest.place = place;
        }
    }

    /// The pointer moved in `owner` onto item (pill, key, where on screen) or off items: another item takes the
    /// rest at once; leaving starts the peek's countdown.
    fn pointer(&mut self, owner: Target, bar: u32, item: Option<(usize, String, Rect)>) {
        let Some(rest) = &self.rest else { return };
        if rest.owner != owner {
            return;
        }
        match item {
            Some((pill, key, _)) if pill == rest.pill && key == rest.key => {
                if let Some(peek) = &self.peek {
                    peek.leaving(false);
                }
            }
            Some((pill, key, anchor)) => self.rest_on(owner, bar, pill, key, anchor),
            None => match &self.peek {
                Some(peek) => peek.leaving(true),
                None => self.end_rest(),
            },
        }
    }

    /// Whether the pointer is still on the resting item or its peek.
    fn still_resting(&self) -> bool {
        let Some(rest) = &self.rest else { return false };
        if self.peek.as_ref().is_some_and(|p| p.inside) {
            return true;
        }
        match rest.owner {
            Target::Bar(id) => self
                .bars
                .iter()
                .find(|b| b.id == id)
                .and_then(Bar::hovered_item)
                .is_some_and(|(pill, key)| pill == rest.pill && key == rest.key),
            Target::Popover(id) => self
                .popover
                .as_ref()
                .filter(|p| p.id == id)
                .and_then(Popover::hovered_item)
                .is_some_and(|key| key == rest.key),
            Target::Peek(_) => false,
        }
    }

    /// The rest ends: its Bit hears the pointer left; the peek stays for the caller to reuse or close.
    fn leave_rest(&mut self) {
        let Some(rest) = self.rest.take() else { return };
        if let Some(bit) = self.bars.iter().find(|b| b.id == rest.bar).and_then(|b| b.bit(rest.pill))
            && let Some(action) = bit.item_hover(&rest.key, false)
        {
            self.env.emit(Outgoing::Action(action));
        }
    }

    fn end_rest(&mut self) {
        self.leave_rest();
        self.peek = None;
    }

    fn window_event(&mut self, target: Target, event: WindowEvent) {
        match target {
            Target::Bar(id) => {
                let Some(index) = self.bar_index(id) else { return };
                let theme = self.theme.clone();
                let request = self.bars[index].window_event(&self.env, &theme, event);
                self.bar_request(index, request);
            }
            Target::Popover(id) => {
                let Some(popover) = self.popover.as_mut().filter(|p| p.id == id) else { return };
                let (bar, pill) = (popover.bar, popover.pill);
                match popover.window_event(&self.env, &self.theme, event) {
                    popover::Request::Nothing => {}
                    popover::Request::Close { lost_focus } => self.popover_closed(lost_focus),
                    popover::Request::Item { key, click, anchor } => {
                        self.item(bar, pill, &key, click, anchor, Source::Popover)
                    }
                    popover::Request::Rest { key, anchor } => self.rest_on(target, bar, pill, key, anchor),
                    popover::Request::Pointer(item) => {
                        self.pointer(target, bar, item.map(|(key, anchor)| (pill, key, anchor)))
                    }
                }
            }
            Target::Peek(id) => {
                let Some(peek) = self.peek.as_mut().filter(|p| p.id == id) else { return };
                match peek.window_event(&self.env, &self.theme, event) {
                    peek::Request::Nothing => {}
                    peek::Request::Inside => peek.leaving(false),
                    peek::Request::Left => peek.leaving(true),
                    peek::Request::Elapsed if self.still_resting() => {}
                    peek::Request::Elapsed => self.end_rest(),
                    peek::Request::Run(action) => {
                        self.end_rest();
                        if !controls::keeps_open(&action) {
                            self.close_popover();
                        }
                        self.env.emit(Outgoing::Action(action));
                    }
                    peek::Request::Item { key, click, anchor } => {
                        let Some((bar, pill)) = self.rest.as_ref().map(|r| (r.bar, r.pill)) else { return };
                        self.item(bar, pill, &key, click, anchor, Source::Peek);
                    }
                }
            }
        }
    }

    fn bar_request(&mut self, index: usize, request: bar::Request) {
        let bar = self.bars[index].id;
        match request {
            bar::Request::Nothing => {}
            bar::Request::Toggle { pill, from_keyboard } => self.toggle_popover(index, pill, None, None, from_keyboard),
            bar::Request::Item { pill, key, click, anchor, from_keyboard } => {
                self.item(bar, pill, &key, click, anchor, Source::Bar { from_keyboard })
            }
            // Like tooltips, peeks wait while a popover is open.
            bar::Request::Rest { .. } if self.popover.is_some() => {}
            bar::Request::Rest { pill, key, anchor } => self.rest_on(Target::Bar(bar), bar, pill, key, anchor),
            bar::Request::Pointer(item) => {
                if let Some(tooltip) = &self.tooltip {
                    tooltip.hide();
                }
                self.pointer(Target::Bar(bar), bar, item);
            }
            bar::Request::Quiet => {
                if let Some(tooltip) = &self.tooltip {
                    tooltip.hide();
                }
                self.end_rest();
            }
            bar::Request::Tooltip(Some((text, anchor))) => {
                if self.popover.is_some() {
                    return;
                }
                let bar = &self.bars[index];
                let (monitor, edge) = (bar.monitor.clone(), bar.config.edge);
                if self.tooltip.is_none() {
                    match Tooltip::new(&self.env) {
                        Ok(t) => self.tooltip = Some(t),
                        Err(error) => eprintln!("mochi: tooltip: {error}"),
                    }
                }
                if let Some(tooltip) = &mut self.tooltip
                    && let Err(error) = tooltip.show(&self.env, &text, anchor, &monitor, edge, &self.theme)
                {
                    eprintln!("mochi: tooltip: {error}");
                }
            }
            bar::Request::Tooltip(None) => {
                if let Some(tooltip) = &mut self.tooltip {
                    tooltip.hide();
                }
            }
        }
    }
}
