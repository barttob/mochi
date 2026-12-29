//! The element tree Bits and surfaces build: text, icons, buttons, sliders, text fields, lists and grids, laid out
//! by `layout`.

use mochi_core::command::Action;
use mochi_core::drag::Drag;
use mochi_core::events::{IconRef, Picture};
use mochi_glaze::{Rgba, TextSize};

use crate::mark::Mark;

/// Which palette colour text or an icon takes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Tone {
    #[default]
    Normal,
    Muted,
    Accent,
    Warning,
    /// Done or well.
    Success,
    /// Ends or loses something.
    Danger,
}

/// How an item's background looks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ItemState {
    #[default]
    Plain,
    /// Its window is in front.
    Active,
    /// It asks for attention (a flashing window).
    Attention,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Align {
    #[default]
    Start,
    Centre,
    End,
}

/// One line of text; cut with an ellipsis when it does not fit.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Text {
    pub text: String,
    pub size: TextSize,
    pub bold: bool,
    /// Names a page, a panel or a part of one: drawn in the theme's heading font.
    pub heading: bool,
    pub tone: Tone,
    /// Widest the text may be, in DIPs.
    pub max_width: Option<f32>,
    /// An emoji that may be as pale as a light panel, such as a cloud: it gets a shadow there.
    pub shaded: bool,
}

impl Text {
    pub fn shaded(mut self) -> Self {
        self.shaded = true;
        self
    }

    pub fn size(mut self, size: TextSize) -> Self {
        self.size = size;
        self
    }

    pub fn bold(mut self) -> Self {
        self.bold = true;
        self
    }

    pub fn heading(mut self) -> Self {
        self.heading = true;
        self
    }

    pub fn tone(mut self, tone: Tone) -> Self {
        self.tone = tone;
        self
    }

    pub fn max_width(mut self, width: f32) -> Self {
        self.max_width = Some(width);
        self
    }
}

