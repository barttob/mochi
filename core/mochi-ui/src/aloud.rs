//! A window in words (`Scene`), for screen readers: what is in it, where, and what can be done with it. A laid-out look
//! becomes one by itself (`Scene::add`); surfaces that draw their own list what they drew.
//!
//! `mochi_windows::reader` gives scenes to UI Automation, and what a reader wants done comes back as an `Act`.

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};

use mochi_core::command::{Action, Invocation};

use crate::draw::{DrawOp, Hit, HitTarget, Laid, RectF};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Role {
    #[default]
    Window,
    Group,
    /// With `Node::chosen`, a switch: on or off.
    Button,
    /// The heading of a column.
    Heading,
    /// A line in which text is typed.
    Field,
    Slider,
    List,
    Item,
    /// The row of tabs, and one of them.
    Tabs,
    Tab,
    Text,
}

/// One thing in the window.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Node {
    /// The same for the same thing from one scene to the next, and not 0 (`id_of`).
    pub id: u64,
    /// The index of what it is in; that comes before it. The first node is the window.
    pub parent: usize,
    pub role: Role,
    pub name: String,
    /// What else there is to know, after the name.
    pub help: String,
    /// Left, top, width and height in pixels from the window's top left; None when it is out of sight.
    pub rect: Option<[f64; 4]>,
    pub disabled: bool,
    /// Whether the keyboard can be there.
    pub focusable: bool,
    /// Whether it is chosen or on, for what can be.
    pub chosen: Option<bool>,
    /// Which one of how many it is, from 1, when not all are in the scene.
    pub place: Option<(usize, usize)>,
    /// Whether there is something to do with it, as with a click.
    pub acts: bool,
    /// For a field.
    pub text: Option<String>,
    /// For a slider, in percent.
    pub level: Option<f64>,
    /// For a list that scrolls: how far it is and how much of it is in sight, in percent.
    pub scroll: Option<(f64, f64)>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Scene {
    pub nodes: Vec<Node>,
    /// The id of what has the keyboard, while the window is in front.
    pub focus: Option<u64>,
}

/// What a reader wants done with a node.
#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    Focus,
    /// As a click does.
    Do,
    /// Choose it alone, too, or no longer.
    Choose,
    Add,
    Remove,
    /// Bring it into sight.
    Show,
    /// Scroll the list by its height, or a tenth of that; down when true.
    Page(bool),
    Step(bool),
    /// Scroll the list to so many percent.
    ScrollTo(f64),
    Type(String),
    /// Move the slider to so many percent.
    Set(f64),
}

/// Where a look is in the window.
#[derive(Clone, Copy, Debug, Default)]
pub struct Spot {
    /// The index of the node it is in.
    pub parent: usize,
    /// Tells its nodes from those of other looks in the same window.
    pub seed: u64,
    /// From the window's top left, DIPs.
    pub offset: (f32, f32),
    /// Pixels per DIP.
    pub scale: f32,
    /// The part of the window it shows in, DIPs; all of it when None.
    pub clip: Option<RectF>,
}

impl Spot {
    /// `rect` of the look in window pixels; None when nothing of it shows.
    pub fn pixels(&self, rect: RectF) -> Option<[f64; 4]> {
        let mut rect = rect.offset(self.offset.0, self.offset.1);
        if let Some(clip) = self.clip {
            let (x, y) = (rect.x.max(clip.x), rect.y.max(clip.y));
            let (right, bottom) = (rect.right().min(clip.right()), rect.bottom().min(clip.bottom()));
            rect = RectF::new(x, y, right - x, bottom - y);
        }
        let pixels = |v: f32| f64::from(v * self.scale);
        (rect.w > 0.0 && rect.h > 0.0).then(|| [pixels(rect.x), pixels(rect.y), pixels(rect.w), pixels(rect.h)])
    }
}

/// The id of whatever `what` tells from all else in the window.
pub fn id_of(what: impl Hash) -> u64 {
    let mut hasher = DefaultHasher::new();
    what.hash(&mut hasher);
    hasher.finish().max(2)
}

/// The window itself, the first node of every scene.
pub const WINDOW: u64 = 1;

impl Scene {
    pub fn window(name: impl Into<String>) -> Self {
        let window = Node { id: WINDOW, name: name.into(), ..Node::default() };
        Self { nodes: vec![window], focus: Some(WINDOW) }
    }

