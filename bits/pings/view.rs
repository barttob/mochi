//! The Pings Bit's looks: a bell with a count on the Bar, notifications grouped by app when open, the history and
//! the apps given rules on pages of their own, and a one-row peek with a Copy button for login codes.

use std::collections::HashSet;

use mochi_core::command::{Action, Invocation};
use mochi_core::events::{Ping, PingRule, PingsAccess, PingsState};
use mochi_core::time::{LocalTime, LocaleNames};
use mochi_glaze::TextSize;
use mochi_ui::node::GroupStyle;
use mochi_ui::{Align, Node, Tone, glyph};

use super::logic::{self, GROUP_ROWS, Quiet};
use crate::lane;

/// Match the Panel, with room for a card's inset and a trailing dismiss button.
const WIDTH: f32 = 376.0;
const NOTE_WIDTH: f32 = WIDTH - 20.0;
const TEXT_WIDTH: f32 = NOTE_WIDTH - 60.0;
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
    pub locale: &'a LocaleNames,
    /// Apps whose groups show every notification.
    pub expanded: &'a HashSet<String>,
    pub history_limit: usize,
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
    if count == 0 {
        return bell;
    }
    let tone = if quiet { Tone::Muted } else { Tone::Accent };
    Node::row([bell, Node::text(count.to_string()).bold().tone(tone).into()])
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

fn tile(content: Node, tone: Tone) -> Node {
    Node::Group { style: GroupStyle::Tile(tone), content: Box::new(content) }
}

fn emblem(icon: char, tone: Tone) -> Node {
    tile(Node::icon_sized(icon, TextSize::Body, tone), tone)
}

fn stack(children: Vec<Node>) -> Node {
    Node::Column { children, gap: Some(10.0), align: Align::Start }
}

fn empty(icon: char, message: &str) -> Node {
    let face = Node::Column {
        children: vec![emblem(icon, Tone::Muted), muted(message)],
        gap: Some(8.0),
        align: Align::Centre,
    };
    Node::card(lane(NOTE_WIDTH, face, Align::Centre))
}

fn nav_button(icon: char, text: &str, action: Action) -> Node {
    let face = Node::row([Node::icon_sized(icon, TextSize::Caption, Tone::Muted), Node::text(text).into()]);
    Node::button(face, text, action)
}

fn text_button(text: &str, action: Action) -> Node {
    Node::button(Node::text(text).tone(Tone::Muted).into(), text, action)
}

fn actions(children: Vec<Node>) -> Node {
    Node::Wrap { children, gap: Some(4.0) }
}

fn bell(quiet: bool, label: impl Into<String>, action: Action) -> Node {
    let glyph = if quiet { glyph::BELL_OFF } else { glyph::BELL };
    Node::Button { content: Box::new(Node::icon(glyph)), action, label: label.into(), filled: quiet, on: Some(quiet) }
}

/// Starts or brings forward the app that sent a notification, as clicking it in Windows does.
fn open_app(ping: &Ping) -> Action {
    command("shell.launch", format!("shell:AppsFolder\\{}", ping.app))
}

/// A button that puts a login code on the clipboard.
pub fn copy_code(code: &str) -> Node {
    let content = Node::Row {
        children: vec![Node::icon_sized(glyph::COPY, TextSize::Caption, Tone::Accent), Node::text(code).bold().into()],
        gap: Some(4.0),
    };
    Node::button(tile(content, Tone::Accent), format!("Copy {code}"), command("text.copy", code))
}

/// Why nothing can be read, and what to do about it; None when reading works.
fn access(state: &PingsState) -> Option<Node> {
    let message = match state.access {
        PingsAccess::Allowed => return None,
        PingsAccess::NoIdentity => "Install Mochi with its signed identity package.",
        PingsAccess::Denied => "Allow Mochi to read notifications in Windows.",
        PingsAccess::Unavailable => "Windows' notification reader is unavailable.",
    };
    let mut lines = vec![
        Node::row([emblem(glyph::WARNING, Tone::Warning), Node::text("Notifications unavailable").bold().into()]),
        lane(NOTE_WIDTH, muted(message), Align::Start),
    ];
    if state.access == PingsAccess::Denied {
        lines.push(text_button("Open Windows settings", Action::Open(SETTINGS.into())));
    }
    Some(Node::card(Node::column(lines)))
}

