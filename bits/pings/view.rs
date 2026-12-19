//! The Pings Bit's looks: a bell with a count on the Bar, notifications grouped by app when open, the history and
//! the apps given rules on pages of their own, and a one-row peek with a Copy button for login codes.

use std::collections::HashSet;

use mochi_core::command::{Action, Invocation};
use mochi_core::events::{Ping, PingRule, PingsAccess, PingsState};
use mochi_core::time::LocalTime;
use mochi_glaze::TextSize;
use mochi_ui::{Node, Tone, glyph};

use super::logic::{self, GROUP_ROWS, Quiet};

/// Text wider than this is cut, so a row keeps its buttons inside a popover.
const TEXT_WIDTH: f32 = 240.0;
const NOTE_WIDTH: f32 = 340.0;
/// Where Windows lets apps read notifications.
pub const SETTINGS: &str = "ms-settings:privacy-notifications";

/// Which page the open look shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Page {
    #[default]
    Main,
    History,
    Apps,
}

impl Page {
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "history" => Some(Page::History),
            "apps" => Some(Page::Apps),
            _ => None,
        }
    }
}

/// What the open look is drawn from.
pub struct Look<'a> {
    pub id: &'a str,
    pub state: &'a PingsState,
    pub search: &'a str,
    pub quiet: Option<Quiet>,
    /// Do not disturb, switched on by hand.
    pub manual: bool,
    pub now: Option<&'a LocalTime>,
    pub months: &'a [String; 12],
    /// Apps whose groups show every notification.
    pub expanded: &'a HashSet<String>,
}

impl Look<'_> {
    fn bit(&self, name: &str) -> Action {
        Action::command(format!("bit.{}.{name}", self.id))
    }

    fn bit_with(&self, name: &str, arg: &str) -> Action {
        Action::Command(Invocation::with_arg(format!("bit.{}.{name}", self.id), arg))
    }
}

pub fn closed(count: usize, quiet: bool) -> Node {
    let bell = Node::icon(if quiet { glyph::BELL_OFF } else { glyph::BELL });
    if count == 0 { bell } else { Node::row([bell, Node::text(count.to_string()).into()]) }
}

pub fn open(look: &Look, page: Page) -> Node {
    match page {
        Page::Main => main(look),
        Page::History => history(look),
        Page::Apps => apps(look),
    }
}

fn command(name: &str, arg: impl Into<String>) -> Action {
    Action::Command(Invocation::with_arg(name, arg))
}

fn muted(text: impl Into<String>) -> Node {
    Node::text(text).tone(Tone::Muted).max_width(NOTE_WIDTH).into()
}

fn text_button(text: &str, action: Action) -> Node {
    Node::button(Node::text(text).into(), text, action)
}

/// Starts or brings forward the app that sent a notification, as clicking it in Windows does.
fn open_app(ping: &Ping) -> Action {
    command("shell.launch", format!("shell:AppsFolder\\{}", ping.app))
}

/// A button that puts a login code on the clipboard.
pub fn copy_code(code: &str) -> Node {
    let content = Node::row([Node::icon_sized(glyph::COPY, TextSize::Body, Tone::Accent), Node::text(code).into()]);
    Node::button(content, format!("Copy {code}"), command("text.copy", code))
}

/// Why nothing can be read, and what to do about it; None when reading works.
fn access(state: &PingsState) -> Option<Node> {
    let text = match state.access {
        PingsAccess::Allowed => return None,
        PingsAccess::NoIdentity => {
            "Windows lets Mochi read notifications only when Mochi is installed with its identity package."
        }
        PingsAccess::Denied => "Windows does not let Mochi read notifications.",
        PingsAccess::Unavailable => "Windows' notification reader is not available.",
    };
    let mut lines = vec![Node::row([Node::icon_sized(glyph::WARNING, TextSize::Body, Tone::Warning), muted(text)])];
    if state.access == PingsAccess::Denied {
        lines.push(text_button("Open Windows settings", Action::Open(SETTINGS.into())));
    }
    Some(Node::column(lines))
}

fn main(look: &Look) -> Node {
    let state = look.state;
    let (dnd_glyph, dnd_label) =
        if look.manual { (glyph::BELL, "Turn off do not disturb") } else { (glyph::BELL_OFF, "Do not disturb") };
    let mut top = vec![
        Node::input(look.search, "Search notifications", format!("bit.{}.search", look.id), 200.0),
        Node::icon_button(dnd_glyph, dnd_label, look.bit("quiet")),
    ];
    if state.pings.iter().any(|p| p.current) {
        top.push(Node::button(Node::text("Clear").into(), "Clear all notifications", Action::command("pings.clear")));
    }
    let mut children = vec![Node::row(top)];
    children.extend(access(state));
    if let Some(quiet) = look.quiet {
        children.push(muted(format!("{} · no peeks", quiet.words())));
    }
    let groups = logic::groups(&state.pings, &state.rules, look.search);
    if groups.is_empty() {
        let empty = if look.search.trim().is_empty() { "No notifications" } else { "Nothing matches" };
        children.push(muted(empty));
    }
    let searching = !look.search.trim().is_empty();
    for group in &groups {
        let all = searching || look.expanded.contains(group.app);
        children.push(header(group));
        let shown = if all { group.pings.len() } else { group.pings.len().min(GROUP_ROWS) };
        let rows = group.pings[..shown].iter().map(|ping| row(look, ping, false));
        children.push(Node::Column { children: rows.collect(), gap: Some(2.0), align: Default::default() });
        let more = group.pings.len() - shown;
        if more > 0 {
            let text = format!("{more} more from {}", group.app_name);
            children.push(Node::button(muted(&text), text.clone(), look.bit_with("expand", group.app)));
        }
    }
    let mut footer = vec![text_button("History", look.bit_with("page", "history"))];
    if !state.rules.is_empty() {
        footer.push(text_button("Apps", look.bit_with("page", "apps")));
    }
    children.push(Node::row(footer));
    Node::column(children)
}

