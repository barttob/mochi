//! A window for Mochi's own apps (Tune, setup): a solid composition backdrop with `mochi_ui` content painted on
//! top, an optional sidebar beside it, driven by mouse and keyboard like a popover, with items that can be dragged
//! onto each other, resizable and DPI-aware.

use std::cell::RefCell;
use std::rc::Rc;

use mochi_core::command::{Action, Invocation};
use mochi_core::geometry::Rect;
use mochi_glaze::{Palette, Rgba, Scheme, Theme};
use mochi_ui::aloud::{self, Scene, Spot, Wish};
use mochi_ui::{DrawOp, Font, Hit, HitTarget, Laid, Measure, Node, RectF, controls, edit, glyph, layout};
use mochi_windows::composition::{Compositor, Fill, Layer, Panel};
use mochi_windows::monitors;
use mochi_windows::paint::{Painter, Surface};
use mochi_windows::window::{
    self, CAPTION_BUTTON, CAPTION_HEIGHT, CaptionButton, Modifiers, MouseButton, Waker, Window, WindowEvent,
    WindowKind, WindowSpec,
};

use crate::dropdown::{Dropdown, Heard, Menu};

/// Space between the window's edge and its content, DIPs.
pub(crate) const PAD: f32 = 20.0;
/// The same at the top, where the window's buttons are; leaves room for a focus ring below them.
const TOP: f32 = CAPTION_HEIGHT + 4.0;
/// Space between the sidebar and the content, DIPs.
const SIDEBAR_GAP: f32 = 36.0;
/// The widest the sidebar may be, DIPs.
const SIDEBAR_WIDTH: f32 = 180.0;
/// Between the content and the footer's text, DIPs.
const FOOTER_GAP: f32 = 14.0;
/// What Windows 11's frame, and the taller top margin, add to a `Spec`'s size, DIPs.
const FRAME: (f32, f32) = (16.0, 8.0 + TOP - PAD);
/// Windows' own colour for a Close button under the pointer.
const CLOSE_HOVER: Rgba = Rgba::rgb(196, 43, 28);
/// How far the pointer moves with the button down before an item is being dragged, DIPs.
const DRAG_START: f32 = 4.0;

pub(crate) const VK_TAB: u16 = 0x09;
pub(crate) const VK_ESCAPE: u16 = 0x1B;
pub(crate) const VK_RETURN: u16 = 0x0D;
const VK_SPACE: u16 = 0x20;
pub(crate) const VK_PAGE_UP: u16 = 0x21;
pub(crate) const VK_PAGE_DOWN: u16 = 0x22;
const VK_LEFT: u16 = 0x25;
pub(crate) const VK_UP: u16 = 0x26;
const VK_RIGHT: u16 = 0x27;
pub(crate) const VK_DOWN: u16 = 0x28;

/// Whether the window stays after something happened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Flow {
    Stay,
    Close,
}

/// Where navigation should put the keyboard after a change of page.
pub(crate) enum Focus {
    /// The text field with this `on_change`.
    Field(String),
    Content,
    Top,
}

/// What a window shows and how it reacts. Every change is followed by a fresh layout and paint.
pub(crate) trait App {
    /// The content, laid out to the window's width.
    fn body(&self, width: f32, theme: &Theme, measure: &dyn Measure) -> Laid;

    /// What goes in a column on the left, laid out at its own height.
    fn sidebar(&self) -> Option<Node> {
        None
    }

    /// A message kept in sight below the content, however far that is scrolled; nothing in it can be pressed.
    fn footer(&self) -> Option<Node> {
        None
    }

    fn window_palette(&self) -> Option<Palette> {
        None
    }

    /// A button was pressed, or a text field changed or was submitted.
    fn act(&mut self, invocation: Invocation) -> Flow;

    /// The window exists; `waker` wakes it from other threads, which then calls `woke`.
    fn started(&mut self, _waker: Waker) {}

    /// Another thread used the waker.
    fn woke(&mut self) -> Flow {
        Flow::Stay
    }

    /// The window became the active one.
    fn activated(&mut self) {}

    /// A key, before the window's own handling; `focused` is the control with keyboard focus. Some when the app
    /// took the key.
    fn key(&mut self, _vk: u16, _modifiers: Modifiers, _focused: Option<&HitTarget>) -> Option<Flow> {
        None
    }

    /// An item (`Node::Item`) was clicked, or pressed with Enter or Space.
    fn item(&mut self, _key: &str) -> Flow {
        Flow::Stay
    }

    /// The item `key` was dragged and let go over the item `onto`.
    fn dropped(&mut self, _key: &str, _onto: &str) -> Flow {
        Flow::Stay
    }

