//! A Mod's elements as Mochi's, and what shows while a Mod has none of its own.

use std::collections::BTreeMap;
use std::sync::Arc;

use mochi_core::command::Action;
use mochi_core::events::Event;
use mochi_core::mods::{
    self, Align, Control, Controls, Element, Item, Level, Looks, Permissions, Press, Said, Short, Size, State, Status,
    Tone, Value, control,
};
use mochi_glaze::TextSize;
use mochi_ui::{ListItem, Node, glyph};

use crate::bit::{self, Activity};

/// Widest a line of Mochi's own words is, in characters.
const LINE: usize = 46;

fn size(size: Size) -> TextSize {
    match size {
        Size::Caption => TextSize::Caption,
        Size::Body => TextSize::Body,
        Size::Subtitle => TextSize::Subtitle,
        Size::Title => TextSize::Title,
    }
}

fn tone(tone: Tone) -> mochi_ui::Tone {
    match tone {
        Tone::Normal => mochi_ui::Tone::Normal,
        Tone::Muted => mochi_ui::Tone::Muted,
        Tone::Accent => mochi_ui::Tone::Accent,
        Tone::Warning => mochi_ui::Tone::Warning,
    }
}

/// Turns the elements of the Bit `bit` into nodes, its controls showing `controls`.
struct Turner<'a> {
    bit: &'a str,
    controls: &'a BTreeMap<String, Control>,
}

impl Turner<'_> {
    fn nodes(&self, elements: &[Element]) -> Vec<Node> {
        elements.iter().map(|element| self.node(element)).collect()
    }

    fn value(&self, id: &str) -> Option<&Value> {
        self.controls.get(id).map(|control| &control.value)
    }

    fn press(&self, id: &str) -> Action {
        Action::command(control(self.bit, "press", id))
    }

    fn node(&self, element: &Element) -> Node {
        match element {
            Element::Text { text, size: s, tone: t, bold, heading, max_width } => Node::Text(mochi_ui::Text {
                text: text.clone(),
                size: size(*s),
                bold: *bold,
                heading: *heading,
                tone: tone(*t),
                max_width: *max_width,
                shaded: false,
            }),
            Element::Icon { icon, size: s, tone: t } => Node::icon_sized(*icon, size(*s), tone(*t)),
            Element::Row { children, gap } => Node::Row { children: self.nodes(children), gap: *gap },
            Element::Wrap { children, gap } => Node::Wrap { children: self.nodes(children), gap: *gap },
            Element::Column { children, gap, align } => Node::Column {
                children: self.nodes(children),
                gap: *gap,
                align: match align {
                    Align::Start => mochi_ui::Align::Start,
                    Align::Centre => mochi_ui::Align::Centre,
                    Align::End => mochi_ui::Align::End,
                },
            },
            Element::Grid { columns, children } => Node::Grid { columns: *columns, cells: self.nodes(children) },
            Element::Card(content) => Node::card(self.node(content)),
            Element::Progress { value, width, tone: t } => {
                Node::Progress { value: *value, width: *width, tone: tone(*t) }
            }
            Element::Spacer(size) => Node::Spacer(*size),
            Element::Button { press, content, label, filled } => Node::Button {
                content: Box::new(self.node(content)),
                action: match press {
                    Press::Id(id) => self.press(id),
                    // `mods::parse` lets only web addresses through.
                    Press::Link(link) => Action::Open(link.clone()),
                },
                label: label.clone(),
                filled: *filled,
                on: None,
            },
            Element::Switch { id, on, label } => {
                let on = if let Some(Value::On(on)) = self.value(id) { *on } else { *on };
                let name = control(self.bit, "set", id);
                let action = Action::Command(mochi_core::command::Invocation::with_arg(name, (!on).to_string()));
                Node::Switch { on, action, label: label.clone() }
            }
            Element::Slider { id, value, width, label } => {
                let value = if let Some(Value::Level(value)) = self.value(id) { *value } else { *value };
                // Dragging a slider changes the text after it, so it always has one of its own.
                Node::row([
                    Node::Slider {
                        value,
                        duration_ms: None,
                        command: control(self.bit, "set", id),
                        label: label.clone(),
                        width: *width,
                        tone: mochi_ui::Tone::Normal,
                    },
                    Node::text(format!("{}%", (100.0 * value).round())).tone(mochi_ui::Tone::Muted).into(),
                ])
            }
            Element::Input { id, value, placeholder, width, label } => {
                let value = if let Some(Value::Text(text)) = self.value(id) { text } else { value };
                Node::Input {
                    value: value.clone(),
                    placeholder: placeholder.clone(),
                    on_change: control(self.bit, "set", id),
                    on_submit: Some(control(self.bit, "submit", id)),
                    label: label.clone(),
                    width: *width,
                }
            }
            Element::List(items) => Node::List(items.iter().map(|item| self.item(item)).collect()),
        }
    }

    fn item(&self, item: &Item) -> ListItem {
        ListItem {
            content: self.node(&item.content),
            action: item.id.as_ref().map(|id| self.press(id)),
            label: item.label.clone(),
            selected: item.selected,
        }
    }
}