fn main(look: &Look) -> Node {
    let state = look.state;
    let mut nav = vec![
        lane(
            if state.rules.is_empty() { 278.0 } else { 201.0 },
            Node::text("Notifications").size(TextSize::Title).heading().into(),
            Align::Start,
        ),
        nav_button(glyph::HISTORY, "History", look.bit_with("page", "history")),
    ];
    if !state.rules.is_empty() {
        nav.push(nav_button(glyph::APP, "Apps", look.bit_with("page", "apps")));
    }
    let mut children = vec![lane(WIDTH, actions(nav), Align::Start)];
    let searching = !look.search.trim().is_empty();
    let groups = logic::groups(&state.pings, &state.rules, look.search);
    let dnd_label = if look.manual { "Turn off do not disturb" } else { "Turn on do not disturb" };
    // Clear affects every Windows notification, not just the results of a search.
    let can_clear = !searching && !groups.is_empty();
    let search_width = if can_clear { 256.0 } else { 332.0 };
    let mut top = vec![
        Node::input(look.search, "Search notifications", format!("bit.{}.search", look.id), search_width),
        bell(look.manual, dnd_label, look.bit("quiet")),
    ];
    if can_clear {
        top.push(Node::button(
            Node::text("Clear all").into(),
            "Clear all notifications",
            Action::command("pings.clear"),
        ));
    }
    children.push(actions(top));
    if let Some(quiet) = look.quiet {
        children
            .push(Node::row([emblem(glyph::BELL_OFF, Tone::Muted), muted(format!("{} · no peeks", quiet.words()))]));
    }
    if let Some(warning) = access(state) {
        children.push(warning);
    } else if groups.is_empty() {
        children.push(if searching {
            empty(glyph::SEARCH, "Nothing matches")
        } else {
            empty(glyph::BELL, "No notifications")
        });
    }
    for group in &groups {
        let all = searching || look.expanded.contains(group.app);
        let shown = if all { group.pings.len() } else { group.pings.len().min(GROUP_ROWS) };
        let more = group.pings.len() - shown;
        let mut rows = Vec::with_capacity(1 + shown + usize::from(more > 0));
        rows.push(header(group));
        rows.extend(group.pings[..shown].iter().map(|ping| row(look, ping, false)));
        if more > 0 {
            let text = format!("{more} more from {}", logic::app_name(group.app_name));
            rows.push(text_button(&text, look.bit_with("expand", group.app)));
        }
        children.push(Node::card(Node::Column { children: rows, gap: Some(5.0), align: Align::Start }));
    }
    stack(children)
}

/// The app's name, and its switches: peeks on or off, and hiding it from Mochi.
fn header(group: &logic::Group) -> Node {
    let app = logic::app_name(group.app_name);
    let count =
        lane(14.0, Node::text(group.pings.len().to_string()).size(TextSize::Caption).bold().into(), Align::Centre);
    let name = lane(
        270.0,
        Node::row([tile(count, Tone::Muted), Node::text(app).size(TextSize::Subtitle).bold().max_width(210.0).into()]),
        Align::Start,
    );
    if group.app.is_empty() {
        // Windows did not say which app sent these, so there is nothing to give a rule.
        return name;
    }
    let rule = |rule: PingRule| command("pings.rule", format!("{} {}", rule.name(), group.app));
    let quiet = group.rule == PingRule::Quiet;
    let (label, next) = if quiet {
        (format!("Allow peeks for {app}"), PingRule::Show)
    } else {
        (format!("Stop peeks for {app}"), PingRule::Quiet)
    };
    let hide = Node::icon_button(glyph::HIDE, format!("Hide {app}"), rule(PingRule::Hide));
    // The bell last: while it is off it always shows, and so at the edge.
    Node::quiet(name, actions(vec![hide, bell(quiet, label, rule(next))]), 4.0).across(NOTE_WIDTH)
}