    /// A list to drop down from one of the buttons, asked after every change.
    fn take_menu(&mut self) -> Option<Menu> {
        None
    }

    /// An explicit navigation request, asked after every change.
    fn take_focus(&mut self) -> Option<Focus> {
        None
    }
}

/// The window's title, its size and the smallest the user may make it, in DIPs of content (frame not included).
pub(crate) struct Spec {
    pub title: &'static str,
    pub width: f32,
    pub height: f32,
    pub min_width: f32,
    pub min_height: f32,
}

/// A long section scrolls without moving the navigation. Its hits and drawing move together.
#[derive(Default)]
pub(crate) struct Scroll {
    first_op: usize,
    /// Past the last operation that scrolls: the footer's follow.
    end_op: usize,
    first_hit: usize,
    /// The left edge of what scrolls.
    left: f32,
    top: f32,
    height: f32,
    viewport: f32,
}

impl Scroll {
    fn limit(&self) -> f32 {
        (self.height - self.viewport).max(0.0)
    }

    pub(crate) fn to(&mut self, laid: &mut Laid, top: f32) -> bool {
        let top = top.clamp(0.0, self.limit());
        let delta = self.top - top;
        if delta == 0.0 {
            return false;
        }
        self.top = top;
        for op in &mut laid.ops[self.first_op..self.end_op] {
            if let DrawOp::Glow { within: Some((inside, _)), .. } = op {
                inside.y += delta;
            }
            let rect = match op {
                DrawOp::Text { rect, .. }
                | DrawOp::Turned { rect, .. }
                | DrawOp::Shade { rect, .. }
                | DrawOp::Fill { rect, .. }
                | DrawOp::Stroke { rect, .. }
                | DrawOp::AppIcon { rect, .. }
                | DrawOp::Mark { rect, .. }
                | DrawOp::Thumbnail { rect, .. }
                | DrawOp::Picture { rect, .. }
                | DrawOp::Ring { rect, .. }
                | DrawOp::Glow { rect, .. }
                | DrawOp::Bars { rect, .. } => rect,
            };
            rect.y += delta;
        }
        for hit in &mut laid.hits[self.first_hit..] {
            hit.rect.y += delta;
            if let HitTarget::Slider { track, .. } = &mut hit.target {
                track.y += delta;
            }
        }
        true
    }

    pub(crate) fn reveal(&mut self, laid: &mut Laid, focus: Option<usize>) {
        let Some(i) = focus.filter(|&i| i >= self.first_hit) else { return };
        let rect = laid.hits[i].rect;
        let delta = rect.y.min(0.0) + (rect.bottom() - self.viewport).max(0.0);
        self.to(laid, self.top + delta);
    }
}

/// The sidebar and content laid out side by side, as one list of draw operations and hits (sidebar hits first).
pub(crate) fn lay_out(app: &dyn App, width: f32, height: f32, theme: &Theme, measure: &dyn Measure) -> (Laid, Scroll) {
    let Some(sidebar) = app.sidebar() else {
        let laid = app.body(width, theme, measure);
        let scroll =
            Scroll { end_op: laid.ops.len(), left: -PAD, height: laid.height, viewport: height, ..Scroll::default() };
        return (laid, scroll);
    };
    let mut laid = layout(&sidebar, SIDEBAR_WIDTH, theme, measure);
    let x = laid.width + SIDEBAR_GAP;
    let body = app.body((width - x).max(0.0), theme, measure);
    let edge = x - SIDEBAR_GAP / 2.0;
    let rect = RectF::new(-PAD, -TOP, edge + PAD, height + TOP + PAD);
    let colour = theme.palette.raised.with_alpha(10);
    laid.ops.insert(0, DrawOp::Fill { rect, radius: 0.0, colour });
    let rule = RectF::new(edge, -TOP, 1.0, rect.h);
    laid.ops.push(DrawOp::Fill { rect: rule, radius: 0.0, colour: theme.palette.border });
    let footer = app.footer().map(|node| layout(&node, (width - x).max(0.0), theme, measure));
    let viewport = footer.as_ref().map_or(height, |footer| height - footer.height - FOOTER_GAP);
    let mut scroll = Scroll {
        first_op: laid.ops.len(),
        end_op: 0,
        first_hit: laid.hits.len(),
        left: edge + 1.0,
        top: 0.0,
        height: body.height,
        viewport,
    };
    laid.ops.extend(body.ops.into_iter().map(|op| op.offset(x, 0.0)));
    laid.hits.extend(body.hits.into_iter().map(|mut hit| {
        hit.rect = hit.rect.offset(x, 0.0);
        hit
    }));
    scroll.end_op = laid.ops.len();
    if let Some(footer) = footer {
        // Covers what scrolls under it.
        let rect = RectF::new(edge + 1.0, viewport, width - edge + PAD, height - viewport + PAD);
        laid.ops.push(DrawOp::Fill { rect, radius: 0.0, colour: theme.palette.surface.with_alpha(255) });
        let rule = RectF::new(rect.x, rect.y, rect.w, 1.0);
        laid.ops.push(DrawOp::Fill { rect: rule, radius: 0.0, colour: theme.palette.border });
        laid.ops.extend(footer.ops.into_iter().map(|op| op.offset(x, viewport + FOOTER_GAP)));
    }
    laid.width = x + body.width;
    laid.height = laid.height.max(body.height);
    (laid, scroll)
}

