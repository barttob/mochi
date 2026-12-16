//! Mochi Bar: rails along screen edges with left, centre and right zones of Bits, plus their popovers and tooltips.
//!
//! `Host` owns every Bar on every screen. It runs on the interface thread: services' events and commands come in
//! through its methods, and what users ask for (clicks, keys) goes out as `Outgoing` items, which the app collects
//! with `take_outgoing` after the Host wakes it. Window handlers never call back into the app directly. One Bar may
//! keep a gap for the Blob, which the app hands on to the Blob as a `Slot`.

pub mod geometry;

mod bar;
mod popover;
mod tooltip;

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::rc::{Rc, Weak};

use mochi_bits::resolve::Spec;
use mochi_core::command::{Invocation, Outgoing};
use mochi_core::config::{BlobStyle, Config};
use mochi_core::events::{Event, Need};
use mochi_core::geometry::Slot;
use mochi_core::time::LocaleNames;
use mochi_glaze::Theme;
use mochi_windows::composition::Compositor;
use mochi_windows::monitors;
use mochi_windows::paint::Painter;
use mochi_windows::window::{Waker, WindowEvent};

use bar::Bar;
use popover::Popover;
use tooltip::Tooltip;

/// Which of the Host's windows an event is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Target {
    Bar(u32),
    Popover(u32),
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
    /// The last event of each kind, replayed to Bits created later.
    latest: HashMap<String, Event>,
    next_id: u32,
    /// The popover that just closed because its window lost focus, and when: a click on its own pill right after
    /// must not open it again.
    just_closed: Option<(u32, usize, std::time::Instant)>,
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
            for bar in &mut inner.bars {
                bar.event(&inner.env, &theme, event);
            }
            inner.refresh_popover();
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
                self.toggle_popover(bar, pill, false);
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

    fn toggle_popover(&mut self, bar: usize, pill: usize, from_keyboard: bool) {
        let bar_id = self.bars[bar].id;
        if let Some(open) = &self.popover
            && open.bar == bar_id
            && open.pill == pill
        {
            self.close_popover();
            return;
        }
        if let Some((b, p, at)) = self.just_closed
            && b == bar_id
            && p == pill
            && at.elapsed().as_millis() < 300
        {
            // The click that took focus from the popover was on its own pill: that click meant "close".
            self.just_closed = None;
            return;
        }
        self.close_popover();
        self.tooltip = None;
        self.bars[bar].opening(&self.env, pill);
        let Some((content, anchor, monitor, edge)) = self.bars[bar].open_look(pill) else { return };
        let id = self.fresh_id();
        match Popover::open(&self.env, id, bar_id, pill, &content, anchor, &monitor, edge, &self.theme) {
            Ok(popover) => {
                let mut popover = popover;
                popover.return_to_bar = from_keyboard;
                self.popover = Some(popover);
            }
            Err(error) => eprintln!("mochi: popover: {error}"),
        }
    }

    fn close_popover(&mut self) {
        self.popover = None;
    }

    fn refresh_popover(&mut self) {
        let Some(popover) = &mut self.popover else { return };
        let Some(bar) = self.bars.iter().find(|b| b.id == popover.bar) else {
            self.popover = None;
            return;
        };
        match bar.open_look(popover.pill) {
            Some((content, ..)) => {
                if let Err(error) = popover.set_content(&self.env, &content, &self.theme) {
                    eprintln!("mochi: popover: {error}");
                }
            }
            None => self.popover = None,
        }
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
                match popover.window_event(&self.env, &self.theme, event) {
                    popover::Request::Nothing => {}
                    popover::Request::Close { lost_focus } => {
                        let popover = self.popover.take().expect("checked above");
                        if lost_focus {
                            self.just_closed = Some((popover.bar, popover.pill, std::time::Instant::now()));
                        }
                        if popover.return_to_bar
                            && let Some(bar) = self.bars.iter_mut().find(|b| b.id == popover.bar)
                        {
                            bar.take_focus(&self.env, &self.theme);
                        }
                    }
                }
            }
        }
    }

    fn bar_request(&mut self, index: usize, request: bar::Request) {
        match request {
            bar::Request::Nothing => {}
            bar::Request::Toggle { pill, from_keyboard } => self.toggle_popover(index, pill, from_keyboard),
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