/// Keep the title readable even when the sender or the date is long.
fn row(look: &Look, ping: &Ping, past: bool) -> Node {
    let app = logic::app_name(&ping.app_name);
    let time = logic::when(&ping.arrived, look.now, look.locale);
    let body = logic::first_line(&ping.body);
    let title = if ping.title.trim().is_empty() { body } else { &ping.title };
    // The time waits at the edge, where Dismiss shows; in the history it is over the title.
    let clock = if past {
        0.0
    } else if time.len() == 5 {
        44.0
    } else {
        98.0
    };
    let width = TEXT_WIDTH.min(NOTE_WIDTH - 24.0 - clock);
    let caption = |text: String| Node::text(text).size(TextSize::Caption).tone(Tone::Muted).max_width(width);
    let mut lines = Vec::with_capacity(3);
    if past {
        lines.push(caption(format!("{time} · {app}")).into());
    }
    lines.push(Node::text(title).bold().max_width(width).into());
    if !body.is_empty() && body != title {
        lines.push(caption(body.into()).into());
    }
    let content = lane(width, Node::Column { children: lines, gap: Some(2.0), align: Align::Start }, Align::Start);
    let content = if ping.app.is_empty() {
        content
    } else {
        Node::button(content, format!("Open {app}: {title}"), open_app(ping))
    };
    let (verb, action) = if past { ("Forget", "pings.forget") } else { ("Dismiss", "pings.dismiss") };
    let dismiss = Node::button(
        Node::icon_sized(glyph::CLOSE, TextSize::Caption, Tone::Muted),
        format!("{verb} {app}: {title}"),
        command(action, ping.id.to_string()),
    );
    let message = Node::quiet(content, dismiss, 4.0).across(NOTE_WIDTH);
    let message = if past { message } else { message.resting(caption(time).max_width(clock)) };
    // A code gets its own target, outside the button that launches the sender.
    match &ping.code {
        Some(code) => Node::Column { children: vec![message, copy_code(code)], gap: Some(0.0), align: Align::Start },
        None => message,
    }
}

fn back(look: &Look, title: &str) -> Vec<Node> {
    vec![
        Node::icon_button(glyph::CHEVRON_LEFT, "Back", look.bit("back")),
        lane(238.0, Node::text(title).size(TextSize::Title).heading().into(), Align::Start),
    ]
}

fn history(look: &Look) -> Node {
    let state = look.state;
    let mut top = back(look, "History");
    let (shown, more) = logic::history(&state.pings, &state.rules, look.search, look.history_limit);
    if look.search.trim().is_empty() && !shown.is_empty() {
        top.push(text_button("Forget all", Action::command("pings.forget_history")));
    }
    let search = Node::input(look.search, "Search history", format!("bit.{}.search", look.id), WIDTH);
    let mut children = vec![actions(top), search];
    if shown.is_empty() {
        children.push(if look.search.trim().is_empty() {
            empty(glyph::HISTORY, "Nothing in history")
        } else {
            empty(glyph::SEARCH, "Nothing matches")
        });
    } else {
        children.extend(shown.into_iter().map(|ping| Node::card(row(look, ping, true))));
    }
    if more > 0 {
        children.push(text_button(&format!("Show {} older", more.min(logic::HISTORY_BATCH)), look.bit("older")));
    }
    stack(children)
}

fn apps(look: &Look) -> Node {
    let mut children = vec![lane(WIDTH, Node::row(back(look, "Apps")), Align::Start)];
    if look.state.rules.is_empty() {
        children.push(empty(glyph::BELL, "Every app's notifications show and peek"));
    }
    for (app, name, rule) in &look.state.rules {
        let what = match rule {
            PingRule::Show => "Shows",
            PingRule::Quiet => "No peeks",
            PingRule::Hide => "Hidden",
        };
        let name = logic::app_name(name);
        children.push(Node::card(actions(vec![
            emblem(
                match rule {
                    PingRule::Hide => glyph::HIDE,
                    PingRule::Quiet => glyph::BELL_OFF,
                    PingRule::Show => glyph::BELL,
                },
                Tone::Muted,
            ),
            lane(
                205.0,
                Node::Column {
                    children: vec![
                        Node::text(name).bold().max_width(205.0).into(),
                        Node::text(what).size(TextSize::Caption).tone(Tone::Muted).into(),
                    ],
                    gap: Some(2.0),
                    align: Align::Start,
                },
                Align::Start,
            ),
            Node::button(
                Node::text("Show again").bold().into(),
                format!("Show {name} again"),
                command("pings.rule", format!("show {app}")),
            ),
        ])));
    }
    stack(children)
}

/// The Blob's peek for a notification that just arrived: the app, its title and a Copy button for a login code.
pub fn peek(ping: &Ping) -> Node {
    let title = if ping.title.trim().is_empty() { logic::first_line(&ping.body) } else { &ping.title };
    let mut children = vec![
        emblem(glyph::BELL, Tone::Accent),
        Node::Column {
            children: vec![
                Node::text(logic::app_name(&ping.app_name))
                    .size(TextSize::Caption)
                    .tone(Tone::Muted)
                    .max_width(300.0)
                    .into(),
                Node::text(title).bold().max_width(300.0).into(),
            ],
            gap: Some(1.0),
            align: Align::Start,
        },
    ];
    if let Some(code) = &ping.code {
        children.push(copy_code(code));
    }
    Node::row(children)
}
