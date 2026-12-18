//! What Pop draws: the input row with the query, then the results or a result's action list, each row with an
//! icon, a title, a muted subtitle and what the row is or what its keys do.

use mochi_core::command::{Action, Invocation};
use mochi_core::events::{PopAction, PopIcon, PopItem, PopKind, PopResults};
use mochi_glaze::{Rgba, TextSize, Theme};
use mochi_ui::{DrawOp, Font, Measure, RectF, glyph};

use crate::logic::{Menu, State};

/// Space between the window's edge and the rows, DIPs.
pub const PAD: f32 = 8.0;
pub const INPUT_HEIGHT: f32 = 52.0;
pub const ROW_HEIGHT: f32 = 40.0;
const ICON: f32 = 24.0;
/// Space under the line that parts the input row from the rows, DIPs.
const RULE_GAP: f32 = 4.0;
/// Space inside a row before its icon and after its last word, DIPs.
const ROW_INSET: f32 = 10.0;
const GAP: f32 = 12.0;
const KEYCAP_PAD: f32 = 6.0;
const KEYCAP_HEIGHT: f32 = 20.0;
const PLACEHOLDER: &str = "Search apps, files, the web… ? for help";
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

/// How tall Pop is with `rows` rows under the input row.
pub fn height(rows: usize) -> f32 {
    if rows == 0 { INPUT_HEIGHT } else { INPUT_HEIGHT + 1.0 + RULE_GAP + rows as f32 * ROW_HEIGHT + PAD }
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
    let top = INPUT_HEIGHT + 1.0 + RULE_GAP;
    let row = |i: usize| RectF::new(PAD, top + i as f32 * ROW_HEIGHT, (width - 2.0 * PAD).max(0.0), ROW_HEIGHT);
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
                draw.back(rect, index == selected, hover == Some(index));
                draw.result(rect, result, index == selected);
                rows.push(RowHit { rect, index });
                count += 1;
            }
            if state.items.is_empty() && !state.text.is_empty() && state.answered() && !state.searching {
                draw.no_results(row(0));
                count = 1;
            }
        }
    }
    if count > 0 {
        let p = &theme.palette;
        draw.ops.push(DrawOp::Fill {
            rect: RectF::new(PAD, INPUT_HEIGHT, width - 2.0 * PAD, 1.0),
            radius: 0.0,
            colour: p.border,
        });
    }
    Look { ops: draw.ops, rows, height: height(count) }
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
        let rect = RectF::new(*right - w, centre_y - h / 2.0, w, h);
        self.ops.push(DrawOp::Text { rect, text: text.to_string(), font, colour, centre: false });
        *right -= w + GAP;
    }

    /// Draws a key's name in an outlined box ending at `*right`, and moves `*right` to its left.
    fn keycap_left_of(&mut self, right: &mut f32, centre_y: f32, key: &str) {
        let p = &self.theme.palette;
        let font = self.font(TextSize::Caption, false);
        let (w, _) = self.measure.text(key, &font);
        let rect = RectF::new(
            *right - w - 2.0 * KEYCAP_PAD,
            centre_y - KEYCAP_HEIGHT / 2.0,
            w + 2.0 * KEYCAP_PAD,
            KEYCAP_HEIGHT,
        );
        let colour = p.text_muted;
        self.ops.push(DrawOp::Stroke {
            rect: rect.inset(0.5),
            radius: 4.0,
            colour: colour.with_alpha(110),
            width: 1.0,
        });
        self.ops.push(DrawOp::Text { rect, text: key.to_string(), font, colour, centre: true });
        *right = rect.x - KEYCAP_PAD;
    }

    fn input(&mut self, state: &State, width: f32) {
        let p = &self.theme.palette;
        let centre = INPUT_HEIGHT / 2.0;
        let icon = RectF::new(PAD + 6.0, 0.0, 28.0, INPUT_HEIGHT);
        self.ops.push(DrawOp::Text {
            rect: icon,
            text: glyph::SEARCH.to_string(),
            font: self.icon_font(TextSize::Subtitle),
            colour: p.text_muted,
            centre: true,
        });
        let x = icon.right() + 8.0;
        let mut right = width - PAD - ROW_INSET;
        if state.searching {
            self.text_left_of(&mut right, centre, SEARCHING, self.font(TextSize::Caption, false), p.text_muted);
        }
        let room = (right - x).max(0.0);
        let font = self.font(TextSize::Subtitle, false);
        let (shown, colour) =
            if state.text.is_empty() { (PLACEHOLDER, p.text_muted) } else { (state.text.as_str(), p.text) };
        self.text(RectF::new(x, 0.0, room, INPUT_HEIGHT), shown, font.clone(), colour);
        // Before the placeholder, or just after the text.
        let caret_x =
            if state.text.is_empty() { x - 3.0 } else { x + self.measure.text(&state.text, &font).0.min(room) + 1.0 };
        let caret = RectF::new(caret_x, centre - 10.0, 1.5, 20.0);
        self.ops.push(DrawOp::Fill { rect: caret, radius: 0.0, colour: p.accent });
    }

    /// The row's background: filled when selected, lightly when under the pointer.
    fn back(&mut self, rect: RectF, selected: bool, hovered: bool) {
        let raised = self.theme.palette.raised;
        let colour = if selected {
            raised
        } else if hovered {
            raised.with_alpha(raised.a / 2)
        } else {
            return;
        };
        self.ops.push(DrawOp::Fill { rect, radius: (self.theme.radius * 0.6).round(), colour });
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
                let colour = if result.kind == PopKind::Hint { p.text_muted } else { p.text };
                let font = self.icon_font(TextSize::Subtitle);
                self.ops.push(DrawOp::Text {
                    rect: at,
                    text: glyph(result.kind).to_string(),
                    font,
                    colour,
                    centre: true,
                });
            }
        }
    }

    /// Title and subtitle in `rect`'s height, from its text column (after the icon) to `right`.
    fn words(&mut self, rect: RectF, right: f32, title: &str, subtitle: &str, tone: Rgba, bold: bool) {
        let p = &self.theme.palette;
        let x = rect.x + ROW_INSET + ICON + GAP;
        let w = (right - x).max(0.0);
        if subtitle.is_empty() {
            self.text(RectF::new(x, rect.y, w, rect.h), title, self.font(TextSize::Body, bold), tone);
        } else {
            self.text(RectF::new(x, rect.y + 3.0, w, 19.0), title, self.font(TextSize::Body, bold), tone);
            self.text(
                RectF::new(x, rect.y + 21.0, w, 16.0),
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
        if selected {
            if result.actions.len() > 1 {
                self.keycap_left_of(&mut right, centre, "Ctrl+K");
                right -= GAP - KEYCAP_PAD;
            }
            self.keycap_left_of(&mut right, centre, "Enter");
            if let Some(first) = result.actions.first() {
                self.text_left_of(&mut right, centre, &first.label, self.font(TextSize::Caption, false), p.text_muted);
            }
        } else if result.kind != PopKind::Hint {
            self.text_left_of(
                &mut right,
                centre,
                result.kind.label(),
                self.font(TextSize::Caption, false),
                p.text_muted,
            );
        }
        let tone = if result.kind == PopKind::Hint { p.text_muted } else { p.text };
        self.words(rect, right, &result.title, &result.subtitle, tone, false);
    }

    /// The action list's first row: the result it is for.
    fn title(&mut self, rect: RectF, result: &PopItem) {
        let p = &self.theme.palette;
        self.icon(rect, result);
        let mut right = rect.right() - ROW_INSET;
        self.keycap_left_of(&mut right, rect.y + rect.h / 2.0, "Esc");
        self.words(rect, right - GAP + KEYCAP_PAD, &result.title, "", p.text, true);
    }

    fn action(&mut self, rect: RectF, action: &PopAction, selected: bool) {
        let p = &self.theme.palette;
        let mut right = rect.right() - ROW_INSET;
        if selected {
            self.keycap_left_of(&mut right, rect.y + rect.h / 2.0, "Enter");
            right -= GAP - KEYCAP_PAD;
        }
        self.words(rect, right, &action.label, "", p.text, false);
    }

    fn no_results(&mut self, rect: RectF) {
        let p = &self.theme.palette;
        let x = rect.x + ROW_INSET + ICON + GAP;
        self.text(
            RectF::new(x, rect.y, rect.right() - ROW_INSET - x, rect.h),
            NO_RESULTS,
            self.font(TextSize::Body, false),
            p.text_muted,
        );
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

fn hint(prefix: &str, what: &str) -> PopItem {
    item(
        "",
        PopKind::Hint,
        &format!("{prefix}  {what}"),
        "",
        PopIcon::Kind,
        &[("Use", command(&format!("pop.open {prefix}")))],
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
        vec![
            item("", PopKind::Answer, "87", "12*7+3", PopIcon::Kind, &[("Copy", command("text.copy 87"))]),
            item(
                "web:g",
                PopKind::Web,
                "Search Google for “12*7+3”",
                "www.google.com",
                PopIcon::Kind,
                &[("Open", Action::Open("https://www.google.com/search?q=12*7%2B3".into()))],
            ),
        ],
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
        vec![
            hint("=", "Calculate, convert units, dates and times"),
            hint(">", "Run a command line"),
            hint("/", "Files and folders"),
            hint("@", "Open windows"),
            hint("!", "Processes"),
            hint(":", "Mochi commands and settings"),
        ],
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
        assert!(texts("mixed").contains(&"Ctrl+K".to_string()), "the selected row shows its keys");
        assert!(texts("mixed").contains(&"Folder".to_string()), "other rows say what they are");
        assert!(texts("actions").contains(&"Run as administrator".to_string()));
        assert!(texts("actions").contains(&"Esc".to_string()));
        assert_eq!(texts("empty").iter().filter(|t| *t == NO_RESULTS).count(), 1);
        assert!(!texts("help").contains(&String::new()));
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
        assert_eq!(look.rows[0].rect.y, INPUT_HEIGHT + 1.0 + RULE_GAP + ROW_HEIGHT, "under the title row");
    }
}