#[derive(Clone, Copy)]
struct Dragging {
    index: usize,
    /// Offset from the item's top left to the press, in DIPs.
    grab: (f32, f32),
    /// Window position of the lifted item's top left, in DIPs, independent of scrolling.
    origin: (f32, f32),
}

/// The window's buttons at the right end of a strip `width` wide; `hover` is the one under the pointer.
fn caption(width: f32, maximised: bool, hover: Option<CaptionButton>, theme: &Theme) -> Vec<DrawOp> {
    let mut ops = Vec::new();
    let left = width - CAPTION_BUTTON * CaptionButton::ALL.len() as f32;
    for (i, button) in CaptionButton::ALL.into_iter().enumerate() {
        let rect = RectF::new(left + i as f32 * CAPTION_BUTTON, 0.0, CAPTION_BUTTON, CAPTION_HEIGHT);
        let mut colour = theme.palette.text;
        if hover == Some(button) {
            let fill = if button == CaptionButton::Close {
                colour = Rgba::rgb(255, 255, 255);
                CLOSE_HOVER
            } else {
                theme.palette.raised.with_alpha(28)
            };
            ops.push(DrawOp::Fill { rect, radius: 0.0, colour: fill });
        }
        let icon = match button {
            CaptionButton::Minimise => glyph::MINIMISE,
            CaptionButton::Maximise if maximised => glyph::RESTORE,
            CaptionButton::Maximise => glyph::MAXIMISE,
            CaptionButton::Close => glyph::CLOSE,
        };
        let font = Font { family: theme.icon_font.clone(), size: 10.0, bold: false };
        ops.push(DrawOp::Text { rect, text: icon.into(), font, colour, centre: true });
    }
    ops
}

struct Kit<A> {
    app: A,
    title: &'static str,
    /// The footer's words, which screen readers are told when they change.
    said: String,
    theme: Theme,
    window: Window,
    surface: Surface,
    panel: Panel,
    /// Holds the panel and surface on the window.
    layer: Layer,
    painter: Painter,
    /// Kept for the painter and layer, which draw through it; dropped last.
    _compositor: Compositor,
    laid: Laid,
    scroll: Scroll,
    field: controls::Field,
    focus: Option<usize>,
    hover: Option<usize>,
    /// The window button under the pointer.
    caption: Option<CaptionButton>,
    /// The control under the pointer when the left button went down, and where.
    press: Option<(usize, i32, i32)>,
    /// The item being dragged; `hover` is then the item it would be dropped on.
    dragging: Option<Dragging>,
    /// The list dropped down over the content; the mouse and keyboard are its own while it is open.
    menu: Option<Dropdown>,
}

/// Runs `app` in a new window until it closes.
pub(crate) fn run<A: App + 'static>(spec: &Spec, theme: Theme, mut app: A) -> Result<(), String> {
    let text = |error: mochi_windows::Error| error.to_string();
    let compositor = Compositor::for_current_thread().map_err(text)?;
    let painter = Painter::new(&compositor).map_err(text)?;
    let slot: Rc<RefCell<Option<Kit<A>>>> = Rc::default();
    let handler_slot = slot.clone();
    let window_spec = WindowSpec { title: spec.title, kind: WindowKind::App, rect: centred(spec) };
    let window = Window::create(&window_spec, move |window, event| {
        let Ok(mut slot) = handler_slot.try_borrow_mut() else {
            // Busy further up this thread's stack: try again from the queue.
            if event == WindowEvent::Wake {
                window.waker().wake();
            }
            return;
        };
        let Some(kit) = slot.as_mut() else { return };
        if kit.event(event) == Flow::Close {
            // The handler does not hear the WM_DESTROY its own `destroy` sends, so it ends the loop itself.
            window.destroy();
            window::quit();
        }
    })
    .map_err(text)?;
    window.set_min_size(spec.min_width + FRAME.0, spec.min_height + FRAME.1);
    app.started(window.waker());
    let mut theme = theme;
    if let Some(palette) = app.window_palette() {
        theme.palette = palette;
    }
    window.set_dark_caption(theme.palette.scheme == Scheme::Dark);
    let layer = Layer::attach(&compositor, &window).map_err(text)?;
    let panel = layer.add_panel(0.0, 0.0, 1.0, 1.0, 0.0, Fill::Solid(theme.palette.surface.with_alpha(255)));
    let panel = panel.map_err(text)?;
    let surface = painter.surface(1, 1).map_err(text)?;
    layer.add_surface(&surface, 0.0, 0.0).map_err(text)?;
    let mut kit = Kit {
        app,
        title: spec.title,
        said: String::new(),
        theme,
        window,
        surface,
        panel,
        layer,
        painter,
        _compositor: compositor,
        laid: Laid::default(),
        scroll: Scroll::default(),
        field: controls::Field::default(),
        focus: None,
        hover: None,
        caption: None,
        press: None,
        dragging: None,
        menu: None,
    };
    kit.refresh();
    *slot.borrow_mut() = Some(kit);
    window.activate();
    window::run_message_loop();
    drop(slot.borrow_mut().take());
    Ok(())
}