/// The app's name, and its switches: peeks on or off, and hiding it from Mochi.
fn header(group: &logic::Group) -> Node {
    let name = Node::text(logic::app_name(group.app_name)).bold().max_width(TEXT_WIDTH).into();
    if group.app.is_empty() {
        // Windows did not say which app sent these, so there is nothing to give a rule.
        return name;
    }
    let rule = |rule: PingRule| command("pings.rule", format!("{} {}", rule.name(), group.app));
    let (glyph, label, next) = match group.rule {
        PingRule::Quiet => (glyph::BELL, format!("Peek for {}", group.app_name), PingRule::Show),
        _ => (glyph::BELL_OFF, format!("No peeks for {}", group.app_name), PingRule::Quiet),
    };
    Node::row([
        name,
        Node::icon_button(glyph, label, rule(next)),
        Node::icon_button(glyph::HIDE, format!("Hide {}", group.app_name), rule(PingRule::Hide)),
    ])
}

/// Dismiss (or, in the history, forget) and Copy first, so a narrow popover cuts the text rather than the buttons;
/// the rest opens the app.
fn row(look: &Look, ping: &Ping, past: bool) -> Node {
    let id = ping.id.to_string();
    let mut children = vec![if past {
        Node::icon_button(glyph::CLOSE, "Forget", command("pings.forget", id))
    } else {
        Node::icon_button(glyph::CLOSE, "Dismiss", command("pings.dismiss", id))
    }];
    if let Some(code) = &ping.code {
        children.push(copy_code(code));
    }
    let time = logic::when(&ping.arrived, look.now, look.months);
    let first = if past { format!("{time} · {}", logic::app_name(&ping.app_name)) } else { time };
    let mut lines = vec![Node::row([
        Node::text(first).tone(Tone::Muted).into(),
        Node::text(&ping.title).max_width(TEXT_WIDTH - 60.0).into(),
    ])];
    let body = logic::first_line(&ping.body);
    if !body.is_empty() {
        lines.push(Node::text(body).size(TextSize::Caption).tone(Tone::Muted).max_width(TEXT_WIDTH).into());
    }
    if ping.app.is_empty() {
        children.push(Node::column(lines));
    } else {
        let label = format!("Open {}: {}", ping.app_name, ping.title);
        children.push(Node::button(Node::column(lines), label, open_app(ping)));
    }
    Node::row(children)
}

fn back(look: &Look, title: &str) -> Vec<Node> {
    vec![Node::icon_button(glyph::CHEVRON_LEFT, "Back", look.bit("back")), Node::text(title).bold().into()]
}

fn history(look: &Look) -> Node {
    let state = look.state;
    let mut top = back(look, "History");
    if state.pings.iter().any(|p| !p.current) {
        top.push(text_button("Forget all", Action::command("pings.forget_history")));
    }
    let search = Node::input(look.search, "Search history", format!("bit.{}.search", look.id), 260.0);
    let mut children = vec![Node::row(top), search];
    let (shown, more) = logic::history(&state.pings, &state.rules, look.search);
    if shown.is_empty() {
        let empty = if look.search.trim().is_empty() { "Nothing in history" } else { "Nothing matches" };
        children.push(muted(empty));
    }
    let rows = shown.into_iter().map(|ping| row(look, ping, true));
    children.push(Node::Column { children: rows.collect(), gap: Some(2.0), align: Default::default() });
    if more > 0 {
        children.push(muted(format!("{more} more · search to find them")));
    }
    Node::column(children)
}

fn apps(look: &Look) -> Node {
    let mut children = vec![Node::row(back(look, "Apps"))];
    if look.state.rules.is_empty() {
        children.push(muted("Every app's notifications show and peek"));
    }
    for (app, name, rule) in &look.state.rules {
        let what = match rule {
            PingRule::Show => "Shows",
            PingRule::Quiet => "No peeks",
            PingRule::Hide => "Hidden",
        };
        children.push(Node::row([
            Node::text(name).max_width(160.0).into(),
            Node::text(what).tone(Tone::Muted).into(),
            Node::button(
                Node::text("Show again").into(),
                format!("Show {name} again"),
                command("pings.rule", format!("show {app}")),
            ),
        ]));
    }
    Node::column(children)
}

/// The Blob's peek for a notification that just arrived: the app, its title and a Copy button for a login code.
pub fn peek(ping: &Ping) -> Node {
    let title = if ping.title.is_empty() { logic::first_line(&ping.body) } else { &ping.title };
    let mut children = vec![
        Node::icon_sized(glyph::BELL, TextSize::Body, Tone::Accent),
        Node::text(logic::app_name(&ping.app_name)).bold().max_width(120.0).into(),
        Node::text(title).max_width(220.0).into(),
    ];
    if let Some(code) = &ping.code {
        children.push(copy_code(code));
    }
    Node::row(children)
}
