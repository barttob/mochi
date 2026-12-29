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
use mochi_bits::{Bit, Click, Response};
use mochi_core::command::{Action, Invocation, Outgoing};
use mochi_core::config::Config;
use mochi_core::events::{Event, Need};
use mochi_core::geometry::{Rect, Slot};
use mochi_core::time::LocaleNames;
use mochi_glaze::Theme;
use mochi_ui::{Node, controls};
use mochi_windows::composition::Compositor;
use mochi_windows::monitors;
use mochi_windows::paint::Painter;
use mochi_windows::toplevel::WindowId;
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
    /// The picture of a popover that has closed.
    Leaving(u32),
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
    /// A popover opened or closed: the app asks for needs again.
    fn needs_changed(&self) {
        if let Some(shared) = self.shared.upgrade() {
            shared.waker.wake();
        }
    }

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
    /// The screens a fullscreen app covers; their Bars hide.
    covered: Vec<Rect>,
    popover: Option<Popover>,
    /// The popover closed last, while its panel shrinks back into its pill.
    leaving: Option<Popover>,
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
                covered: Vec::new(),
                popover: None,
                leaving: None,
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

    /// A fullscreen app covers these screens now, and no others: their Bars, and the Blob with its Bar, hide.
    pub fn set_covered(&self, screens: Vec<Rect>) {
        self.with(|inner| {
            if inner.covered == screens {
                return;
            }
            inner.covered = screens;
            for index in 0..inner.bars.len() {
                let hide = inner.covered.contains(&inner.bars[index].monitor.rect);
                let request = inner.bars[index].hide(&inner.env, hide);
                inner.bar_request(index, request);
            }
        });
    }

    /// Screens were added, removed or rescaled: place every Bar again.
    pub fn screens_changed(&self) {
        self.with(Inner::rebuild);
    }

    /// Makes the Bars again when Explorer has lost them or their space, as when it starts again.
    pub fn keep_space(&self) {
        self.with(|inner| {
            let monitors = monitors::all();
            let work = |bar: &Bar| monitors.iter().find(|m| m.name == bar.monitor.name).map(|m| m.work);
            if inner.bars.iter().any(|bar| work(bar).is_some_and(|work| bar.lost_space(work))) {
                inner.rebuild();
            }
        });
    }

    pub fn set_theme(&self, theme: Theme) {
        self.with(|inner| {
            inner.theme = theme;
            // Dark mode is a switch in the Panel, which stays open.
            let open = inner.popover.as_ref().filter(|p| p.item.is_none()).and_then(|p| {
                let bar = inner.bars.iter().position(|bar| bar.id == p.bar)?;
                Some((bar, p.pill, p.return_to_bar))
            });
            inner.rebuild();
            if let Some((bar, pill, return_to_bar)) = open
                && inner.bars.get(bar).is_some_and(|bar| bar.bit(pill).is_some())
            {
                inner.toggle_popover(bar, pill, None, None, return_to_bar);
            }
        });
    }

    /// A message shown as a warning pill on every Bar (a broken mochi.toml), or None to remove it.
    pub fn set_notice(&self, notice: Option<String>) {
        self.with(|inner| {
            if inner.notice != notice {
                // The notice shifts pill indices. Release overlays while their original Bits still own them.
                inner.drop_popover();
                inner.end_rest();
                inner.tooltip = None;
                inner.just_closed = None;
                inner.notice = notice;
                for bar in &mut inner.bars {
                    bar.set_notice(&inner.env, &inner.theme, inner.notice.as_deref());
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
            for index in 0..inner.bars.len() {
                if inner.bars[index].event(&inner.env, &inner.theme, event) {
                    inner.refresh_overlays(index);
                }
            }
        });
    }

    /// Handles `bar.focus` and `bit.<id>.*` for Bits on a Bar; returns false when it has nothing to do with them.
    pub fn command(&self, invocation: &Invocation) -> bool {
        self.with(|inner| inner.command(invocation))
    }

    /// Whether Bit `id` is on a Bar.
    pub fn has(&self, id: &str) -> bool {
        self.with(|inner| inner.bars.iter().any(|bar| bar.pill_of(id).is_some()))
    }

    /// Keeps every Bar below the Blob's window.
    pub fn keep_below(&self, blob: Option<WindowId>) {
        self.with(|inner| inner.bars.iter().for_each(|bar| bar.keep_below(blob)));
    }

    /// The gap a visible Bar keeps for the Blob, if any.
    pub fn blob_slot(&self) -> Option<Slot> {
        self.with(|inner| inner.bars.iter().find_map(Bar::blob_slot))
    }

    /// Every service the Bits on visible Bars need.
    pub fn needs(&self) -> Vec<Need> {
        self.with(|inner| {
            let mut needs: Vec<Need> = inner.bars.iter().filter(|b| b.visible()).flat_map(Bar::needs).collect();
            if let Some(popover) = &inner.popover
                && let Some(bit) = inner.bars.iter().find(|b| b.id == popover.bar).and_then(|b| b.bit(popover.pill))
            {
                needs.extend(bit.open_needs());
            }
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
            inner.drop_popover();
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
    fn fresh_id(next: &mut u32) -> u32 {
        *next += 1;
        *next
    }

    fn rebuild(&mut self) {
        self.drop_popover();
        self.end_rest();
        self.tooltip = None;
        self.bars.clear();
        let Some(config) = &self.config else { return };
        let monitors = monitors::all();
        for (name, bar_config) in &config.bar {
            let screens: Vec<_> = match bar_config.screens {
                mochi_core::config::Screens::All => monitors.iter().collect(),
                mochi_core::config::Screens::Main => monitors.iter().take(1).collect(),
            };
            for (index, monitor) in screens.into_iter().enumerate() {
                let id = Self::fresh_id(&mut self.next_id);
                let blob = (index == 0).then_some(&config.blob);
                match Bar::new(
                    &self.env,
                    id,
                    monitor.clone(),
                    bar_config.clone(),
                    name,
                    &config.glaze,
                    blob,
                    &self.specs,
                    &self.theme,
                    &self.locale,
                ) {
                    Ok(mut bar) => {
                        bar.catch_up(&self.env, &self.theme, &self.latest);
                        bar.set_notice(&self.env, &self.theme, self.notice.as_deref());
                        bar.hide(&self.env, self.covered.contains(&monitor.rect));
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

    /// Prefer the focused Bar, including one whose popover borrowed focus, then the main screen.
    fn target_bar(&self, eligible: impl Fn(&Bar) -> bool) -> Option<usize> {
        let open = self.popover.as_ref().map(|p| p.bar);
        self.bars
            .iter()
            .enumerate()
            .filter(|(_, b)| b.visible() && eligible(b))
            .min_by_key(|(_, b)| (!b.has_focus(), Some(b.id) != open, !b.monitor.primary))
            .map(|(i, _)| i)
    }

    fn command(&mut self, invocation: &Invocation) -> bool {
        if invocation.name == "bar.focus" {
            if let Some(index) = self.target_bar(Bar::can_focus) {
                let resume = self.popover.as_ref().is_some_and(|p| p.return_to_bar && p.bar == self.bars[index].id);
                self.close_popover();
                self.end_rest();
                self.tooltip = None;
                self.bars[index].take_focus(&self.env, &self.theme, resume);
            }
            return true;
        }
        let Some((id, name)) = invocation.name.strip_prefix("bit.").and_then(|rest| rest.rsplit_once('.')) else {
            return false;
        };
        match name {
            "open" => {
                let Some(bar) = self.target_bar(|b| b.pill_of(id).is_some()) else { return false };
                let Some(pill) = self.bars[bar].pill_of(id) else { return false };
                self.toggle_popover(bar, pill, None, None, self.bars[bar].has_focus());
                true
            }
            "refresh" => false,
            _ => {
                let mut found = false;
                for index in 0..self.bars.len() {
                    if self.bars[index].bit_command(&self.env, &self.theme, id, name, invocation.arg.as_deref()) {
                        found = true;
                        self.refresh_overlays(index);
                    }
                }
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
        item: Option<(String, Rect, Option<&str>)>,
        fetch: Option<Action>,
        from_keyboard: bool,
    ) {
        let bar_id = self.bars[bar].id;
        let key = item.as_ref().map(|(key, ..)| key);
        if let Some(open) = &self.popover
            && open.bar == bar_id
            && open.pill == pill
            && open.item.as_ref() == key
        {
            self.popover_closed(false);
            return;
        }
        if let Some((b, p, k, at)) = &self.just_closed
            && *b == bar_id
            && *p == pill
            && k.as_ref() == key
            && at.elapsed().as_millis() < 300
        {
            // The click that took focus from the popover was on its own pill or item: that click meant "close".
            self.just_closed = None;
            return;
        }
        self.close_popover();
        self.end_rest();
        self.tooltip = None;
        let (content, anchor, key, anchor_item) = match item {
            None => {
                self.bars[bar].opening(&self.env, pill);
                let b = &self.bars[bar];
                let Some(content) = b.bit(pill).and_then(|bit| bit.open()) else { return };
                (content, b.screen_rect(pill), None, None)
            }
            Some((key, anchor, anchor_item)) => {
                if let Some(fetch) = fetch {
                    self.env.emit(Outgoing::Action(fetch));
                }
                let Some(content) = self.bars[bar].bit(pill).and_then(|bit| bit.item_look(&key)) else { return };
                (content, anchor, Some(key), anchor_item)
            }
        };
        let id = Self::fresh_id(&mut self.next_id);
        let b = &self.bars[bar];
        let theme = b.pill_theme(pill, &self.theme);
        let name = b.bit(pill).map(Bit::title).unwrap_or_default();
        let edge = b.config.edge;
        match Popover::open(&self.env, id, bar_id, pill, key, name, &content, anchor, &b.monitor, edge, theme) {
            Ok(mut popover) => {
                popover.anchor_item = anchor_item.map(str::to_owned);
                popover.return_to_bar = from_keyboard;
                self.popover = Some(popover);
                self.env.needs_changed();
            }
            Err(error) => eprintln!("mochi: popover: {error}"),
        }
    }

    /// Closes the popover, whose panel shrinks back into its pill.
    fn close_popover(&mut self) {
        let Some(mut popover) = self.take_popover() else { return };
        if self.theme.motion {
            match popover.leave(&self.env, &self.theme) {
                Ok(()) => self.leaving = Some(popover),
                Err(error) => eprintln!("mochi: popover: {error}"),
            }
        }
    }

    /// Takes the popover away at once, as when its Bar goes too.
    fn drop_popover(&mut self) {
        self.take_popover();
        self.leaving = None;
    }

    fn take_popover(&mut self) -> Option<Popover> {
        let popover = self.popover.take()?;
        self.env.needs_changed();
        if self.rest.as_ref().is_some_and(|r| r.owner == Target::Popover(popover.id)) {
            self.end_rest();
        }
        Some(popover)
    }

    /// The popover closed itself: Escape, a control that leaves, or (`lost_focus`) a click elsewhere.
    fn popover_closed(&mut self, lost_focus: bool) {
        let Some(popover) = self.popover.as_ref() else { return };
        let (bar, pill, item, return_to_bar) = (popover.bar, popover.pill, popover.item.clone(), popover.return_to_bar);
        self.close_popover();
        if lost_focus {
            self.just_closed = Some((bar, pill, item, std::time::Instant::now()));
        }
        // Never steal focus back after the user switched to another window.
        if !lost_focus
            && return_to_bar
            && let Some(bar) = self.bars.iter_mut().find(|b| b.id == bar && b.can_focus())
        {
            bar.take_focus(&self.env, &self.theme, true);
        }
    }

    /// A neighbouring pill can move an overlay's anchor even when its own Bit did not change.
    fn refresh_overlays(&mut self, index: usize) {
        let bar = self.bars[index].id;
        if self.popover.as_ref().is_some_and(|p| p.bar == bar) {
            self.refresh_popover();
        }
        if self.rest.as_ref().is_some_and(|r| r.bar == bar) {
            self.refresh_peek();
        }
        if self.tooltip.as_ref().is_some_and(|t| t.owner == Some(bar)) {
            let tooltip = self.bars[index].hovered_tooltip();
            self.bar_request(index, bar::Request::Tooltip(tooltip));
        }
    }

    fn refresh_popover(&mut self) {
        let Some(popover) = &mut self.popover else { return };
        let Some(bar) = self.bars.iter().find(|b| b.id == popover.bar) else {
            self.popover = None;
            self.env.needs_changed();
            return;
        };
        if let Some(key) = &popover.anchor_item {
            let Some(anchor) = bar.item_anchor(popover.pill, key) else { return self.popover_closed(false) };
            popover.anchor = anchor;
        } else if popover.item.is_none() {
            popover.anchor = bar.screen_rect(popover.pill);
        }
        let content = bar.bit(popover.pill).and_then(|bit| match &popover.item {
            Some(key) => bit.item_look(key),
            None => bit.open(),
        });
        match content {
            Some(content) => {
                let theme = bar.pill_theme(popover.pill, &self.theme);
                if let Err(error) = popover.set_content(&self.env, &content, theme) {
                    eprintln!("mochi: popover: {error}");
                }
            }
            None => self.popover_closed(false),
        }
    }

    /// What a click on item `key` of pill `pill` on Bar `bar`, at `anchor` on screen, does: whatever its Bit says.
    fn item(&mut self, bar: u32, pill: usize, key: &str, click: Click, anchor: Rect, source: Source) {
        let Some(index) = self.bar_index(bar) else { return };
        let Some(bit) = self.bars[index].bit(pill) else { return };
        let response = bit.item_click(key, click);
        self.end_rest();
        if let Some(tooltip) = &mut self.tooltip {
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
            Response::OpenItem { key: look, fetch } => {
                let anchor_item = matches!(source, Source::Bar { .. }).then_some(key);
                self.toggle_popover(index, pill, Some((look, anchor, anchor_item)), fetch, from_keyboard)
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
        if let Some(tooltip) = &mut self.tooltip {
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
        match content {
            Some(content) => self.show_peek(&content, &place, index, pill),
            None => self.peek = None,
        }
        if let Some(peek) = &self.peek {
            peek.leaving(false);
        }
        self.rest = Some(Rest { owner, bar, pill, key });
    }

    fn show_peek(&mut self, content: &Node, place: &Place, index: usize, pill: usize) {
        let reveal = self.peek.is_none();
        if reveal {
            let id = Self::fresh_id(&mut self.next_id);
            match Peek::new(&self.env, id) {
                Ok(peek) => self.peek = Some(peek),
                Err(error) => {
                    eprintln!("mochi: peek: {error}");
                    return;
                }
            }
        }
        let Some(peek) = &mut self.peek else { return };
        let bar = &self.bars[index];
        let theme = bar.pill_theme(pill, &self.theme);
        if let Err(error) = peek.show(&self.env, content, place, &bar.monitor, theme, reveal) {
            eprintln!("mochi: peek: {error}");
        }
    }

    /// Shows the resting item's peek again after its Bit changed: moved with its item, or closed when the item or
    /// its peek went away.
    fn refresh_peek(&mut self) {
        let Some(rest) = &self.rest else { return };
        if !self.still_resting() {
            // Honour the grace period while the pointer crosses the gap.
            return self.pointer(rest.owner, rest.bar, None);
        }
        let Some(index) = self.bar_index(rest.bar) else { return self.end_rest() };
        let bar = &self.bars[index];
        let place = match rest.owner {
            Target::Bar(_) => {
                let Some(anchor) = bar.item_anchor(rest.pill, &rest.key) else { return self.end_rest() };
                Place::Bar { anchor, edge: bar.config.edge }
            }
            Target::Popover(_) => {
                let Some(p) = &self.popover else { return self.end_rest() };
                let Some(anchor) = p.item_anchor(&rest.key) else { return self.end_rest() };
                Place::Beside { anchor, owner: p.rect() }
            }
            Target::Leaving(_) | Target::Peek(_) => return,
        };
        let Some(content) = bar.bit(rest.pill).and_then(|bit| bit.item_peek(&rest.key)) else {
            // A tray icon may supply its own popup. Keep forwarding hover until the pointer leaves.
            self.peek = None;
            return;
        };
        self.show_peek(&content, &place, index, rest.pill);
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
        if self.peek.as_ref().is_some_and(Peek::inside) {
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
            Target::Leaving(_) | Target::Peek(_) => false,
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
                let request = self.bars[index].window_event(&self.env, &self.theme, event);
                self.bar_request(index, request);
            }
            Target::Popover(id) => {
                if matches!(event, WindowEvent::Key { .. } | WindowEvent::Wheel { .. })
                    && self.rest.as_ref().is_some_and(|r| r.owner == target)
                {
                    self.end_rest();
                }
                let Some(popover) = self.popover.as_mut().filter(|p| p.id == id) else { return };
                let (bar, pill) = (popover.bar, popover.pill);
                let Some(owner) = self.bars.iter().find(|b| b.id == bar) else { return };
                match popover.window_event(&self.env, owner.pill_theme(pill, &self.theme), event) {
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
            Target::Leaving(id) => {
                if event == WindowEvent::Timer(popover::GONE_TIMER) && self.leaving.as_ref().is_some_and(|p| p.id == id)
                {
                    self.leaving = None;
                }
            }
            Target::Peek(id) => {
                let Some(peek) = self.peek.as_mut().filter(|p| p.id == id) else { return };
                let Some(rest) = &self.rest else { return };
                let Some(owner) = self.bars.iter().find(|b| b.id == rest.bar) else { return };
                match peek.window_event(&self.env, owner.pill_theme(rest.pill, &self.theme), event) {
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
                        self.item(rest.bar, rest.pill, &key, click, anchor, Source::Peek);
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
                self.hide_tooltip(bar);
                self.pointer(Target::Bar(bar), bar, item);
            }
            bar::Request::Quiet => {
                self.hide_tooltip(bar);
                self.end_rest();
            }
            bar::Request::Repositioned => self.refresh_overlays(index),
            bar::Request::Hidden => {
                self.hide_tooltip(bar);
                if self.rest.as_ref().is_some_and(|r| r.bar == bar) {
                    self.end_rest();
                }
                if self.popover.as_ref().or(self.leaving.as_ref()).is_some_and(|p| p.bar == bar) {
                    self.drop_popover();
                }
            }
            bar::Request::Tooltip(Some((pill, text))) => {
                if self.popover.is_some() {
                    return;
                }
                self.end_rest();
                let bar = &self.bars[index];
                if self.tooltip.is_none() {
                    match Tooltip::new(&self.env) {
                        Ok(t) => self.tooltip = Some(t),
                        Err(error) => eprintln!("mochi: tooltip: {error}"),
                    }
                }
                if let Some(tooltip) = &mut self.tooltip {
                    tooltip.owner = Some(bar.id);
                    let theme = bar.pill_theme(pill, &self.theme);
                    let anchor = bar.screen_rect(pill);
                    if let Err(error) = tooltip.show(&self.env, &text, anchor, &bar.monitor, bar.config.edge, theme) {
                        tooltip.hide();
                        eprintln!("mochi: tooltip: {error}");
                    }
                }
            }
            bar::Request::Tooltip(None) => self.hide_tooltip(bar),
        }
    }

    fn hide_tooltip(&mut self, bar: u32) {
        if let Some(tooltip) = &mut self.tooltip
            && tooltip.owner == Some(bar)
        {
            tooltip.hide();
        }
    }
}