impl From<Text> for Node {
    fn from(text: Text) -> Self {
        Node::Text(text)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ListItem {
    pub content: Node,
    /// Done on click or Enter; items without one are not focusable.
    pub action: Option<Action>,
    /// What a screen reader would say.
    pub label: String,
    pub selected: bool,
}

/// Cards share their column's width. Segments hug a control strip; a raised face adds no padding.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GroupStyle {
    Card,
    Segments,
    Raised,
    /// A card around one button that fills it: no padding of its own, and corners like the button's hover.
    Cell,
    /// A cell in the accent colour, with what is on it in the colour that reads there.
    Filled,
    /// Compact tinted backing for a glyph or status label.
    Tile(Tone),
    /// Fully round and lighter than what it is on: holds what belongs together in a row.
    Pill,
    /// Fully round and filled, a circle around something square. On an accent one the content has the colour that reads
    /// there.
    Disc(Tone),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Node {
    Text(Text),
    /// A glyph from the icon font (`glyph::*`).
    Icon {
        glyph: char,
        size: TextSize,
        tone: Tone,
    },
    /// A product's mark in the text's colour, as large as an icon beside text of `size`.
    Mark {
        mark: Mark,
        size: TextSize,
    },
    /// An application's own icon, `size` DIPs square.
    AppIcon {
        icon: IconRef,
        size: f32,
    },
    /// A picture `size` DIPs square with rounded corners.
    Picture {
        picture: Picture,
        size: f32,
        radius: f32,
    },
    /// Bars as of a level meter, `size` DIPs square, in `colour` as far as it can be read (else the accent). They move
    /// while `playing` unless animations are off.
    Bars {
        size: f32,
        playing: bool,
        colour: Option<Rgba>,
    },
    /// `content` lit from behind by `colour`: brightest at `centre` in the content and gone `reach` DIPs from it.
    /// The light goes under everything else and takes no room.
    Glow {
        content: Box<Node>,
        colour: Rgba,
        centre: (f32, f32),
        reach: f32,
    },
    /// `content` with `colour` as its accent, as far as it can be read on the surface.
    Accented {
        content: Box<Node>,
        colour: Rgba,
    },
    /// Children side by side, centred vertically. `gap` None takes `layout::GAP`.
    Row {
        children: Vec<Node>,
        gap: Option<f32>,
    },
    /// Children side by side like a row, going on in a new line (centred vertically in it) when the next one
    /// would not fit the width.
    Wrap {
        children: Vec<Node>,
        gap: Option<f32>,
    },
    /// `row` with `buttons` after it (under it when there is no room), which show only while the pointer or the
    /// keyboard is on either. Their room is kept, and those that are on always show. `rest`, a text, shows in their
    /// place at the right until they do. With a `width` they end there, whatever `row` leaves free.
    Quiet {
        row: Box<Node>,
        buttons: Box<Node>,
        gap: f32,
        rest: Option<Box<Node>>,
        width: Option<f32>,
    },
    /// `content`, kept `room` DIPs narrower than what is free: for what comes after it in a row.
    LeaveRoom {
        content: Box<Node>,
        room: f32,
    },
    /// Children stacked.
    Column {
        children: Vec<Node>,
        gap: Option<f32>,
        align: Align,
    },
    Group {
        content: Box<Node>,
        style: GroupStyle,
    },
    Button {
        content: Box<Node>,
        action: Action,
        label: String,
        /// Accent-filled instead of plain.
        filled: bool,
        /// Whether it is on or chosen, for a screen reader; None for a button that only does something.
        on: Option<bool>,
    },
    /// An on/off switch; pressing it runs `action`.
    Switch {
        on: bool,
        action: Action,
        label: String,
    },
    /// A horizontal slider; changing it runs `command` with the new value (0 to 1) as argument.
    Slider {
        value: f32,
        /// The next text is the readout: elapsed time for a timed track, otherwise a percentage.
        duration_ms: Option<u64>,
        command: String,
        label: String,
        width: f32,
        /// The colour of the filled part: `Normal` takes the accent, `Muted` is for what is off.
        tone: Tone,
    },
    /// A one-line text field. Typing runs `on_change` with the whole new text as argument, after one of its own if it
    /// has one (`notes.write 3`); Enter runs `on_submit`
    /// (when set) with the text, then `on_change` with nothing. The Bit keeps the text and passes it back as
    /// `value`.
    Input {
        value: String,
        /// Shown, muted, while `value` is empty.
        placeholder: String,
        on_change: String,
        on_submit: Option<String>,
        label: String,
        width: f32,
    },
    /// A text field of many lines, `height` DIPs high, that scrolls by itself. Typing runs `on_change` as in `Input`,
    /// and Enter starts a new line. It takes up to `max` bytes.
    Area {
        value: String,
        placeholder: String,
        on_change: String,
        label: String,
        width: f32,
        height: f32,
        max: usize,
    },
    /// A button for the text field right after it: pressing it does what Enter does there, and moves the keyboard to
    /// the field.
    Submit {
        content: Box<Node>,
        label: String,
    },
    List(Vec<ListItem>),
    /// Cells in rows of `columns`, every cell as wide as the widest.
    Grid {
        columns: u16,
        cells: Vec<Node>,
    },
    /// `content` (a button) that can also be dragged out, carrying `drag`. Surfaces that cannot start drags treat
    /// it as `content`.
    Drag {
        content: Box<Node>,
        drag: Drag,
    },
    /// A thin bar filled to `value` (0 to 1), in the colour of `tone` (`Normal` takes the accent).
    Progress {
        value: f32,
        width: f32,
        tone: Tone,
    },
    /// A ring `size` DIPs wide, filled clockwise from the top to `value` (0 to 1) in the colour of `tone` (`Normal`
    /// takes the accent), with `content` in its middle.
    Ring {
        value: f32,
        size: f32,
        tone: Tone,
        content: Box<Node>,
    },
    /// A part of a look that answers on its own, such as a task button or a tray icon: clicks, the pointer resting
    /// on it, and dragging it along go to its Bit's `item_*` methods with `key`. `state` tints its background.
    Item {
        content: Box<Node>,
        key: String,
        label: String,
        state: ItemState,
    },
    /// A live preview of a window, drawn by Windows into this box (keeping the window's shape, centred). Surfaces
    /// that cannot show previews leave the box empty.
    Thumbnail {
        window: isize,
        width: f32,
        height: f32,
    },
    /// `base` with `badge` over its bottom-right corner, such as an app icon with an unread count.
    Badged {
        base: Box<Node>,
        badge: Box<Node>,
    },
    Spacer(f32),
}

impl Node {
    pub fn text(text: impl Into<String>) -> Text {
        Text { text: text.into(), ..Text::default() }
    }

    pub fn icon(glyph: char) -> Self {
        Self::Icon { glyph, size: TextSize::Body, tone: Tone::Normal }
    }

    pub fn icon_sized(glyph: char, size: TextSize, tone: Tone) -> Self {
        Self::Icon { glyph, size, tone }
    }

    pub fn row(children: impl IntoIterator<Item = Node>) -> Self {
        Self::Row { children: children.into_iter().collect(), gap: None }
    }

    pub fn column(children: impl IntoIterator<Item = Node>) -> Self {
        Self::Column { children: children.into_iter().collect(), gap: None, align: Align::Start }
    }

    pub fn card(content: Node) -> Self {
        Self::Group { content: Box::new(content), style: GroupStyle::Card }
    }

    pub fn segments(content: Node) -> Self {
        Self::Group { content: Box::new(content), style: GroupStyle::Segments }
    }

    pub fn raised(content: Node) -> Self {
        Self::Group { content: Box::new(content), style: GroupStyle::Raised }
    }

    pub fn cell(content: Node) -> Self {
        Self::Group { content: Box::new(content), style: GroupStyle::Cell }
    }

    pub fn button(content: Node, label: impl Into<String>, action: Action) -> Self {
        Self::Button { content: Box::new(content), action, label: label.into(), filled: false, on: None }
    }

    /// A button showing only an icon; `label` names it for tooltips and screen readers.
    pub fn icon_button(glyph: char, label: impl Into<String>, action: Action) -> Self {
        Self::button(Self::icon(glyph), label, action)
    }

    /// A text field `width` DIPs wide whose typing runs `on_change`.
    pub fn input(value: &str, placeholder: &str, on_change: impl Into<String>, width: f32) -> Self {
        Self::Input {
            value: value.to_string(),
            placeholder: placeholder.to_string(),
            on_change: on_change.into(),
            on_submit: None,
            label: placeholder.to_string(),
            width,
        }
    }

    /// A thin bar filled to `value`, in the accent colour.
    pub fn progress(value: f32, width: f32) -> Self {
        Self::Progress { value, width, tone: Tone::Normal }
    }

    /// An item `key` of its Bit, showing `content`.
    pub fn item(content: Node, key: impl Into<String>, label: impl Into<String>, state: ItemState) -> Self {
        Self::Item { content: Box::new(content), key: key.into(), label: label.into(), state }
    }

    /// `row` with `buttons` that show only while it is pointed at.
    pub fn quiet(row: Node, buttons: Node, gap: f32) -> Self {
        Self::Quiet { row: Box::new(row), buttons: Box::new(buttons), gap, rest: None, width: None }
    }

    /// Has the buttons of a `quiet` row end `width` DIPs from its left, so those of a list line up; does nothing to
    /// other nodes.
    pub fn across(mut self, to: f32) -> Self {
        if let Self::Quiet { width, .. } = &mut self {
            *width = Some(to);
        }
        self
    }

    /// Shows `text` at the right of a `quiet` row while its buttons do not; does nothing to other nodes.
    pub fn resting(mut self, text: Text) -> Self {
        if let Self::Quiet { rest, .. } = &mut self {
            *rest = Some(Box::new(text.into()));
        }
        self
    }

    /// Lets this button be dragged out, carrying `drag`.
    pub fn draggable(self, drag: Drag) -> Self {
        Self::Drag { content: Box::new(self), drag }
    }

    /// Sets what Enter runs on a text field; does nothing to other nodes.
    pub fn on_submit(mut self, command: impl Into<String>) -> Self {
        if let Self::Input { on_submit, .. } = &mut self {
            *on_submit = Some(command.into());
        }
        self
    }

    /// The same look with nothing to press, type in or drag: buttons and items become their content, sliders a
    /// progress bar, text fields their text, list items lose their action. For a look shown as a picture of itself,
    /// such as a Bit in Tune's preview of the Bar.
    pub fn inert(self) -> Self {
        let all = |nodes: Vec<Node>| nodes.into_iter().map(Node::inert).collect();
        match self {
            Node::Row { children, gap } => Node::Row { children: all(children), gap },
            Node::Wrap { children, gap } => Node::Wrap { children: all(children), gap },
            Node::Column { children, gap, align } => Node::Column { children: all(children), gap, align },
            Node::Grid { columns, cells } => Node::Grid { columns, cells: all(cells) },
            Node::Group { content, style } => Node::Group { content: Box::new(content.inert()), style },
            Node::LeaveRoom { content, room } => Node::LeaveRoom { content: Box::new(content.inert()), room },
            Node::Button { content, .. }
            | Node::Submit { content, .. }
            | Node::Drag { content, .. }
            | Node::Item { content, .. } => content.inert(),
            Node::Slider { value, width, tone, .. } => Node::Progress { value, width, tone },
            Node::Switch { on, .. } => Node::text(if on { "On" } else { "Off" }).into(),
            Node::Input { value, placeholder, width, .. } | Node::Area { value, placeholder, width, .. } => {
                let empty = value.is_empty();
                Node::text(if empty { placeholder } else { value })
                    .tone(if empty { Tone::Muted } else { Tone::Normal })
                    .max_width(width)
                    .into()
            }
            Node::List(items) => Node::List(
                items.into_iter().map(|i| ListItem { content: i.content.inert(), action: None, ..i }).collect(),
            ),
            Node::Glow { content, colour, centre, reach } => {
                Node::Glow { content: Box::new(content.inert()), colour, centre, reach }
            }
            Node::Accented { content, colour } => Node::Accented { content: Box::new(content.inert()), colour },
            Node::Quiet { row, buttons, gap, rest, width } => {
                Node::Quiet { row: Box::new(row.inert()), buttons: Box::new(buttons.inert()), gap, rest, width }
            }
            Node::Ring { value, size, tone, content } => {
                Node::Ring { value, size, tone, content: Box::new(content.inert()) }
            }
            Node::Badged { base, badge } => {
                Node::Badged { base: Box::new(base.inert()), badge: Box::new(badge.inert()) }
            }
            other => other,
        }
    }

    /// Every piece of text in the tree, depth first. Handy in tests.
    pub fn texts(&self) -> Vec<&str> {
        let mut out = Vec::new();
        self.visit(&mut |node| {
            if let Node::Text(t) = node {
                out.push(t.text.as_str());
            }
        });
        out
    }

    /// Every action reachable from the tree (buttons, list items, sliders as their command), depth first.
    pub fn actions(&self) -> Vec<Action> {
        let mut out = Vec::new();
        self.visit(&mut |node| match node {
            Node::Button { action, .. } | Node::Switch { action, .. } => out.push(action.clone()),
            Node::List(items) => out.extend(items.iter().filter_map(|i| i.action.clone())),
            Node::Slider { command, .. } => out.push(Action::command(command.clone())),
            Node::Area { on_change, .. } => out.push(crate::controls::typed(on_change, "")),
            Node::Input { on_change, on_submit, .. } => {
                out.push(Action::command(on_change.clone()));
                out.extend(on_submit.iter().map(|s| Action::command(s.clone())));
            }
            _ => {}
        });
        out
    }

    /// Visits each node, including inert content and decorations, in document order.
    pub fn visit<'a>(&'a self, f: &mut impl FnMut(&'a Node)) {
        f(self);
        match self {
            Node::Row { children, .. }
            | Node::Wrap { children, .. }
            | Node::Column { children, .. }
            | Node::Grid { cells: children, .. } => children.iter().for_each(|c| c.visit(f)),
            Node::Group { content, .. }
            | Node::Glow { content, .. }
            | Node::Accented { content, .. }
            | Node::Ring { content, .. }
            | Node::LeaveRoom { content, .. } => content.visit(f),
            Node::Button { content, .. }
            | Node::Submit { content, .. }
            | Node::Drag { content, .. }
            | Node::Item { content, .. } => content.visit(f),
            Node::Badged { base, badge } => {
                base.visit(f);
                badge.visit(f);
            }
            Node::Quiet { row, buttons, rest, .. } => {
                row.visit(f);
                if let Some(rest) = rest {
                    rest.visit(f);
                }
                buttons.visit(f);
            }
            Node::List(items) => items.iter().for_each(|i| i.content.visit(f)),
            _ => {}
        }
    }
}
