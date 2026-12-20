//! What Pop draws: the input row with the query, then the results or a result's action list, each row with an
//! icon, a title, a muted subtitle and what the row is or what its keys do.

use mochi_core::command::{Action, Invocation};
use mochi_core::events::{PopAction, PopIcon, PopItem, PopKind, PopResults};
use mochi_core::pop::{self, Scope};
use mochi_glaze::{Rgba, TextSize, Theme};
use mochi_ui::{DrawOp, Font, Measure, RectF, glyph};

use crate::logic::{Menu, State};

/// Space between the window's edge and the rows, DIPs.
pub const PAD: f32 = 8.0;
pub const INPUT_HEIGHT: f32 = 56.0;
pub const ROW_HEIGHT: f32 = 48.0;
const ICON: f32 = 28.0;
const ROW_TOP: f32 = INPUT_HEIGHT + PAD;
const FOOTER: f32 = 42.0;
/// Space inside a row before its icon and after its last word, DIPs.
const ROW_INSET: f32 = 10.0;
const GAP: f32 = 12.0;
const KEYCAP_PAD: f32 = 6.0;
const TEXT_X: f32 = PAD + ROW_INSET + ICON + GAP;
const PLACEHOLDER: &str = "Search apps, files and the web…";
const SEARCHING: &str = "Searching files…";
const NO_RESULTS: &str = "No results";

/// A row that answers clicks: `index` is the result's index in `State::items`, or the action's in the action list.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RowHit {
    pub rect: RectF,
    pub index: usize,
}

/// What Pop draws, DIPs from its top left, without its panel and border.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Look {
    pub ops: Vec<DrawOp>,
    pub rows: Vec<RowHit>,
    /// How tall the content is.
    pub height: f32,
}

/// Everything a look is built from, for `mochi render pop` and tests.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Snapshot {
    pub state: State,
    /// The row under the pointer.
    pub hover: Option<usize>,
    /// DIPs.
    pub width: u16,
}

impl Snapshot {
    pub fn look(&self, theme: &Theme, measure: &dyn Measure) -> Look {
        look(&self.state, self.hover, f32::from(self.width), theme, measure)
    }
}

/// How tall Pop is with `rows` standard rows under the input row.
pub fn height(rows: usize) -> f32 {
    content_height(rows, ROW_HEIGHT)
}

fn content_height(rows: usize, row_height: f32) -> f32 {
    if rows == 0 { INPUT_HEIGHT } else { ROW_TOP + rows as f32 * row_height + PAD + FOOTER }
}

fn row_height(theme: &Theme) -> f32 {
    let lines = theme.text_size(TextSize::Body) + theme.text_size(TextSize::Caption);
    ROW_HEIGHT.max((lines * 1.4).ceil() + 10.0)
}

pub(crate) fn rows_that_fit(available: f32, theme: &Theme) -> usize {
    (((available - ROW_TOP - PAD - FOOTER) / row_height(theme)) as usize).max(2)
}

/// The glyph for a kind of result.
pub fn glyph(kind: PopKind) -> char {
    match kind {
        PopKind::App => glyph::APP,
        PopKind::File => glyph::FILE,
        PopKind::Folder => glyph::FOLDER,
        PopKind::Bookmark => glyph::BOOKMARK,
        PopKind::History => glyph::HISTORY,
        PopKind::Profile => glyph::PERSON,
        PopKind::Web => glyph::GLOBE,
        PopKind::Answer => glyph::CALCULATOR,
        PopKind::Colour => glyph::COLOUR,
        PopKind::Command => glyph::LIGHTNING,
        PopKind::Setting => glyph::SETTINGS,
        PopKind::Window => glyph::RESTORE,
        PopKind::Process => glyph::PROCESSOR,
        PopKind::Snippet => glyph::TEXT,
        PopKind::Script => glyph::TERMINAL,
        PopKind::Hint => glyph::INFO,
    }
}