/// A move button changes its action when the Bit moves. Only a label that was and is unique can stand in for it;
/// never leave focus on a different control that happens to take a removed one's place, such as another Mod's Allow.
pub(crate) fn follow(before: &Laid, after: &Laid, focus: Option<usize>) -> Option<usize> {
    controls::remap_focus(before, after, focus).or_else(|| {
        let was = before.hits.get(focus?)?;
        if !matches!(was.target, HitTarget::Action(_)) || was.label.is_empty() {
            return None;
        }
        let only = |laid: &Laid| {
            let same = |h: &Hit| matches!(h.target, HitTarget::Action(_)) && h.label == was.label;
            let index = laid.hits.iter().position(same)?;
            (!laid.hits[index + 1..].iter().any(same)).then_some(index)
        };
        only(before)?;
        only(after)
    })
}

/// The window's outer rectangle: `spec`'s size plus a frame, in the middle of the main screen's work area.
fn centred(spec: &Spec) -> Rect {
    let Some(screen) = monitors::all().into_iter().next() else { return Rect::new(100, 100, 800, 600) };
    let s = screen.scale();
    let (w, h) = (((spec.width + FRAME.0) * s).round() as i32, ((spec.height + FRAME.1) * s).round() as i32);
    let work = screen.work;
    Rect::new(work.x + ((work.width - w) / 2).max(0), work.y + ((work.height - h) / 2).max(0), w, h)
}

impl<A: App> Kit<A> {
    fn scale(&self) -> f32 {
        self.window.dpi() as f32 / 96.0
    }

    fn refresh(&mut self) {
        let s = self.scale();
        let (w, h) = self.window.client_size();
        if let Some(palette) = self.app.window_palette()
            && palette != self.theme.palette
        {
            if palette.surface != self.theme.palette.surface {
                let fill = Fill::Solid(palette.surface.with_alpha(255));
                let _ = self.layer.clear_panels();
                if let Ok(panel) = self.layer.add_panel(0.0, 0.0, w as f32, h as f32, 0.0, fill) {
                    self.panel = panel;
                }
            }
            self.window.set_dark_caption(palette.scheme == Scheme::Dark);
            self.theme.palette = palette;
        }
        let width = (w as f32 / s - 2.0 * PAD).max(0.0);
        let height = (h as f32 / s - TOP - PAD).max(0.0);
        let (mut laid, mut scroll) = lay_out(&self.app, width, height, &self.theme, self.painter.measurer());
        let focus = follow(&self.laid, &laid, self.focus);
        self.focus = match self.app.take_focus() {
            Some(Focus::Field(field)) => laid
                .hits
                .iter()
                .position(|h| matches!(&h.target, HitTarget::Input { on_change, .. } if *on_change == field)),
            Some(Focus::Content) => (scroll.first_hit < laid.hits.len()).then_some(scroll.first_hit).or(focus),
            Some(Focus::Top) => focus.filter(|&i| i < scroll.first_hit),
            None => {
                scroll.to(&mut laid, self.scroll.top);
                focus
            }
        };
        scroll.reveal(&mut laid, self.focus);
        self.laid = laid;
        self.scroll = scroll;
        self.hover = None;
        if self.dragging.is_some() || self.press.is_some() {
            // What was under the pointer may be gone.
            self.cancel_drag();
        }
        if let Some(menu) = self.app.take_menu() {
            self.menu = Some(Dropdown::new(menu));
        }
        self.menu = self.menu.take().and_then(|mut menu| {
            let anchor = |target: &HitTarget| matches!(target, HitTarget::Action(action) if action == menu.anchor());
            let button = self.laid.hits.iter().find(|hit| anchor(&hit.target))?.rect;
            // The page may have scrolled before the list was ready.
            if button.y < 0.0 || button.bottom() > self.scroll.viewport {
                return None;
            }
            menu.place(button, height);
            Some(menu)
        });
        // A failed paint leaves the last frame; the next change tries again.
        let _ = self.paint();
        let words = self.app.footer().map(|footer| footer.texts().join(", ")).unwrap_or_default();
        if words != self.said && !words.is_empty() {
            self.window.say(&*words);
        }
        self.said = words;
    }

