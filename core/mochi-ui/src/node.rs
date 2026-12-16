//! The element tree Bits and surfaces build: text, icons, buttons, sliders, lists and grids, laid out by `layout`.

use mochi_core::command::Action;
use mochi_core::events::IconRef;
use mochi_glaze::TextSize;

/// Which palette colour text or an icon takes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Tone {
    #[default]
    Normal,
    Muted,
    Accent,
    Warning,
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
    pub tone: Tone,
    /// Widest the text may be, in DIPs.
    pub max_width: Option<f32>,
}

impl Text {
    pub fn size(mut self, size: TextSize) -> Self {
        self.size = size;
        self
    }

    pub fn bold(mut self) -> Self {
        self.bold = true;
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

#[derive(Clone, Debug, PartialEq)]
pub enum Node {
    Text(Text),
    /// A glyph from the icon font (`glyph::*`).
    Icon {
        glyph: char,
        size: TextSize,
        tone: Tone,
    },
    /// An application's own icon, `size` DIPs square.
    AppIcon {
        icon: IconRef,
        size: f32,
    },
    /// Children side by side, centred vertically. `gap` None takes the theme's gap.
    Row {
        children: Vec<Node>,
        gap: Option<f32>,
    },
    /// Children stacked.
    Column {
        children: Vec<Node>,
        gap: Option<f32>,
        align: Align,
    },
    Button {
        content: Box<Node>,
        action: Action,
        label: String,
        /// Accent-filled instead of plain.
        filled: bool,
    },
    /// A horizontal slider; changing it runs `command` with the new value (0 to 1) as argument.
    Slider {
        value: f32,
        command: String,
        label: String,
        width: f32,
    },
    List(Vec<ListItem>),
    /// Cells in rows of `columns`, every cell as wide as the widest.
    Grid {
        columns: u16,
        cells: Vec<Node>,
    },
    /// A thin bar filled to `value` (0 to 1).
    Progress {
        value: f32,
        width: f32,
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

    pub fn button(content: Node, label: impl Into<String>, action: Action) -> Self {
        Self::Button { content: Box::new(content), action, label: label.into(), filled: false }
    }

    /// A button showing only an icon; `label` names it for tooltips and screen readers.
    pub fn icon_button(glyph: char, label: impl Into<String>, action: Action) -> Self {
        Self::button(Self::icon(glyph), label, action)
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
            Node::Button { action, .. } => out.push(action.clone()),
            Node::List(items) => out.extend(items.iter().filter_map(|i| i.action.clone())),
            Node::Slider { command, .. } => out.push(Action::command(command.clone())),
            _ => {}
        });
        out
    }

    fn visit<'a>(&'a self, f: &mut impl FnMut(&'a Node)) {
        f(self);
        match self {
            Node::Row { children, .. } | Node::Column { children, .. } | Node::Grid { cells: children, .. } => {
                children.iter().for_each(|c| c.visit(f))
            }
            Node::Button { content, .. } => content.visit(f),
            Node::List(items) => items.iter().for_each(|i| i.content.visit(f)),
            _ => {}
        }
    }
}