/// Pop's look for `state`, `width` DIPs wide, with row `hover` (of the list on show) under the pointer.
pub fn look(state: &State, hover: Option<usize>, width: f32, theme: &Theme, measure: &dyn Measure) -> Look {
    let mut draw = Draw { theme, measure, ops: Vec::new() };
    let mut rows = Vec::new();
    draw.input(state, width);
    let h = row_height(theme);
    let row = |i: usize| RectF::new(PAD, ROW_TOP + i as f32 * h, (width - 2.0 * PAD).max(0.0), h);
    let (selected, scroll) = state.cursor();
    let mut count = 0;
    match &state.menu {
        Some(Menu { item, .. }) if let Some(result) = state.items.get(*item) => {
            draw.title(row(0), result);
            count = 1;
            for (index, action) in result.actions.iter().enumerate().skip(scroll).take(state.visible()) {
                let rect = row(count);
                draw.back(rect, index == selected, hover == Some(index));
                draw.action(rect, action, index == selected);
                rows.push(RowHit { rect, index });
                count += 1;
            }
        }
        _ => {
            for (index, result) in state.items.iter().enumerate().skip(scroll).take(state.visible()) {
                let rect = row(count);
                let active = state.answered() && index == selected;
                draw.back(rect, active, state.answered() && hover == Some(index));
                draw.result(rect, result, active);
                rows.push(RowHit { rect, index });
                count += 1;
            }
            if state.items.is_empty() && !state.text.is_empty() && state.answered() && !state.searching {
                draw.no_results(row(0), &state.text);
                count = 1;
            }
        }
    }
    if state.len() > state.visible() {
        let unit = h * state.visible() as f32 / state.len() as f32;
        let y = row(usize::from(state.menu.is_some())).y + scroll as f32 * unit;
        draw.ops.push(DrawOp::Fill {
            rect: RectF::new(width - 5.0, y, 3.0, unit * state.visible() as f32),
            radius: 1.5,
            colour: theme.palette.text_muted.with_alpha(110),
        });
    }
    let mut height = content_height(count, h);
    if count > 0 {
        draw.divider(width, INPUT_HEIGHT);
        if rows.is_empty() {
            height -= FOOTER;
        } else {
            draw.footer(state, width, height - FOOTER);
        }
    }
    Look { ops: draw.ops, rows, height }
}

struct Draw<'a> {
    theme: &'a Theme,
    measure: &'a dyn Measure,
    ops: Vec<DrawOp>,
}