    /// Adds a node and returns its index, for what is in it.
    pub fn push(&mut self, node: Node) -> usize {
        self.nodes.push(node);
        self.nodes.len() - 1
    }

    /// Gives a list the place of what is in it.
    pub fn enclose(&mut self, list: usize) {
        let inside = self.nodes.iter().skip(1).filter(|node| node.parent == list).filter_map(|node| node.rect);
        let around = |a: [f64; 4], b: [f64; 4]| {
            let (x, y) = (a[0].min(b[0]), a[1].min(b[1]));
            [x, y, (a[0] + a[2]).max(b[0] + b[2]) - x, (a[1] + a[3]).max(b[1] + b[3]) - y]
        };
        self.nodes[list].rect = inside.reduce(around);
    }

    /// Adds a look's controls, with the texts between them. `focus` is the control with the keyboard.
    pub fn add(&mut self, laid: &Laid, spot: &Spot, focus: Option<usize>) {
        let ids = ids(&laid.hits, spot.seed);
        self.add_part(&laid.ops, &laid.hits, &ids, spot);
        if let Some(id) = focus.and_then(|focus| ids.get(focus)) {
            self.focus = Some(*id);
        }
    }

    /// Adds some of a look's controls, whose `ids` are given, and the texts of its `ops`, in the order they are read.
    pub fn add_part(&mut self, ops: &[DrawOp], hits: &[Hit], ids: &[u64], spot: &Spot) {
        // What is written on a control is read with it, and the rest by itself.
        let mut on: Vec<Vec<&str>> = vec![Vec::new(); hits.len()];
        let mut free = Vec::new();
        for (rect, text) in ops.iter().filter_map(words) {
            let (x, y) = (rect.x + rect.w / 2.0, rect.y + rect.h / 2.0);
            // A text in the place of quiet buttons belongs to their row, not to the button it lies on.
            let quiet = hits.iter().filter_map(|hit| hit.quiet).find(|quiet| quiet.is_rest(rect));
            let hit = match quiet {
                Some(quiet) => {
                    hits.iter().position(|hit| hit.quiet.is_none() && quiet.row.contains(hit.rect.x, hit.rect.y))
                }
                None => hits.iter().rposition(|hit| hit.rect.contains(x, y)),
            };
            match hit {
                Some(hit) => on[hit].push(text),
                None => free.push((rect, text)),
            }
        }
        let mut free = free.into_iter().enumerate().peekable();
        let text = |(at, (rect, text)): (usize, (RectF, &str))| Node {
            id: id_of((spot.seed, "text", at)),
            parent: spot.parent,
            role: Role::Text,
            name: text.into(),
            rect: spot.pixels(rect),
            ..Node::default()
        };
        for ((hit, id), written) in hits.iter().zip(ids).zip(on) {
            let mut last: Option<RectF> = None;
            while let Some(before) = free.next_if(|(_, (rect, _))| {
                let middle = rect.y + rect.h / 2.0;
                let beside = rect.x < hit.rect.x;
                // Text beside a button goes on to its last line, even if that is below the button.
                let goes_on = last
                    .is_some_and(|last| (last.x - rect.x).abs() < 0.5 && (last.bottom() - rect.y).abs() < rect.h / 2.0);
                middle < hit.rect.y || beside && (middle < hit.rect.bottom() || goes_on)
            }) {
                last = Some(before.1.0);
                self.nodes.push(text(before));
            }
            self.nodes.push(control(hit, *id, &written, spot));
        }
        self.nodes.extend(free.map(text));
    }
}

/// The words of a text; None for icons, which are texts in the icon font.
fn words(op: &DrawOp) -> Option<(RectF, &str)> {
    let (DrawOp::Text { rect, text, .. } | DrawOp::Turned { rect, text, .. }) = op else { return None };
    let icon = |c: char| ('\u{E000}'..='\u{F8FF}').contains(&c) || c.is_whitespace();
    (!text.chars().all(icon)).then_some((*rect, text.trim()))
}