    fn paint(&mut self) -> mochi_windows::Result<()> {
        let s = self.scale();
        let (w, h) = self.window.client_size();
        let size = (w.max(1) as u32, h.max(1) as u32);
        if self.surface.size() != size {
            self.surface.resize(size.0, size.1)?;
            self.panel.set_rect(0.0, 0.0, size.0 as f32, size.1 as f32)?;
        }
        let radius = (self.theme.radius * 0.6).round();
        let palette = &self.theme.palette;
        let mut ops = controls::draw(&self.laid, self.hover, None, self.focus, (PAD, TOP), radius, &self.theme);
        self.field.draw(&self.laid, self.focus, &mut ops, (PAD, TOP), &self.theme, self.painter.measurer());
        let width = w as f32 / s;
        if self.scroll.top > 0.0 {
            // Covers what scrolled under the window's buttons.
            let left = PAD + self.scroll.left;
            let rect = RectF::new(left, 0.0, width - left, CAPTION_HEIGHT);
            ops.push(DrawOp::Fill { rect, radius: 0.0, colour: palette.surface.with_alpha(255) });
        }
        ops.extend(caption(width, self.window.is_maximised(), self.caption, &self.theme));
        if self.scroll.limit() > 0.0 {
            let track = self.scroll.viewport;
            let thumb = (track * track / self.scroll.height).max(24.0).min(track);
            let y = (track - thumb) * self.scroll.top / self.scroll.limit();
            let rect = RectF::new(width - PAD / 2.0, TOP + y, 4.0, thumb);
            ops.push(DrawOp::Fill { rect, radius: 2.0, colour: palette.text_muted });
        }
        if let Some(drag) = self.dragging {
            let rect = self.laid.hits[drag.index].rect;
            let offset = (drag.origin.0 - rect.x, drag.origin.1 - rect.y);
            ops.extend(mochi_ui::preview::item(&self.laid.ops, rect, offset, radius, &self.theme));
        }
        if let Some(menu) = &self.menu {
            let list = menu.ops(&self.theme, self.painter.measurer());
            ops.extend(list.into_iter().map(|op| op.offset(PAD, TOP)));
        }
        self.painter.draw(&self.surface, &ops, s)?;
        self.window.tell(|| self.scene());
        Ok(())
    }

    fn scene(&self) -> Scene {
        let (s, (w, _)) = (self.scale(), self.window.client_size());
        let offset = (PAD, TOP);
        if let Some(menu) = &self.menu {
            return menu.scene(self.title, &Spot { offset, scale: s, ..Spot::default() });
        }
        let mut scene = Scene::window(self.title);
        let ids = aloud::ids(&self.laid.hits, 0);
        let (ops, hits, scroll) = (&self.laid.ops, &self.laid.hits, &self.scroll);
        let clip = RectF::new(0.0, TOP, w as f32 / s, scroll.viewport);
        // The sidebar, what scrolls, and what stays below that.
        let spot = Spot { offset, scale: s, ..Spot::default() };
        scene.add_part(&ops[..scroll.first_op], &hits[..scroll.first_hit], &ids[..scroll.first_hit], &spot);
        let page = Spot { seed: 1, clip: Some(clip), ..spot };
        let scrolls = &ops[scroll.first_op..scroll.end_op];
        scene.add_part(scrolls, &hits[scroll.first_hit..], &ids[scroll.first_hit..], &page);
        scene.add_part(&ops[scroll.end_op..], &[], &[], &Spot { seed: 2, ..spot });
        if let Some(focus) = self.focus {
            scene.focus = ids.get(focus).copied();
        }
        scene
    }