impl Draw<'_> {
    fn font(&self, size: TextSize, bold: bool) -> Font {
        Font { family: self.theme.font.clone(), size: self.theme.text_size(size), bold }
    }

    fn icon_font(&self, size: TextSize) -> Font {
        Font { family: self.theme.icon_font.clone(), size: (self.theme.text_size(size) * 1.15).round(), bold: false }
    }

    fn text(&mut self, rect: RectF, text: &str, font: Font, colour: Rgba) {
        if rect.w > 0.0 && !text.is_empty() {
            self.ops.push(DrawOp::Text { rect, text: text.to_string(), font, colour, centre: false });
        }
    }

    /// Draws `text` ending at `*right`, centred on `centre_y`, and moves `*right` to its left with a gap.
    fn text_left_of(&mut self, right: &mut f32, centre_y: f32, text: &str, font: Font, colour: Rgba) {
        let (w, h) = self.measure.text(text, &font);
        if *right - w - GAP < TEXT_X + 100.0 {
            return;
        }
        let rect = RectF::new(*right - w, centre_y - h / 2.0, w, h);
        self.ops.push(DrawOp::Text { rect, text: text.to_string(), font, colour, centre: false });
        *right -= w + GAP;
    }

    /// Draws a key's name in an outlined box ending at `*right`, and moves `*right` to its left.
    fn keycap_left_of(&mut self, right: &mut f32, centre_y: f32, key: &str) {
        let p = &self.theme.palette;
        let font = self.font(TextSize::Caption, false);
        let (w, h) = self.measure.text(key, &font);
        let w = w + 2.0 * KEYCAP_PAD;
        let h = (h + 4.0).max(21.0);
        if *right - w - GAP < TEXT_X + 80.0 {
            return;
        }
        let rect = RectF::new(*right - w, centre_y - h / 2.0, w, h);
        let (fill, colour) = if key == "Enter" { (p.accent, p.on_accent) } else { (p.raised, p.text_muted) };
        self.ops.push(DrawOp::Fill { rect, radius: 5.0, colour: fill });
        self.ops.push(DrawOp::Stroke { rect: rect.inset(0.5), radius: 5.0, colour: p.border, width: 1.0 });
        self.ops.push(DrawOp::Text { rect, text: key.to_string(), font, colour, centre: true });
        *right = rect.x - KEYCAP_PAD;
    }

    fn divider(&mut self, width: f32, y: f32) {
        self.ops.push(DrawOp::Fill {
            rect: RectF::new(PAD, y, (width - 2.0 * PAD).max(0.0), 1.0),
            radius: 0.0,
            colour: self.theme.palette.border,
        });
    }

    /// Keep shortcuts out of the list so selecting a row never shortens its path or title.
    fn footer(&mut self, state: &State, width: f32, y: f32) {
        self.divider(width, y);
        if !state.answered() {
            return;
        }
        let p = &self.theme.palette;
        let centre = y + FOOTER / 2.0;
        let mut right = width - PAD - ROW_INSET;
        let (index, _) = state.cursor();
        let kind = if state.menu.is_some() {
            "Actions"
        } else if state.text.is_empty() {
            "Suggestions"
        } else {
            "Results"
        };
        if state.menu.is_some() {
            self.keycap_left_of(&mut right, centre, "Enter");
            self.text_left_of(&mut right, centre, "Run action", self.font(TextSize::Caption, false), p.text);
        } else if let Some(item) = state.items.get(index) {
            if let Some(first) = item.actions.first() {
                self.keycap_left_of(&mut right, centre, "Enter");
                self.text_left_of(&mut right, centre, &first.label, self.font(TextSize::Caption, false), p.text);
            }
            if item.actions.len() > 1 {
                right -= GAP;
                self.keycap_left_of(&mut right, centre, "Ctrl+K");
                self.text_left_of(&mut right, centre, "Actions", self.font(TextSize::Caption, false), p.text_muted);
            }
        }
        let x = PAD + ROW_INSET;
        self.text(
            RectF::new(x, y, right - x, FOOTER),
            &format!("{kind}   {} / {}", index + 1, state.len()),
            self.font(TextSize::Caption, false),
            p.text_muted,
        );
    }

    fn input(&mut self, state: &State, width: f32) {
        let p = &self.theme.palette;
        let centre = INPUT_HEIGHT / 2.0;
        let icon = RectF::new(PAD + ROW_INSET, 0.0, ICON, INPUT_HEIGHT);
        self.ops.push(DrawOp::Text {
            rect: icon,
            text: glyph::SEARCH.to_string(),
            font: self.icon_font(TextSize::Title),
            colour: p.focus,
            centre: true,
        });
        let mut x = TEXT_X;
        let mut right = width - PAD - ROW_INSET;
        if state.menu.is_some() {
            self.text_left_of(&mut right, centre, "Actions", self.font(TextSize::Caption, true), p.text_muted);
        } else if state.searching {
            self.text_left_of(&mut right, centre, SEARCHING, self.font(TextSize::Caption, false), p.text_muted);
        } else if state.text.is_empty() {
            self.keycap_left_of(&mut right, centre, "?");
            self.text_left_of(&mut right, centre, "Help", self.font(TextSize::Caption, false), p.text_muted);
        }
        let font = self.font(TextSize::Title, false);
        let caret_height = font.size.max(20.0);
        let caret_x = if state.text.is_empty() {
            self.text(RectF::new(x, 0.0, right - x, INPUT_HEIGHT), PLACEHOLDER, font, p.text_muted);
            x - 3.0
        } else {
            // DirectWrite trims on the right, but Pop edits at the end. Show the suffix next to the caret.
            let mut shown = state.text.as_str();
            let mut w = self.measure.text(shown, &font).0;
            if w > right - x {
                let dots = self.measure.text("…", &font).0;
                self.text(RectF::new(x, 0.0, dots, INPUT_HEIGHT), "…", font.clone(), p.text_muted);
                x += dots;
                (shown, w) = self.tail(shown, &font, right - x);
            }
            self.text(RectF::new(x, 0.0, right - x, INPUT_HEIGHT), shown, font, p.text);
            x + w + 1.0
        };
        if state.menu.is_none() {
            let caret = RectF::new(caret_x, centre - caret_height / 2.0, 1.5, caret_height);
            self.ops.push(DrawOp::Fill { rect: caret, radius: 0.75, colour: p.focus });
        }
    }

    /// The longest suffix fitting in `room`, measuring only at UTF-8 boundaries.
    fn tail<'a>(&self, text: &'a str, font: &Font, room: f32) -> (&'a str, f32) {
        let (mut lo, mut hi, mut width) = (0, text.len(), 0.0);
        while lo < hi {
            let mut mid = (lo + hi) / 2;
            while !text.is_char_boundary(mid) {
                mid -= 1;
            }
            let w = self.measure.text(&text[mid..], font).0;
            if w <= room {
                hi = mid;
                width = w;
            } else {
                lo = mid + text[mid..].chars().next().unwrap().len_utf8();
            }
        }
        (&text[hi..], width)
    }

    /// The row's background: filled when selected, lightly when under the pointer.
    fn back(&mut self, rect: RectF, selected: bool, hovered: bool) {
        let p = &self.theme.palette;
        let colour = if selected {
            p.accent.with_alpha(34)
        } else if hovered {
            p.raised.with_alpha(16)
        } else {
            return;
        };
        let radius = (self.theme.radius * 0.8).round();
        self.ops.push(DrawOp::Fill { rect: rect.inset(1.0), radius, colour });
        if selected {
            self.ops.push(DrawOp::Fill {
                rect: RectF::new(rect.x + 1.0, rect.y + rect.h / 4.0, 3.0, rect.h / 2.0),
                radius: 1.5,
                colour: self.theme.palette.focus,
            });
        }
    }

    fn icon(&mut self, rect: RectF, result: &PopItem) {
        let p = &self.theme.palette;
        let at = RectF::new(rect.x + ROW_INSET, rect.y + (rect.h - ICON) / 2.0, ICON, ICON);
        match result.icon {
            PopIcon::App(icon) => self.ops.push(DrawOp::AppIcon { rect: at, icon }),
            PopIcon::Colour([r, g, b]) => {
                let swatch = at.inset(2.0);
                self.ops.push(DrawOp::Fill { rect: swatch, radius: 5.0, colour: Rgba::rgb(r, g, b) });
                self.ops.push(DrawOp::Stroke { rect: swatch, radius: 5.0, colour: p.border, width: 1.0 });
            }
            PopIcon::Kind => {
                if result.kind == PopKind::Hint
                    && let Some(PopAction { action: Action::Command(invocation), .. }) = result.actions.first()
                    && let Some(prefix) = &invocation.arg
                {
                    self.ops.push(DrawOp::Fill { rect: at, radius: 6.0, colour: p.raised });
                    self.ops.push(DrawOp::Text {
                        rect: at,
                        text: prefix.clone(),
                        font: self.font(TextSize::Body, true),
                        colour: p.text,
                        centre: true,
                    });
                    return;
                }
                self.tile(rect, glyph(result.kind));
            }
        }
    }

    fn tile(&mut self, rect: RectF, icon: char) {
        let p = &self.theme.palette;
        let at = RectF::new(rect.x + ROW_INSET, rect.y + (rect.h - ICON) / 2.0, ICON, ICON);
        self.ops.push(DrawOp::Fill { rect: at, radius: 8.0, colour: p.accent.with_alpha(24) });
        self.ops.push(DrawOp::Text {
            rect: at,
            text: icon.to_string(),
            font: self.icon_font(TextSize::Subtitle),
            colour: p.accent,
            centre: true,
        });
    }

    /// Title and subtitle in `rect`'s height, from its text column (after the icon) to `right`.
    fn words(&mut self, rect: RectF, right: f32, title: &str, subtitle: &str, tone: Rgba, bold: bool) {
        let p = &self.theme.palette;
        let x = rect.x + ROW_INSET + ICON + GAP;
        let w = (right - x).max(0.0);
        if subtitle.is_empty() {
            self.text(RectF::new(x, rect.y, w, rect.h), title, self.font(TextSize::Body, bold), tone);
        } else {
            let lines = rect.h - 10.0;
            let first = (lines * 0.54).round();
            self.text(RectF::new(x, rect.y + 5.0, w, first), title, self.font(TextSize::Body, bold), tone);
            self.text(
                RectF::new(x, rect.y + 5.0 + first, w, lines - first),
                subtitle,
                self.font(TextSize::Caption, false),
                p.text_muted,
            );
        }
    }

    fn result(&mut self, rect: RectF, result: &PopItem, selected: bool) {
        let p = &self.theme.palette;
        self.icon(rect, result);
        let centre = rect.y + rect.h / 2.0;
        let mut right = rect.right() - ROW_INSET;
        if result.kind != PopKind::Hint {
            self.text_left_of(
                &mut right,
                centre,
                result.kind.label(),
                self.font(TextSize::Caption, false),
                if selected { p.focus } else { p.text_muted },
            );
        }
        self.words(rect, right, &result.title, &result.subtitle, p.text, selected);
    }

    /// The action list's first row: the result it is for.
    fn title(&mut self, rect: RectF, result: &PopItem) {
        let p = &self.theme.palette;
        self.icon(rect, result);
        let mut right = rect.right() - ROW_INSET;
        self.keycap_left_of(&mut right, rect.y + rect.h / 2.0, "Esc");
        self.words(rect, right - GAP + KEYCAP_PAD, &result.title, &result.subtitle, p.text, true);
    }

    fn action(&mut self, rect: RectF, action: &PopAction, selected: bool) {
        let p = &self.theme.palette;
        let icon = match &action.action {
            Action::Command(cmd) => match cmd.name.as_str() {
                "text.copy" => glyph::COPY,
                "text.paste" => glyph::PASTE,
                "shell.reveal" => glyph::FOLDER,
                "shell.admin" => glyph::LOCK,
                "shell.launch" => glyph::APP,
                "pop.forget" => glyph::HIDE,
                "window.focus" => glyph::RESTORE,
                "window.minimise" => glyph::MINIMISE,
                "window.close" | "process.end" => glyph::CLOSE,
                _ => glyph::LIGHTNING,
            },
            Action::Open(_) => glyph::LINK,
            Action::Run(_) => glyph::TERMINAL,
        };
        self.tile(rect, icon);
        self.words(rect, rect.right() - ROW_INSET, &action.label, "", p.text, selected);
    }

    fn no_results(&mut self, rect: RectF, text: &str) {
        let p = &self.theme.palette;
        let query = pop::parse(text);
        let (title, subtitle) = match (query.scope, query.text) {
            (Scope::Calculator, "") => ("Calculate or convert", "Try 12 * 7 or 5 km in mi"),
            (Scope::Files, "") => ("Files and folders", "Type a name to search"),
            _ => (NO_RESULTS, "Try another search or press Esc to clear"),
        };
        self.tile(
            rect,
            match query.scope {
                Scope::Calculator => glyph::CALCULATOR,
                Scope::Files => glyph::FOLDER,
                _ => glyph::SEARCH,
            },
        );
        self.words(rect, rect.right() - ROW_INSET, title, subtitle, p.text, true);
    }
}