fn control(hit: &Hit, id: u64, written: &[&str], spot: &Spot) -> Node {
    let node = Node {
        id,
        parent: spot.parent,
        role: Role::Button,
        rect: spot.pixels(hit.rect),
        focusable: true,
        chosen: hit.on,
        ..Node::default()
    };
    let label = hit.label.trim();
    let lower = label.to_lowercase();
    let rest: Vec<&str> = written.iter().copied().filter(|text| !lower.contains(&text.to_lowercase())).collect();
    let (name, help) =
        if label.is_empty() { (rest.join(", "), String::new()) } else { (label.into(), rest.join(", ")) };
    match &hit.target {
        HitTarget::Action(_) | HitTarget::Item { .. } | HitTarget::Submit => Node { name, help, acts: true, ..node },
        HitTarget::Slider { value, .. } => {
            Node { role: Role::Slider, name, level: Some((f64::from(*value) * 100.0).round()), ..node }
        }
        // What is written in it is its text or its label.
        HitTarget::Input { value, .. } => Node { role: Role::Field, name, text: Some(value.clone()), ..node },
    }
}

/// The ids of a look's controls: the same for a control that does the same, wherever it has moved.
pub fn ids(hits: &[Hit], seed: u64) -> Vec<u64> {
    let mut seen: HashMap<u64, usize> = HashMap::new();
    let id = |hit: &Hit| {
        let id = match &hit.target {
            HitTarget::Action(Action::Command(invocation)) => {
                let arg = invocation.arg.as_deref().filter(|arg| !is_switch(arg));
                id_of((seed, "command", &invocation.name, arg))
            }
            HitTarget::Action(Action::Open(what)) => id_of((seed, "open", what)),
            HitTarget::Action(Action::Run(line)) => id_of((seed, "run", line)),
            HitTarget::Slider { command, .. } => id_of((seed, "slider", command)),
            HitTarget::Item { key } => id_of((seed, "item", key)),
            HitTarget::Input { on_change, .. } => id_of((seed, "input", on_change)),
            HitTarget::Submit => id_of((seed, "submit", &hit.label)),
        };
        let times = seen.entry(id).or_default();
        *times += 1;
        if *times == 1 { id } else { id_of((id, *times)) }
    };
    hits.iter().map(id).collect()
}

/// An argument that says which way a switch goes: pressing it turns it into the other.
pub(crate) fn is_switch(arg: &str) -> bool {
    matches!(arg, "on" | "off" | "true" | "false")
}

/// What an `Act` means for a look.
#[derive(Clone, Debug, PartialEq)]
pub enum Wish {
    /// Move the keyboard to this control.
    Focus(usize),
    /// Move it there and press Enter.
    Press(usize),
    Run(Action),
}