/// An element with nothing to press.
fn plain(element: &Element) -> Node {
    Turner { bit: "", controls: &BTreeMap::new() }.node(element)
}

pub fn short(short: &Short) -> Activity {
    let level = match short.level {
        Level::Ambient => bit::Level::Ambient,
        Level::Running => bit::Level::Running,
        Level::Alert => bit::Level::Alert,
    };
    Activity { look: plain(&short.look), level }
}

pub fn waiting() -> Node {
    Node::text("…").tone(mochi_ui::Tone::Muted).into()
}

pub fn closed(state: &State) -> Node {
    let (icon, warn) = match &state.status {
        Status::Running => return state.looks.closed.as_ref().map_or_else(waiting, plain),
        Status::Starting | Status::Again(_) => return waiting(),
        Status::Waiting => (glyph::LOCK, mochi_ui::Tone::Muted),
        Status::Missing(_) | Status::Off(_) => (glyph::WARNING, mochi_ui::Tone::Warning),
    };
    Node::row([
        Node::icon_sized(icon, TextSize::Body, warn),
        Node::text(&state.title).tone(mochi_ui::Tone::Muted).max_width(160.0).into(),
    ])
}

/// The Mod's open look, or why there is none and what the user can do about it.
pub fn open(bit: &str, state: &State, controls: &BTreeMap<String, Control>) -> Option<Node> {
    let (why, off) = match &state.status {
        Status::Running => return state.looks.open.as_ref().map(|open| Turner { bit, controls }.node(open)),
        Status::Starting | Status::Again(_) => return None,
        Status::Waiting => ("This Mod is not switched on. Tune shows what it asks to do.".to_string(), false),
        Status::Missing(why) => (why.clone(), false),
        Status::Off(why) => (format!("Stopped after breaking four times: {why}."), true),
    };
    let button = |text: &str, action| Node::raised(Node::button(Node::text(text).into(), text, action));
    let mut buttons = Vec::new();
    if off {
        buttons.push(button("Start again", Action::command(format!("bit.{bit}.mod_start"))));
    }
    buttons.push(button("Open Tune", Action::command("tune.open")));
    let mut children = vec![Node::text(&state.title).heading().max_width(300.0).into()];
    children.extend(lines(&why).into_iter().map(|line| Node::text(line).tone(mochi_ui::Tone::Muted).into()));
    children.push(Node::row(buttons));
    Some(Node::column(children))
}

/// `text` over as many lines as it takes, a few at most.
fn lines(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for word in text.split_whitespace() {
        let count = out.len();
        match out.last_mut() {
            Some(line) if line.chars().count() + 1 + word.chars().count() <= LINE => {
                line.push(' ');
                line.push_str(word);
            }
            _ if count < 6 => out.push(word.into()),
            _ => break,
        }
    }
    out
}

/// A Mod that watches builds, in its own words.
pub fn sample() -> Vec<Event> {
    const LOOK: &str = concat!(
        r#"{"type":"look","closed":{"type":"row","children":[{"type":"icon","icon":"E930","tone":"accent"},"3 builds"]},"#,
        r#""tooltip":"3 builds, 1 running","live":{"look":{"type":"row","children":["main",{"type":"progress","value":0.6,"width":60}]}},"#,
        r#""tile":{"icon":"E930","title":"Builds","note":"1","line":"main is building"},"#,
        r#""open":{"type":"column","children":[{"type":"text","text":"Builds","heading":true,"size":"subtitle"},"#,
        r#"{"type":"input","id":"find","width":260,"label":"Find a build","placeholder":"Find a build"},"#,
        r#"{"type":"list","items":[{"id":"1","content":{"type":"row","children":[{"type":"icon","icon":"E73E","tone":"accent"},"#,
        r#"{"type":"text","text":"dev","max_width":180},{"type":"text","text":"2 min","tone":"muted"}]}},"#,
        r#"{"id":"2","selected":true,"content":{"type":"row","children":["main",{"type":"progress","value":0.6,"width":90}]}}]},"#,
        r#"{"type":"row","children":["Notify me",{"type":"switch","id":"notify","on":true,"label":"Notify me"}]},"#,
        r#"{"type":"slider","id":"speed","value":0.4,"width":200,"label":"How often"},"#,
        r#"{"type":"row","children":[{"type":"button","id":"retry","content":"Retry","filled":true},"#,
        r#"{"type":"button","id":"all","content":"All builds"}]}]}}"#
    );
    let mut looks = Looks::default();
    let mut controls = Controls::default();
    if let Ok(Said::Look(change)) = mods::parse(LOOK, &Permissions::default()) {
        looks.apply(*change);
        controls.look(looks.open.as_ref());
    }
    let peek = Short { look: looks.closed.clone().expect("the sample has a closed look"), level: Level::Alert };
    vec![
        Event::Mod(State {
            bit: "mod".into(),
            title: "Builds".into(),
            status: Status::Running,
            looks: Arc::new(looks),
            controls: Arc::new(controls.shown),
        }),
        Event::ModPeek { bit: "mod".into(), peek },
    ]
}