fn command(text: &str) -> Action {
    Action::Command(Invocation::parse(text))
}

fn item(key: &str, kind: PopKind, title: &str, subtitle: &str, icon: PopIcon, actions: &[(&str, Action)]) -> PopItem {
    PopItem {
        key: key.into(),
        kind,
        title: title.into(),
        subtitle: subtitle.into(),
        icon,
        actions: actions.iter().map(|(label, action)| PopAction::new(*label, action.clone())).collect(),
    }
}

fn app(id: &str, title: &str) -> PopItem {
    let target = format!("shell:AppsFolder\\{id}");
    item(
        &format!("app:{id}"),
        PopKind::App,
        title,
        "",
        PopIcon::Kind,
        &[
            ("Open", command(&format!("shell.launch {target}"))),
            ("Run as administrator", command(&format!("shell.admin {target}"))),
            ("Forget", command(&format!("pop.forget app:{id}"))),
        ],
    )
}

fn file(kind: PopKind, path: &str) -> PopItem {
    let name = path.rsplit('\\').next().unwrap_or(path);
    let key = if kind == PopKind::Folder { "folder" } else { "file" };
    item(
        &format!("{key}:{path}"),
        kind,
        name,
        path,
        PopIcon::Kind,
        &[
            ("Open", command(&format!("shell.launch {path}"))),
            ("Show in folder", command(&format!("shell.reveal {path}"))),
            ("Copy path", command(&format!("text.copy {path}"))),
        ],
    )
}