/// What a reader wants of the control with this id; None when it is not in the look, or takes no such thing.
pub fn wish(laid: &Laid, seed: u64, id: u64, act: &Act) -> Option<Wish> {
    let index = ids(&laid.hits, seed).iter().position(|known| *known == id)?;
    Some(match (act, &laid.hits[index].target) {
        (Act::Do, _) => Wish::Press(index),
        (Act::Focus | Act::Choose | Act::Show, _) => Wish::Focus(index),
        (Act::Type(text), HitTarget::Input { on_change, .. }) => Wish::Run(crate::controls::typed(on_change, text)),
        (Act::Set(percent), HitTarget::Slider { command, .. }) => {
            let value = (percent / 100.0).clamp(0.0, 1.0);
            Wish::Run(Action::Command(Invocation::parse(&format!("{command} {value:.3}"))))
        }
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::tests::FixedMeasure;
    use crate::{Node as Look, glyph, layout};
    use mochi_glaze::Theme;

    fn laid(look: &Look) -> Laid {
        layout(look, 400.0, &Theme::default(), &FixedMeasure)
    }

    fn scene(laid: &Laid, focus: Option<usize>) -> Scene {
        let mut scene = Scene::window("Test");
        scene.add(laid, &Spot { scale: 2.0, ..Spot::default() }, focus);
        scene
    }

    #[test]
    fn a_look_is_read_in_order_with_words_on_controls_once() {
        let label = |text: &str| Look::from(Look::text(text));
        let wifi = Look::column([label("Wi-Fi"), label("Home")]);
        let look = Look::column([
            Look::row([Look::icon(glyph::NETWORK), label("Network")]),
            Look::row([label("Connected"), Look::button(wifi, "Wi-Fi, on", Action::command("network.wifi off"))]),
            Look::icon_button(glyph::CLOSE, "Close", Action::command("blob.close")),
            label("Bye"),
        ]);
        let laid = laid(&look);
        let scene = scene(&laid, Some(1));
        let read: Vec<_> = scene.nodes.iter().map(|n| (n.role, n.name.as_str(), n.help.as_str())).collect();
        let expected = [
            (Role::Window, "Test", ""),
            (Role::Text, "Network", ""),
            (Role::Text, "Connected", ""),
            (Role::Button, "Wi-Fi, on", "Home"),
            (Role::Button, "Close", ""),
            (Role::Text, "Bye", ""),
        ];
        assert_eq!(read, expected);
        assert_eq!(scene.focus, Some(scene.nodes[4].id));
        let rect = laid.hits[1].rect;
        assert_eq!(scene.nodes[4].rect.unwrap()[1], f64::from(rect.y * 2.0));
    }

    #[test]
    fn text_beside_a_button_is_read_to_its_end() {
        let label = |text: &str| Look::from(Look::text(text));
        let lines = Look::Column {
            children: ["One", "Two", "Three"].map(label).into(),
            gap: Some(0.0),
            align: crate::Align::Start,
        };
        let go = Look::icon_button(glyph::CLOSE, "Go", Action::command("tune.open"));
        let mut laid = laid(&Look::row([lines, go]));
        // At the top of the row, as Tune has it.
        laid.hits[0].rect.y = 0.0;
        laid.hits[0].rect.h = 20.0;
        let names: Vec<_> = scene(&laid, None).nodes.into_iter().map(|node| node.name).collect();
        assert_eq!(names, ["Test", "One", "Two", "Three", "Go"]);
    }

    #[test]
    fn a_switch_stays_the_same_thing_and_doubles_are_told_apart() {
        let switch = |on: bool| {
            let action = Action::parse(if on { "network.wifi off" } else { "network.wifi on" });
            laid(&Look::Switch { on, action, label: "Wi-Fi".into() })
        };
        let (on, off) = (scene(&switch(true), None), scene(&switch(false), None));
        assert_eq!(on.nodes[1].id, off.nodes[1].id);
        assert_eq!((on.nodes[1].chosen, off.nodes[1].chosen), (Some(true), Some(false)));
        assert_eq!(on.focus, Some(WINDOW), "nothing in it has the keyboard");

        let same = || Look::button(Look::text("x").into(), "x", Action::command("tray.windows"));
        let ids = ids(&laid(&Look::row([same(), same()])).hits, 0);
        assert_ne!(ids[0], ids[1]);
    }

    #[test]
    fn wishes_reach_the_control_that_was_meant() {
        let slider = Look::Slider {
            value: 0.254,
            duration_ms: None,
            tone: crate::Tone::Normal,
            command: "audio.app 7".into(),
            label: "Spotify".into(),
            width: 200.0,
        };
        let laid = laid(&Look::column([slider, Look::input("mil", "Add a to-do", "bit.todo.type", 200.0)]));
        let scene = scene(&laid, None);
        let (slider, field) = (&scene.nodes[1], &scene.nodes[2]);
        assert_eq!((slider.role, slider.level), (Role::Slider, Some(25.0)));
        assert_eq!((field.name.as_str(), field.text.as_deref()), ("Add a to-do", Some("mil")));
        let wish = |id, act| super::wish(&laid, 0, id, &act);
        let run = |command: &str| Some(Wish::Run(Action::Command(Invocation::parse(command))));
        assert_eq!(wish(slider.id, Act::Set(50.0)), run("audio.app 7 0.500"));
        assert_eq!(wish(field.id, Act::Type("milk and tea".into())), run("bit.todo.type milk and tea"));
        assert_eq!(wish(field.id, Act::Focus), Some(Wish::Focus(1)));
        assert_eq!(wish(slider.id, Act::Type("x".into())), None);
        assert_eq!(wish(99, Act::Do), None, "gone");
    }

    #[test]
    fn what_scrolled_away_has_no_place() {
        let clip = RectF::new(0.0, 10.0, 100.0, 50.0);
        let spot = Spot { offset: (0.0, 10.0), scale: 1.0, clip: Some(clip), ..Spot::default() };
        assert_eq!(spot.pixels(RectF::new(5.0, 40.0, 20.0, 20.0)), Some([5.0, 50.0, 20.0, 10.0]));
        assert_eq!(spot.pixels(RectF::new(5.0, 60.0, 20.0, 20.0)), None);
    }
}