    /// Does what a screen reader wants with a control.
    fn heard(&mut self) -> Flow {
        self.window.tell(|| self.scene());
        let Some((id, act)) = self.window.take_act() else { return Flow::Stay };
        if let Some(menu) = &mut self.menu {
            let heard = menu.act(id, &act);
            return self.menu_heard(heard);
        }
        match aloud::wish(&self.laid, 0, id, &act) {
            Some(Wish::Focus(index)) => {
                self.focus = Some(index);
                self.scroll.reveal(&mut self.laid, self.focus);
                let _ = self.paint();
                Flow::Stay
            }
            Some(Wish::Press(index)) => self.press(index),
            Some(Wish::Run(action)) => self.act(Some(action)),
            None => Flow::Stay,
        }
    }

    fn scroll_to(&mut self, top: f32) -> bool {
        if !self.scroll.to(&mut self.laid, top) {
            return false;
        }
        // Never let Enter or Space activate a control the user has scrolled out of view.
        self.focus = self.focus.filter(|&i| {
            let rect = self.laid.hits[i].rect;
            rect.y >= 0.0 && rect.bottom() <= self.scroll.viewport
        });
        self.hover = None;
        true
    }

    /// The item under (`x`, `y`), if what is there is an item.
    fn item_at(&self, x: i32, y: i32) -> Option<usize> {
        self.hit_at(x, y).filter(|&i| matches!(self.laid.hits[i].target, HitTarget::Item { .. }))
    }

    fn item_key(&self, index: usize) -> Option<String> {
        self.laid.hits.get(index).and_then(controls::item_key).map(str::to_string)
    }

    fn cancel_drag(&mut self) {
        self.press = None;
        if self.dragging.take().is_some() {
            self.window.release_capture();
        }
    }

    /// The pointer moved with the left button down since `press`: starts the drag once it went far enough, and
    /// shows where it would land.
    fn drag_to(&mut self, x: i32, y: i32) {
        let Some((index, px, py)) = self.press else { return };
        let scale = self.scale();
        let grab = if let Some(drag) = self.dragging {
            drag.grab
        } else {
            let far = (DRAG_START * scale) as i32;
            if (x - px).abs() < far && (y - py).abs() < far {
                return;
            }
            self.window.capture();
            let rect = self.laid.hits[index].rect;
            (px as f32 / scale - PAD - rect.x, py as f32 / scale - TOP - rect.y)
        };
        let origin = (x as f32 / scale - grab.0, y as f32 / scale - grab.1);
        self.dragging = Some(Dragging { index, grab, origin });
        self.hover = self.item_at(x, y).filter(|&i| i != index);
        let _ = self.paint();
    }

    /// The left button went up after a drag: drops the item on the one under the pointer, if any.
    fn drop_at(&mut self, x: i32, y: i32) -> Flow {
        let from = self.dragging.and_then(|drag| self.item_key(drag.index));
        let onto = self.item_at(x, y).and_then(|i| self.item_key(i));
        self.cancel_drag();
        match (from, onto) {
            (Some(from), Some(onto)) if from != onto => {
                let flow = self.app.dropped(&from, &onto);
                self.refresh();
                flow
            }
            _ => {
                let _ = self.paint();
                Flow::Stay
            }
        }
    }

    fn hit_at(&self, x: i32, y: i32) -> Option<usize> {
        let s = self.scale();
        let (x, y) = (x as f32 / s - PAD, y as f32 / s - TOP);
        if y < CAPTION_HEIGHT - TOP {
            return None;
        }
        // What scrolled under the footer is out of reach; the sidebar is not.
        let shown = |i: &usize| {
            *i < self.scroll.first_hit || y < self.scroll.viewport || self.scroll.end_op == self.laid.ops.len()
        };
        self.laid.hit_at(x, y).map(|(i, _)| i).filter(shown)
    }

    fn act(&mut self, action: Option<Action>) -> Flow {
        let flow = match action {
            Some(Action::Command(invocation)) => self.app.act(invocation),
            _ => Flow::Stay,
        };
        self.refresh();
        flow
    }

    /// Window x in the content's DIPs. Fields here have one line, so how far down does not matter.
    fn in_line(&self, x: i32) -> (f32, f32) {
        (x as f32 / self.scale() - PAD, 0.0)
    }

    /// Presses control `index`: a button runs its action; a text field takes focus.
    fn press(&mut self, index: usize) -> Flow {
        let Some(hit) = self.laid.hits.get(index) else { return Flow::Stay };
        self.focus = Some(index);
        match &hit.target {
            HitTarget::Action(action) => {
                let action = action.clone();
                self.act(Some(action))
            }
            // Fields here have buttons of their own, never a `Node::Submit`.
            HitTarget::Input { .. } | HitTarget::Submit => {
                let _ = self.paint();
                Flow::Stay
            }
            HitTarget::Slider { .. } => {
                let action = controls::action(hit, None, 0.0);
                self.act(action)
            }
            HitTarget::Item { key } => {
                let key = key.clone();
                let flow = self.app.item(&key);
                self.refresh();
                flow
            }
        }
    }