/// `state` showing `items` as the answer to its query, with `text` typed.
fn answered(text: &str, items: Vec<PopItem>, searching: bool) -> State {
    let mut state = State::new(8);
    state.text = text.into();
    let seq = state.next_query();
    state.results(PopResults { seq, items, searching });
    state
}

/// Typical looks, for `mochi render pop` and tests: suggestions as Pop opens, a calculation, mixed results with
/// files still coming, a result's action list, the prefix help, and a query that found nothing.
pub fn samples() -> Vec<(&'static str, Snapshot)> {
    let suggestions = answered(
        "",
        vec![
            app("Microsoft.WindowsTerminal_8wekyb3d8bbwe!App", "Terminal"),
            app("Microsoft.VisualStudioCode", "Visual Studio Code"),
            app("Mozilla.Firefox", "Firefox"),
            item(
                "set:ms-settings:display",
                PopKind::Setting,
                "Display",
                "Settings › System",
                PopIcon::Kind,
                &[("Open", Action::Open("ms-settings:display".into()))],
            ),
            item(
                "",
                PopKind::Window,
                "mochi – Visual Studio Code",
                "Code",
                PopIcon::Kind,
                &[("Switch to", command("window.focus 1234"))],
            ),
            item(
                "profile:edge|Profile 1",
                PopKind::Profile,
                "Edge: Work",
                "Opens in its own window",
                PopIcon::Kind,
                &[("Open", command("shell.launch msedge --profile-directory=\"Profile 1\""))],
            ),
        ],
        false,
    );
    let answer = answered(
        "= 12*7+3",
        vec![item("", PopKind::Answer, "= 87", "12*7+3", PopIcon::Kind, &[("Copy", command("text.copy 87"))])],
        false,
    );
    let mut mixed = answered(
        "mochi",
        vec![
            app("Mochi.Shell", "Mochi Shell"),
            file(PopKind::Folder, "D:\\DEV\\mochi"),
            file(PopKind::File, "D:\\DEV\\mochi\\ROADMAP.md"),
            item(
                "url:https://github.com/barttob/mochi",
                PopKind::Bookmark,
                "barttob/mochi: a lightweight desktop shell for Windows 11",
                "github.com/barttob/mochi",
                PopIcon::Kind,
                &[("Open", Action::Open("https://github.com/barttob/mochi".into()))],
            ),
            item(
                "",
                PopKind::Colour,
                "Mochi blue",
                "#4CC2FF",
                PopIcon::Colour([0x4c, 0xc2, 0xff]),
                &[("Copy", command("text.copy #4CC2FF"))],
            ),
            item(
                "cmd:blob.open",
                PopKind::Command,
                "Open the Blob",
                "blob.open",
                PopIcon::Kind,
                &[("Run", command("blob.open"))],
            ),
            item(
                "url:https://crates.io/search?q=mochi",
                PopKind::History,
                "Search results for 'mochi' - crates.io",
                "crates.io/search?q=mochi",
                PopIcon::Kind,
                &[("Open", Action::Open("https://crates.io/search?q=mochi".into()))],
            ),
        ],
        true,
    );
    mixed.selected = 2;
    let mut actions = answered(
        "code",
        vec![app("Microsoft.VisualStudioCode", "Visual Studio Code"), file(PopKind::Folder, "D:\\code")],
        false,
    );
    actions.open_menu(0);
    actions.menu.as_mut().expect("the sample has actions").selected = 1;
    let help = answered(
        "?",
        pop::PREFIXES
            .iter()
            .filter(|(_, scope, _)| *scope != Scope::Help)
            .map(|(prefix, _, about)| {
                item("", PopKind::Hint, about, "", PopIcon::Kind, &[("Use it", command(&format!("pop.open {prefix}")))])
            })
            .collect(),
        false,
    );
    let empty = answered("qwzxv", Vec::new(), false);
    vec![
        ("suggestions", Snapshot { state: suggestions, hover: Some(2), width: 640 }),
        ("answer", Snapshot { state: answer, hover: None, width: 640 }),
        ("mixed", Snapshot { state: mixed, hover: None, width: 640 }),
        ("actions", Snapshot { state: actions, hover: None, width: 640 }),
        ("help", Snapshot { state: help, hover: None, width: 480 }),
        ("empty", Snapshot { state: empty, hover: None, width: 480 }),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every character 7 DIPs wide and the font's size tall.
    struct Fixed;

    impl Measure for Fixed {
        fn text(&self, text: &str, font: &Font) -> (f32, f32) {
            (text.chars().count() as f32 * 7.0, font.size.ceil())
        }
    }

    fn inside(rect: RectF, width: f32, height: f32) -> bool {
        rect.x >= -0.01 && rect.y >= -0.01 && rect.right() <= width + 0.01 && rect.bottom() <= height + 0.01
    }

    #[test]
    fn samples_stay_inside_their_width() {
        let theme = Theme::default();
        for (name, snapshot) in samples() {
            let look = snapshot.look(&theme, &Fixed);
            let width = f32::from(snapshot.width);
            for op in &look.ops {
                let rect = match op {
                    DrawOp::Fill { rect, .. } | DrawOp::Stroke { rect, .. } | DrawOp::Text { rect, .. } => rect,
                    DrawOp::AppIcon { rect, .. } | DrawOp::Thumbnail { rect, .. } => rect,
                };
                assert!(inside(*rect, width, look.height), "{name}: {op:?} sticks out");
            }
            for row in &look.rows {
                assert!(inside(row.rect, width, look.height), "{name}: row {} at {:?}", row.index, row.rect);
            }
        }
    }

    #[test]
    fn grows_with_results_up_to_rows() {
        let theme = Theme::default();
        let mut last = 0.0;
        for count in 0..14 {
            let items = (0..count).map(|i| app(&i.to_string(), "App")).collect();
            let look = look(&answered("", items, false), None, 640.0, &theme, &Fixed);
            assert_eq!(look.rows.len(), count.min(8));
            assert_eq!(look.height, height(count.min(8)));
            assert!(look.height >= last);
            last = look.height;
        }
        assert_eq!(last, height(8));
    }

    #[test]
    fn shows_what_each_sample_is_about() {
        let theme = Theme::default();
        let texts = |name: &str| -> Vec<String> {
            let (_, snapshot) = samples().into_iter().find(|(n, _)| *n == name).unwrap();
            let look = snapshot.look(&theme, &Fixed);
            look.ops
                .into_iter()
                .filter_map(|op| if let DrawOp::Text { text, .. } = op { Some(text) } else { None })
                .collect()
        };
        assert!(texts("suggestions").contains(&PLACEHOLDER.to_string()));
        assert!(texts("mixed").contains(&SEARCHING.to_string()));
        assert!(texts("mixed").contains(&"Ctrl+K".to_string()), "the footer shows the selected result's keys");
        assert!(texts("mixed").contains(&"Folder".to_string()), "other rows say what they are");
        assert!(texts("actions").contains(&"Run as administrator".to_string()));
        assert!(texts("actions").contains(&"Esc".to_string()));
        assert_eq!(texts("empty").iter().filter(|t| *t == NO_RESULTS).count(), 1);
        let help = texts("help");
        assert!(help.contains(&">".to_string()) && help.contains(&"Mochi commands".to_string()));
        assert!(help.contains(&":".to_string()) && help.contains(&"Windows settings pages".to_string()));
    }

    #[test]
    fn long_queries_keep_the_end_and_caret_visible_while_searching() {
        let theme = Theme::default();
        let state = answered(&"café 東京 ".repeat(20), Vec::new(), true);
        let look = look(&state, None, 480.0, &theme, &Fixed);
        let input = look.ops.iter().find_map(|op| match op {
            DrawOp::Text { text, rect, .. } if text.ends_with("東京 ") => Some((text, rect)),
            _ => None,
        });
        let (text, rect) = input.unwrap();
        assert!(state.text.ends_with(text));
        assert!(text.chars().count() as f32 * 7.0 <= rect.w);
        assert!(rect.right() < 480.0 - SEARCHING.chars().count() as f32 * 7.0);
    }

    #[test]
    fn rows_answer_with_their_index_in_the_list() {
        let theme = Theme::default();
        let mut state = answered("", (0..12).map(|i| app(&i.to_string(), "App")).collect(), false);
        state.scroll_by(3);
        let look = look(&state, None, 640.0, &theme, &Fixed);
        assert_eq!(look.rows.first().map(|r| r.index), Some(3));
        state.open_menu(3);
        let look = super::look(&state, Some(1), 640.0, &theme, &Fixed);
        assert_eq!(look.rows.iter().map(|r| r.index).collect::<Vec<_>>(), [0, 1, 2]);
        assert_eq!(look.rows[0].rect.y, ROW_TOP + ROW_HEIGHT, "under the title row");
    }
}