    /// Gives `event` to the open list; None when there is none or the event is not for it.
    fn menu_event(&mut self, event: &WindowEvent) -> Option<Flow> {
        let s = self.scale();
        let at = |x: i32, y: i32| (x as f32 / s - PAD, y as f32 / s - TOP);
        let menu = self.menu.as_mut()?;
        let typed = self.window.text_mouse(menu.text(), event, s, (PAD, TOP), self.painter.measurer());
        if let Some(changed) = typed {
            if changed {
                let _ = self.paint();
            }
            return Some(Flow::Stay);
        }
        let heard = match *event {
            WindowEvent::MouseDown { x, y, .. } => {
                let (x, y) = at(x, y);
                menu.pressed(x, y)
            }
            WindowEvent::MouseMove { x, y } => {
                let (x, y) = at(x, y);
                menu.moved(x, y)
            }
            WindowEvent::Click { button: MouseButton::Left, x, y } => {
                let (x, y) = at(x, y);
                menu.released(x, y)
            }
            WindowEvent::Wheel { delta, x, y } => {
                let (x, y) = at(x, y);
                menu.wheel(delta, x, y)
            }
            WindowEvent::MouseLeave => {
                menu.left();
                Heard::Nothing
            }
            WindowEvent::Key { vk, modifiers } => match edit::key_above_list(vk, modifiers) {
                Some(edit) => menu.edit(edit, &self.window),
                None => menu.key(vk),
            },
            WindowEvent::Char(ch) => menu.typed(ch),
            WindowEvent::Activated(false) => Heard::Close,
            _ => return None,
        };
        Some(self.menu_heard(heard))
    }

    fn menu_heard(&mut self, heard: Heard) -> Flow {
        match heard {
            Heard::Nothing => return Flow::Stay,
            Heard::Changed => {}
            Heard::Close => self.menu = None,
            Heard::Choose(action) => {
                self.menu = None;
                return self.act(Some(action));
            }
        }
        let _ = self.paint();
        Flow::Stay
    }

    fn event(&mut self, event: WindowEvent) -> Flow {
        if event == WindowEvent::Reader {
            return self.heard();
        }
        if let Some(flow) = self.menu_event(&event) {
            return flow;
        }
        match event {
            WindowEvent::Caption(button) => {
                self.caption = button;
                let _ = self.paint();
                Flow::Stay
            }
            WindowEvent::MouseDown { button: MouseButton::Left, x, y, press } => {
                let (index, at) = (self.hit_at(x, y), self.in_line(x));
                if self.field.press(&self.laid, &mut self.focus, index, at, press, self.painter.measurer()) {
                    self.press = None;
                    self.window.capture();
                    let _ = self.paint();
                } else {
                    self.press = index.map(|i| (i, x, y));
                }
                Flow::Stay
            }
            WindowEvent::MouseMove { x, .. }
                if let Some(changed) =
                    self.field.drag(&self.laid, self.focus, self.in_line(x), self.painter.measurer()) =>
            {
                if changed {
                    let _ = self.paint();
                }
                Flow::Stay
            }
            WindowEvent::Click { button: MouseButton::Left, .. }
            | WindowEvent::MouseDown { .. }
            | WindowEvent::CaptureLost
                if self.field.release() =>
            {
                self.window.release_capture();
                Flow::Stay
            }
            WindowEvent::MouseMove { x, y }
                if self.press.is_some_and(|(i, _, _)| matches!(self.laid.hits[i].target, HitTarget::Item { .. })) =>
            {
                self.drag_to(x, y);
                Flow::Stay
            }
            WindowEvent::Click { button: MouseButton::Left, x, y } if self.dragging.is_some() => self.drop_at(x, y),
            // The window holds the capture while dragging, so leaving it ends nothing; losing the capture does.
            WindowEvent::MouseLeave if self.dragging.is_some() => Flow::Stay,
            WindowEvent::CaptureLost if self.dragging.is_some() => {
                self.cancel_drag();
                self.hover = None;
                let _ = self.paint();
                Flow::Stay
            }
            WindowEvent::MouseMove { x, y } => {
                let hover = self.hit_at(x, y);
                self.window.set_text_cursor(hover.is_some_and(|i| controls::is_input(&self.laid.hits[i])));
                if hover != self.hover {
                    self.hover = hover;
                    let _ = self.paint();
                }
                Flow::Stay
            }
            WindowEvent::MouseLeave => {
                self.press = None;
                if self.hover.take().is_some() {
                    let _ = self.paint();
                }
                Flow::Stay
            }
            WindowEvent::Click { button: MouseButton::Left, x, y } => match (self.press.take(), self.hit_at(x, y)) {
                (Some((down, _, _)), Some(i)) if i == down => self.press(i),
                _ => Flow::Stay,
            },
            WindowEvent::Wheel { delta, x, y } => {
                let top = self.scroll.top - delta as f32 * 60.0 / 120.0;
                if self.scroll_to(top) {
                    self.hover = if self.dragging.is_some() { self.item_at(x, y) } else { self.hit_at(x, y) };
                    let _ = self.paint();
                }
                Flow::Stay
            }
            WindowEvent::Char(ch) => match self.focus.and_then(|f| self.field.type_char(&mut self.laid, f, ch)) {
                Some(action) => self.act(Some(action)),
                None => Flow::Stay,
            },
            WindowEvent::Key { vk, modifiers } => self.key(vk, modifiers),
            WindowEvent::Activated(true) => {
                self.app.activated();
                self.refresh();
                Flow::Stay
            }
            WindowEvent::Wake => {
                let flow = self.app.woke();
                self.refresh();
                flow
            }
            WindowEvent::DpiChanged { suggested, .. } => {
                let _ = self.window.set_rect(suggested);
                self.refresh();
                Flow::Stay
            }
            WindowEvent::Resized => {
                self.refresh();
                Flow::Stay
            }
            WindowEvent::CloseRequested => Flow::Close,
            _ => Flow::Stay,
        }
    }

    fn key(&mut self, vk: u16, modifiers: Modifiers) -> Flow {
        if vk == VK_ESCAPE && self.dragging.is_some() {
            self.cancel_drag();
            self.hover = None;
            let _ = self.paint();
            return Flow::Stay;
        }
        if matches!(vk, VK_PAGE_UP | VK_PAGE_DOWN) && self.scroll.limit() > 0.0 {
            let page = (self.scroll.viewport - 40.0).max(1.0);
            let top = self.scroll.top + if vk == VK_PAGE_UP { -page } else { page };
            if self.scroll_to(top) {
                let _ = self.paint();
            }
            return Flow::Stay;
        }
        let in_field = self.focus.and_then(|f| self.laid.hits.get(f)).is_some_and(controls::is_input);
        // The field edits first: Ctrl+Z takes back typing before it takes back settings.
        if in_field && !matches!(vk, VK_RETURN | VK_ESCAPE) {
            let measure = self.painter.measurer();
            let keys = self.field.key(&mut self.laid, &mut self.focus, vk, modifiers, &self.window, measure);
            if let Some(actions) = keys {
                if let Some(action) = actions.into_iter().next() {
                    return self.act(Some(action));
                }
                let _ = self.paint();
                return Flow::Stay;
            }
        }
        let target = self.focus.and_then(|f| self.laid.hits.get(f)).map(|hit| &hit.target);
        if let Some(flow) = self.app.key(vk, modifiers, target) {
            self.refresh();
            return flow;
        }
        if in_field {
            let action = match vk {
                VK_ESCAPE => {
                    let measure = self.painter.measurer();
                    let keys = self.field.key(&mut self.laid, &mut self.focus, vk, modifiers, &self.window, measure);
                    keys.and_then(|actions| actions.into_iter().next())
                }
                // Enter runs `on_submit` only; the app decides what the field shows next.
                VK_RETURN => match self.focus.map(|f| &self.laid.hits[f].target) {
                    Some(HitTarget::Input { value, on_submit: Some(submit), .. }) => {
                        let action = Action::Command(Invocation::with_arg(submit.clone(), value.trim()));
                        // What is saved is Tune's to undo.
                        self.field = controls::Field::default();
                        Some(action)
                    }
                    _ => None,
                },
                VK_LEFT | VK_RIGHT => return Flow::Stay,
                _ => None,
            };
            if action.is_some() {
                return self.act(action);
            }
            if matches!(vk, VK_ESCAPE | VK_RETURN) {
                return Flow::Stay;
            }
        }
        let step = match vk {
            VK_TAB if modifiers.shift => -1,
            VK_TAB | VK_DOWN | VK_RIGHT => 1,
            VK_UP | VK_LEFT => -1,
            _ => 0,
        };
        if step != 0 {
            self.focus = controls::step_focus(self.focus, step, self.laid.hits.len());
            self.scroll.reveal(&mut self.laid, self.focus);
            self.hover = None;
            let _ = self.paint();
            return Flow::Stay;
        }
        match (vk, self.focus) {
            (VK_RETURN | VK_SPACE, Some(i)) => self.press(i),
            _ => Flow::Stay,
        }
    }
}
