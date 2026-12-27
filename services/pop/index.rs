//! What Pop searches and how it ranks: the apps, browsers, windows and processes the service has read, the
//! commands, settings pages, snippets, scripts and web shortcuts from `[pop]`, and the answers worked out from the
//! query, scored with `fuzzy` plus what was picked before. Pure: the service reads Windows and fills it in.

use mochi_core::command::{Action, BUILT_IN, Invocation};
use mochi_core::events::{PopAction, PopIcon, PopItem, PopKind, PopSettings};
use mochi_core::picture::short_time;
use mochi_core::pop::timers::{self, Start};
use mochi_core::pop::{self, Answer, Scope, calc, colour, currency, dates, fuzzy, learn::Picks, pages, units, zones};
use mochi_core::time::{LocalTime, LocaleNames, length_words};
use mochi_windows::apps::StartApp;
use mochi_windows::files::FoundFile;
use mochi_windows::process::ProcessInfo;

use super::browsers::{Library, Page};

/// Most results sent for one query.
pub(crate) const MOST: usize = 40;
/// Suggestions shown before anything is typed.
const SUGGESTIONS: usize = 8;
/// Answers and keyword matches go above everything scored.
const TOP: i64 = 10_000;

/// Commands offered among everything else (no prefix), with what people would type to find them. All take no
/// argument; `>` lists every command.
const QUICK: &[(&str, &str)] = &[
    ("power.lock", "Lock"),
    ("power.sleep", "Sleep"),
    ("power.hibernate", "Hibernate"),
    ("power.restart", "Restart"),
    ("power.shutdown", "Shut down"),
    ("power.signout", "Sign out"),
    ("tune.open", "Mochi settings"),
    ("config.open", "Edit mochi.toml"),
    ("config.reload", "Reload mochi.toml"),
    ("fresh.check", "Check for Mochi updates"),
    ("mochi.quit", "Quit Mochi"),
    ("media.play_pause", "Play or pause"),
    ("media.next", "Next track"),
    ("media.previous", "Previous track"),
    ("clipboard.clear", "Clear clipboard history"),
    ("bar.focus", "Focus the Bar"),
    ("blob.open", "Open the Blob"),
    ("tray.windows", "Give the tray back to Windows"),
];

/// An open window, as listed when Pop opened.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct OpenWindow {
    pub id: isize,
    pub title: String,
    /// Its program's file name, e.g. `Code.exe`.
    pub program: String,
    /// The workspace Mochi Tiles hides it with.
    pub workspace: Option<String>,
}

/// Where a result's own icon comes from; the service fetches it for the results on show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum IconSource {
    /// What Explorer shows for a path, shortcut or `shell:AppsFolder\…`.
    Target(String),
    Window(isize),
}

/// A result with its score, before icons.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Candidate {
    pub score: i64,
    pub item: PopItem,
    pub icon: Option<IconSource>,
}

/// Where the bank shows its rates to people.
const RATES_PAGE: &str =
    "https://www.ecb.europa.eu/stats/policy_and_exchange_rates/euro_reference_exchange_rates/html/index.en.html";

/// What time it is, how to write it, and how to read another zone's clock.
pub(crate) struct Clock<'a> {
    pub now: LocalTime,
    pub locale: &'a LocaleNames,
    pub utc: i64,
    pub offset_of: &'a dyn Fn(&str, i64) -> Option<i32>,
}

/// Exchange rates, as far as the service has them.
#[derive(Default)]
pub(crate) struct Money {
    /// `[pop] currency`.
    pub on: bool,
    pub rates: Option<currency::Rates>,
    /// Why the last request for them failed.
    pub problem: Option<String>,
    /// The code of the user's own currency.
    pub home: String,
}

/// Everything the service has read.
#[derive(Default)]
pub(crate) struct Index {
    pub money: Money,
    pub apps: crate::apps::AppList,
    pub library: Library,
    pub windows: Vec<OpenWindow>,
    pub processes: Vec<ProcessInfo>,
}

fn action(label: &str, action: Action) -> PopAction {
    PopAction::new(label, action)
}

fn command(name: &str, arg: &str) -> Action {
    Action::Command(Invocation::with_arg(name, arg))
}

fn item(
    key: String,
    kind: PopKind,
    title: impl Into<String>,
    subtitle: impl Into<String>,
    actions: Vec<PopAction>,
) -> PopItem {
    PopItem { key, kind, title: title.into(), subtitle: subtitle.into(), icon: PopIcon::Kind, actions }
}

/// Percent-encodes `text` for a query string: everything but letters, digits and `-._~`.
pub(crate) fn encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => out.push(byte as char),
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

/// A script's command line with `args` in place of `{args}`, or after it when it has no `{args}`.
pub(crate) fn script_line(line: &str, args: &str) -> String {
    if line.contains("{args}") {
        line.replace("{args}", args)
    } else if args.is_empty() {
        line.to_string()
    } else {
        format!("{line} {args}")
    }
}

/// A command line that starts `program` with `args` and, if any, `url`, through `cmd`'s `start`.
fn start_line(program: &str, args: &[String], url: Option<&str>) -> String {
    let mut line = format!("start \"\" \"{program}\"");
    for arg in args {
        line.push(' ');
        if arg.contains(' ') { line.push_str(&format!("\"{arg}\"")) } else { line.push_str(arg) }
    }
    if let Some(url) = url {
        line.push_str(&format!(" \"{url}\""));
    }
    line
}

/// The file name of a path, else the path.
fn file_name(path: &str) -> &str {
    path.rsplit(['\\', '/']).find(|part| !part.is_empty()).unwrap_or(path)
}

/// Scores from `fuzzy::score` below this are letters scattered through the text, which long titles match by chance.
const WORDS: u32 = 400;
/// Scores below this are words found here and there, which long addresses and paths match by chance.
const IN_ORDER: u32 = 500;

/// The best fuzzy score of `query` over a result's main text and, scored lower, its other words (addresses, paths,
/// descriptions), which count only when the query's words appear in them.
fn best(query: &str, main: &str, others: &[&str]) -> Option<i64> {
    best_of(fuzzy::score(query, main), query, others)
}

/// `best`, without scattered-letter matches in the main text either: for pages, whose titles are long and many.
fn best_words(query: &str, main: &str, others: &[&str]) -> Option<i64> {
    best_of(fuzzy::score(query, main).filter(|&s| s >= WORDS), query, others)
}

fn best_of(main: Option<u32>, query: &str, others: &[&str]) -> Option<i64> {
    // A secondary match can add at most 70% of an exact match.
    if main.is_some_and(|score| score >= 700) {
        return main.map(i64::from);
    }
    let other = others
        .iter()
        .filter_map(|text| fuzzy::score(query, text).filter(|&s| s >= IN_ORDER && words_start(query, text)))
        .max();
    main.map(i64::from).max(other.map(|s| i64::from(s) * 7 / 10))
}

/// Whether every word of `query` starts a word of `text` (after a non-alphanumeric character or at its start), so
/// `github` finds `https://github.com/…` but `km` does not find letters inside a token in an address.
fn words_start(query: &str, text: &str) -> bool {
    query.split_whitespace().all(|word| {
        let mut start = true;
        text.char_indices().any(|(at, ch)| {
            let boundary = start;
            start = !ch.is_alphanumeric();
            if !boundary {
                return false;
            }
            let mut candidate = text[at..].chars().map(fuzzy::fold);
            word.chars().map(fuzzy::fold).all(|c| candidate.next() == Some(c))
        })
    })
}

/// How much a kind of result counts against the others, in percent.
fn weight(kind: PopKind) -> i64 {
    match kind {
        PopKind::App => 100,
        PopKind::Window => 92,
        PopKind::Setting | PopKind::Snippet | PopKind::Script => 85,
        PopKind::Command | PopKind::Bookmark | PopKind::Profile => 80,
        PopKind::File | PopKind::Folder => 75,
        PopKind::Web => 70,
        PopKind::History => 60,
        _ => 100,
    }
}

impl Index {
    /// Results for `text` as typed, best first, at most `MOST`; files come separately (`files`).
    pub(crate) fn search(&self, text: &str, settings: &PopSettings, picks: &Picks, clock: &Clock) -> Vec<Candidate> {
        let query = pop::parse(text);
        let words = query.text;
        let mut out: Vec<Candidate> = Vec::new();
        let add = |out: &mut Vec<Candidate>, item: PopItem, icon: Option<IconSource>, score: i64| {
            let learned = if item.key.is_empty() { 0 } else { i64::from(picks.boost(&item.key, text, clock.utc)) };
            out.push(Candidate { score: score * weight(item.kind) / 100 + learned, item, icon });
        };
        match query.scope {
            Scope::Help => return help(),
            Scope::All if words.is_empty() => return self.suggestions(settings, picks, clock),
            Scope::All => {
                for answer in answers(words, clock).into_iter().chain(self.money.answer(words)) {
                    out.push(Candidate { score: TOP + 1, item: answer, icon: None });
                }
                if let Some(id) = &settings.timers
                    && let Some(start) = timers::parse(words)
                {
                    out.push(Candidate { score: TOP + 1, item: timer_item(id, start, clock), icon: None });
                }
                // A trailing space is significant: `deploy ` runs the script with no arguments.
                self.keywords(text, settings, &mut out);
            }
            Scope::Calculator => {
                let answers = answers(words, clock).into_iter().chain(self.money.answer(words));
                out.extend(answers.map(|item| Candidate { score: TOP, item, icon: None }));
                return out;
            }
            _ => {}
        }
        let all = query.scope == Scope::All;
        let wants = |scope: Scope| all || query.scope == scope;
        // An empty query lists everything of a prefix's kind.
        let score = |main: &str, others: &[&str]| if words.is_empty() { Some(1) } else { best(words, main, others) };
        let page_score =
            |main: &str, others: &[&str]| if words.is_empty() { Some(1) } else { best_words(words, main, others) };
        if all {
            for app in self.apps.iter() {
                let program = app.path.as_deref().map(file_name).unwrap_or_default();
                let Some(found) = score(&app.name, &[program]) else { continue };
                add(&mut out, app_item(app), Some(IconSource::Target(app.target())), found);
            }
            for (name, title) in QUICK {
                let Some(found) = score(title, &[name]) else { continue };
                let item = item(
                    format!("cmd:{name}"),
                    PopKind::Command,
                    *title,
                    *name,
                    vec![action("Run", Action::command(*name))],
                );
                add(&mut out, item, None, found);
            }
        }
        if wants(Scope::Commands) {
            for id in &settings.bits {
                let name = format!("bit.{id}.open");
                let title = format!("Open {id}");
                let Some(found) = score(&title, &[&name]) else { continue };
                let item = item(
                    format!("cmd:{name}"),
                    PopKind::Command,
                    &title,
                    &name,
                    vec![action("Open", Action::command(&name))],
                );
                add(&mut out, item, None, found);
            }
        }
        if query.scope == Scope::Commands {
            let typed = Invocation::parse(words);
            for (name, about) in BUILT_IN.iter().chain(mochi_core::panel::COMMANDS) {
                if typed.arg.is_some() && typed.name == *name {
                    let run = Action::Command(typed.clone());
                    let item =
                        item(String::new(), PopKind::Command, format!("Run {typed}"), *about, vec![action("Run", run)]);
                    out.push(Candidate { score: TOP, item, icon: None });
                }
                let Some(found) = score(name, &[about]) else { continue };
                let item = item(
                    format!("cmd:{name}"),
                    PopKind::Command,
                    *name,
                    *about,
                    vec![action("Run", Action::command(*name))],
                );
                add(&mut out, item, None, found);
            }
        }
        if wants(Scope::Settings) {
            for (title, uri, extra) in pages::PAGES {
                let Some(found) = score(title, &[extra]) else { continue };
                let item = item(
                    format!("set:{uri}"),
                    PopKind::Setting,
                    *title,
                    *uri,
                    vec![action("Open", Action::Open(uri.to_string()))],
                );
                add(&mut out, item, None, found);
            }
        }
        if wants(Scope::Windows) {
            for window in &self.windows {
                let Some(found) = score(&window.title, &[&window.program]) else { continue };
                let id = window.id.to_string();
                let actions = vec![
                    action("Switch to", command("window.focus", &id)),
                    action("Close", command("window.close", &id)),
                    action("Minimise", command("window.minimise", &id)),
                ];
                let subtitle = match &window.workspace {
                    Some(name) => format!("{} · workspace {name}", window.program),
                    None => window.program.clone(),
                };
                let item = item(String::new(), PopKind::Window, &window.title, subtitle, actions);
                add(&mut out, item, Some(IconSource::Window(window.id)), found);
            }
        }
        if query.scope == Scope::Processes {
            for process in &self.processes {
                let pid = process.pid.to_string();
                let Some(found) = score(&process.name, &[&pid]) else { continue };
                let actions = vec![
                    action("End process", command("process.end", &pid)),
                    action("Copy id", command("text.copy", &pid)),
                ];
                let item = item(
                    String::new(),
                    PopKind::Process,
                    format!("End {}", process.name),
                    format!("Process {pid}"),
                    actions,
                );
                add(&mut out, item, None, found);
            }
        }
        if wants(Scope::Browser) {
            let library = &self.library;
            for profile in &library.profiles {
                let Some((program, args)) = &profile.launch else { continue };
                let title = format!("{}: {}", profile.browser, profile.name);
                let Some(found) = score(&title, &[profile.browser]) else { continue };
                let key = format!("profile:{}|{}", profile.browser, profile.dir.display());
                let item = item(
                    key,
                    PopKind::Profile,
                    &title,
                    "Browser profile",
                    vec![action("Open", Action::Run(start_line(program, args, None)))],
                );
                add(&mut out, item, Some(IconSource::Target(program.clone())), found);
            }
            // Prefer a matching bookmark, but keep a page findable by its original title after a bookmark rename.
            let mut bookmarked = std::collections::HashSet::new();
            for page in &library.bookmarks {
                let folder = page.folder.as_deref().unwrap_or_default();
                let Some(found) = page_score(&page.title, &[&page.url, folder]) else { continue };
                bookmarked.insert(page.url.as_str());
                add(&mut out, self.page_item(page, PopKind::Bookmark), None, found);
            }
            for page in &library.history {
                let Some(found) = page_score(&page.title, &[&page.url]) else { continue };
                if bookmarked.contains(page.url.as_str()) {
                    continue;
                }
                // On a bare `*`, visits must not bury all profiles and bookmarks below the 40-result cut.
                let visits = if words.is_empty() { 0 } else { i64::from(page.visits.min(50)) };
                add(&mut out, self.page_item(page, PopKind::History), None, found + visits);
            }
        }
        if wants(Scope::Snippets) {
            for (name, text) in &settings.snippets {
                let Some(found) = score(name, &[text]) else { continue };
                add(&mut out, snippet_item(name, text), None, found);
            }
            for (keyword, line) in &settings.scripts {
                let Some(found) = score(keyword, &[line]) else { continue };
                let item = item(
                    format!("script:{keyword}"),
                    PopKind::Script,
                    format!("{keyword} …"),
                    line,
                    vec![action("Type its arguments", command("pop.open", &format!("{keyword} ")))],
                );
                add(&mut out, item, None, found);
            }
        }
        if all {
            for (keyword, address) in &settings.web {
                let Some(found) = score(keyword, &[]) else { continue };
                let item = item(
                    format!("web:{keyword}"),
                    PopKind::Web,
                    format!("{keyword} …"),
                    address,
                    vec![action("Type what to look for", command("pop.open", &format!("{keyword} ")))],
                );
                add(&mut out, item, None, found);
            }
        }
        sort(&mut out);
        if all && let Some(fallback) = web_fallback(words, settings) {
            out.truncate(MOST - 1);
            out.push(Candidate { score: 0, item: fallback, icon: None });
        }
        out
    }

    fn page_item(&self, page: &Page, kind: PopKind) -> PopItem {
        let mut actions = vec![action("Open", Action::Open(page.url.clone()))];
        if let Some(profile) = self.library.profiles.get(page.profile)
            && let Some((program, args)) = &profile.launch
        {
            let label = format!("Open in {}: {}", profile.browser, profile.name);
            actions.push(action(&label, Action::Run(start_line(program, args, Some(&page.url)))));
        }
        actions.push(action("Copy link", command("text.copy", &page.url)));
        let title = if page.title.trim().is_empty() { &page.url } else { &page.title };
        let subtitle = match &page.folder {
            _ if title == &page.url => page.folder.clone().unwrap_or_default(),
            Some(folder) if !folder.is_empty() => format!("{folder} · {}", page.url),
            _ => page.url.clone(),
        };
        item(format!("url:{}", page.url), kind, title, subtitle, actions)
    }

    /// Web shortcuts and scripts named by the first word, with what follows it.
    fn keywords(&self, words: &str, settings: &PopSettings, out: &mut Vec<Candidate>) {
        let Some((keyword, rest)) = pop::keyword(words) else { return };
        if let Some((_, address)) = settings.web.iter().find(|(k, _)| k == keyword)
            && !rest.is_empty()
        {
            let url = address.replace("{query}", &encode(rest));
            let item = item(
                format!("web:{keyword}"),
                PopKind::Web,
                format!("Search {keyword} for {rest}"),
                url.clone(),
                vec![action("Open", Action::Open(url.clone())), action("Copy link", command("text.copy", &url))],
            );
            out.push(Candidate { score: TOP + 2, item, icon: None });
        }
        if let Some((_, line)) = settings.scripts.iter().find(|(k, _)| k == keyword) {
            let run = script_line(line, rest);
            let item = item(
                format!("script:{keyword}"),
                PopKind::Script,
                format!("Run {keyword} {rest}").trim_end().to_string(),
                run.clone(),
                vec![action("Run", Action::Run(run.clone())), action("Copy command line", command("text.copy", &run))],
            );
            out.push(Candidate { score: TOP + 2, item, icon: None });
        }
    }

    /// What shows before anything is typed: what was picked most, then a hint.
    fn suggestions(&self, settings: &PopSettings, picks: &Picks, clock: &Clock) -> Vec<Candidate> {
        let mut out: Vec<Candidate> = picks
            .top(SUGGESTIONS * 2, clock.utc)
            .into_iter()
            .filter_map(|key| self.resolve(key, settings))
            .take(SUGGESTIONS)
            .enumerate()
            .map(|(i, (mut item, icon))| {
                item.actions.push(action("Forget this pick", command("pop.forget", &item.key)));
                Candidate { score: (SUGGESTIONS - i) as i64, item, icon }
            })
            .collect();
        let hint = item(
            String::new(),
            PopKind::Hint,
            "Type to search apps, files, settings and the web",
            "? lists the prefixes: = calculate, > commands, / files, @ windows …",
            vec![action("Show the prefixes", command("pop.open", "?"))],
        );
        out.push(Candidate { score: 0, item: hint, icon: None });
        out
    }

    /// The result a learned key stands for, if it still exists.
    pub(crate) fn resolve(&self, key: &str, settings: &PopSettings) -> Option<(PopItem, Option<IconSource>)> {
        let (kind, what) = key.split_once(':')?;
        match kind {
            "app" => {
                let app = self.apps.iter().find(|app| app_key(app)[4..] == *what)?;
                Some((app_item(app), Some(IconSource::Target(app.target()))))
            }
            "file" | "folder" if settings.files != mochi_core::events::PopFiles::Off => {
                let found = FoundFile { path: what.to_string(), folder: kind == "folder" };
                std::path::Path::new(what).exists().then(|| file_item(&found))
            }
            "url" => {
                let library = &self.library;
                let (page, kind) = match library.bookmarks.iter().find(|p| p.url == what) {
                    Some(page) => (page, PopKind::Bookmark),
                    None => (library.history.iter().find(|p| p.url == what)?, PopKind::History),
                };
                Some((self.page_item(page, kind), None))
            }
            "cmd" => {
                let about = QUICK
                    .iter()
                    .map(|(n, t)| (*n, *t))
                    .chain(BUILT_IN.iter().copied())
                    .chain(mochi_core::panel::COMMANDS.iter().copied())
                    .find(|(n, _)| *n == what)
                    .map(|(_, t)| t.to_string())
                    .or_else(|| {
                        let id = what.strip_prefix("bit.")?.strip_suffix(".open")?;
                        settings.bits.iter().any(|b| b == id).then(|| format!("Open {id}"))
                    })?;
                let actions = vec![action("Run", Action::command(what))];
                Some((item(key.to_string(), PopKind::Command, about, what, actions), None))
            }
            "set" => {
                let (title, uri, _) = pages::PAGES.iter().find(|(_, uri, _)| *uri == what)?;
                let actions = vec![action("Open", Action::Open(uri.to_string()))];
                Some((item(key.to_string(), PopKind::Setting, *title, *uri, actions), None))
            }
            "snip" => {
                let (name, text) = settings.snippets.iter().find(|(n, _)| n == what)?;
                Some((snippet_item(name, text), None))
            }
            "profile" => {
                let profile =
                    self.library.profiles.iter().find(|p| format!("{}|{}", p.browser, p.dir.display()) == what)?;
                let (program, args) = profile.launch.as_ref()?;
                let actions = vec![action("Open", Action::Run(start_line(program, args, None)))];
                let title = format!("{}: {}", profile.browser, profile.name);
                Some((
                    item(key.to_string(), PopKind::Profile, title, "Browser profile", actions),
                    Some(IconSource::Target(program.clone())),
                ))
            }
            _ => None,
        }
    }

    /// Files found for `text`, scored like the rest; `local` are the results already sent, which they join.
    pub(crate) fn with_files(
        &self,
        text: &str,
        mut local: Vec<Candidate>,
        files: &[FoundFile],
        picks: &Picks,
        utc: i64,
    ) -> Vec<Candidate> {
        let query = pop::parse(text);
        let fallback = local.pop_if(|c| c.item.kind == PopKind::Web && c.score == 0);
        for found in files {
            let name = file_name(&found.path);
            // Everything and the index match more loosely than Pop; such files still show, below good matches.
            let fuzzy = best(query.text, name, &[&found.path]).unwrap_or(100);
            let (item, icon) = file_item(found);
            if local.iter().any(|c| c.item.key == item.key) {
                continue;
            }
            let learned = i64::from(picks.boost(&item.key, text, utc));
            local.push(Candidate { score: fuzzy * weight(item.kind) / 100 + learned, item, icon });
        }
        sort(&mut local);
        local.truncate(MOST - usize::from(fallback.is_some()));
        local.extend(fallback);
        local
    }
}

/// Best first; equal scores keep their order.
fn sort(out: &mut Vec<Candidate>) {
    out.sort_by_key(|c| std::cmp::Reverse(c.score));
    let mut seen = std::collections::HashSet::new();
    let mut kept = 0;
    out.retain(|c| {
        if kept == MOST || (!c.item.key.is_empty() && !seen.insert(c.item.key.clone())) {
            return false;
        }
        kept += 1;
        true
    });
}

/// `app:<id>|<name>`: two Start entries may start the same program under different names.
fn app_key(app: &StartApp) -> String {
    format!("app:{}|{}", app.id, app.name)
}

fn app_item(app: &StartApp) -> PopItem {
    let target = app.target();
    let mut actions = vec![action("Open", command("shell.launch", &target))];
    if app.admin {
        actions.push(action("Run as administrator", command("shell.admin", &target)));
    }
    if let Some(path) = &app.path {
        actions.push(action("Open file location", command("shell.reveal", path)));
        actions.push(action("Copy path", command("text.copy", path)));
    }
    let subtitle = app.path.clone().unwrap_or_default();
    item(app_key(app), PopKind::App, &app.name, subtitle, actions)
}

pub(crate) fn file_item(found: &FoundFile) -> (PopItem, Option<IconSource>) {
    let path = &found.path;
    let kind = if found.folder { PopKind::Folder } else { PopKind::File };
    let prefix = if found.folder { "folder" } else { "file" };
    let actions = vec![
        action("Open", command("shell.launch", path)),
        action("Open file location", command("shell.reveal", path)),
        action("Copy path", command("text.copy", path)),
    ];
    let item = item(format!("{prefix}:{path}"), kind, file_name(path), path.as_str(), actions);
    (item, Some(IconSource::Target(path.clone())))
}

fn snippet_item(name: &str, text: &str) -> PopItem {
    let first = text.lines().next().unwrap_or_default();
    let actions = vec![action("Paste", command("text.paste", text)), action("Copy", command("text.copy", text))];
    item(format!("snip:{name}"), PopKind::Snippet, name, first, actions)
}

/// A timer or focus session for the Timers Bit `id` to start.
fn timer_item(id: &str, start: Start, clock: &Clock) -> PopItem {
    let until = |seconds| format!("Until {}", short_time(&clock.now.plus_seconds(seconds), clock.locale));
    let (title, about, start) = match start {
        Start::Timer(length) => (
            format!("Start a timer for {}", length_words(length)),
            until(length),
            command(&format!("bit.{id}.start"), &format!("{length}s")),
        ),
        Start::Focus(Some(length)) => (
            format!("Focus for {}", length_words(length)),
            until(length),
            command(&format!("bit.{id}.focus_start"), &format!("{length}s")),
        ),
        Start::Focus(None) => (
            "Start a focus session".to_string(),
            "focus 45 sets how many minutes".to_string(),
            Action::command(format!("bit.{id}.focus_start")),
        ),
    };
    item(String::new(), PopKind::Timer, title, about, vec![action("Start", start)])
}

/// The prefixes, each filling the query with itself.
fn help() -> Vec<Candidate> {
    pop::PREFIXES
        .iter()
        .filter(|(_, scope, _)| *scope != Scope::Help)
        .enumerate()
        .map(|(i, (prefix, _, about))| {
            let actions = vec![action("Use it", command("pop.open", &prefix.to_string()))];
            let item = item(String::new(), PopKind::Hint, *about, "", actions);
            Candidate { score: -(i as i64), item, icon: None }
        })
        .collect()
}

fn answer(answer: Answer) -> PopItem {
    let actions = vec![action("Copy", command("text.copy", &answer.copy))];
    item(String::new(), PopKind::Answer, answer.title, answer.subtitle, actions)
}

impl Money {
    /// An amount of money in another currency, or what it takes to say; None for other text, and until rates arrive.
    fn answer(&self, text: &str) -> Option<PopItem> {
        let question = currency::question(text)?;
        let hint = |title: &str, about: String, action| item(String::new(), PopKind::Hint, title, about, vec![action]);
        if !self.on {
            // `10 try` may be meant otherwise; two currencies are not.
            question.to?;
            let about = "Switch them on in Tune, under Pop: they come from the European Central Bank".to_string();
            return Some(hint("Exchange rates are off", about, action("Open Tune", Action::command("tune.open"))));
        }
        match (&self.rates, &self.problem) {
            (Some(rates), _) => currency::convert(&question, rates, &self.home).map(answer),
            (None, Some(problem)) => {
                let page = action("Open the bank's page", Action::Open(RATES_PAGE.into()));
                Some(hint("No exchange rates right now", problem.clone(), page))
            }
            (None, None) => None,
        }
    }
}

/// Calculations, conversions, colours, dates and times worked out from the query.
fn answers(text: &str, clock: &Clock) -> Vec<PopItem> {
    let mut out = Vec::new();
    if let Some(found) = units::convert(text).or_else(|| calc::evaluate(text)) {
        out.push(answer(found));
    }
    if let Some(found) = dates::answer(text, clock.now, clock.locale) {
        out.push(answer(found));
    }
    let here = i32::from(clock.now.utc_offset_minutes);
    if let Some(found) = zones::answer(text, clock.utc, here, clock.locale, clock.offset_of) {
        out.push(answer(found));
    }
    if let Some(rgb) = colour::parse(text) {
        let [hex, rgb_text, hsl] = colour::formats(rgb);
        let actions = vec![
            action(&format!("Copy {hex}"), command("text.copy", &hex)),
            action(&format!("Copy {rgb_text}"), command("text.copy", &rgb_text)),
            action(&format!("Copy {hsl}"), command("text.copy", &hsl)),
        ];
        let mut colour = item(String::new(), PopKind::Colour, hex.clone(), format!("{rgb_text} · {hsl}"), actions);
        colour.icon = PopIcon::Colour(rgb);
        out.push(colour);
    }
    out
}

/// The web search offered at the end of the results, when `[pop] search` names a shortcut.
fn web_fallback(words: &str, settings: &PopSettings) -> Option<PopItem> {
    let keyword = settings.search.as_deref()?;
    let (_, address) = settings.web.iter().find(|(k, _)| k == keyword)?;
    if words.is_empty() {
        return None;
    }
    let url = address.replace("{query}", &encode(words));
    let actions = vec![action("Open", Action::Open(url.clone())), action("Copy link", command("text.copy", &url))];
    Some(item(format!("web:{keyword}"), PopKind::Web, format!("Search the web for {words}"), url, actions))
}

#[cfg(test)]
mod tests {
    use super::*;
    use mochi_core::events::PopFiles;

    fn index() -> Index {
        let app = |name: &str, id: &str| StartApp { name: name.into(), id: id.into(), path: None, admin: true };
        let page = |url: &str, title: &str, visits: u32| Page {
            url: url.into(),
            title: title.into(),
            folder: None,
            visits,
            last: 0,
            profile: 0,
        };
        Index {
            money: Money::default(),
            apps: vec![
                app("Visual Studio Code", "Microsoft.VisualStudioCode"),
                app("Google Chrome", "Chrome"),
                app("Calculator", "Microsoft.WindowsCalculator_8wekyb3d8bbwe!App"),
            ]
            .into(),
            library: Library {
                profiles: Vec::new(),
                bookmarks: vec![page("https://github.com/barttob/mochi", "Mochi on GitHub", 3)],
                history: vec![
                    page("https://code.visualstudio.com/", "Visual Studio Code - Code Editing", 40),
                    page("https://github.com/barttob/mochi", "Mochi on GitHub", 9),
                ],
            },
            windows: vec![OpenWindow {
                id: 42,
                title: "notes.txt - Notepad".into(),
                program: "notepad.exe".into(),
                workspace: Some("mail".into()),
            }],
            processes: vec![ProcessInfo { pid: 7, name: "notepad.exe".into() }],
        }
    }

    fn settings() -> PopSettings {
        PopSettings {
            files: PopFiles::Auto,
            browsers: true,
            learn: true,
            currency: false,
            web: vec![("gh".into(), "https://github.com/search?q={query}".into())],
            search: Some("gh".into()),
            snippets: vec![("sig".into(), "Best regards\nAna".into())],
            scripts: vec![("deploy".into(), "pwsh -File deploy.ps1 {args}".into())],
            bits: vec!["clock".into()],
            timers: Some("egg".into()),
        }
    }

    fn search(index: &Index, text: &str, picks: &Picks) -> Vec<Candidate> {
        let offset_of = |_: &str, _: i64| Some(540);
        let now = LocalTime::on_date(2026, 12, 18, 10, 0).unwrap();
        let clock = Clock { now, locale: &LocaleNames::english(), utc: 1_797_588_000, offset_of: &offset_of };
        index.search(text, &settings(), picks, &clock)
    }

    fn titles(found: &[Candidate]) -> Vec<&str> {
        found.iter().map(|c| c.item.title.as_str()).collect()
    }

    #[test]
    fn apps_come_before_pages_and_the_web_search_comes_last() {
        let found = search(&index(), "vs code", &Picks::default());
        assert_eq!(found[0].item.title, "Visual Studio Code");
        assert_eq!(found[0].item.kind, PopKind::App);
        assert_eq!(
            found[0].item.actions[0].action,
            command("shell.launch", "shell:AppsFolder\\Microsoft.VisualStudioCode")
        );
        assert_eq!(found[0].icon, Some(IconSource::Target("shell:AppsFolder\\Microsoft.VisualStudioCode".into())));
        let last = found.last().unwrap();
        assert_eq!(last.item.title, "Search the web for vs code");
        assert_eq!(last.item.actions[0].action, Action::Open("https://github.com/search?q=vs%20code".into()));
    }

    #[test]
    fn a_bookmarked_page_is_listed_once() {
        let found = search(&index(), "mochi github", &Picks::default());
        let pages: Vec<_> = found.iter().filter(|c| c.item.key == "url:https://github.com/barttob/mochi").collect();
        assert_eq!(pages.len(), 1);
        assert_eq!(pages[0].item.kind, PopKind::Bookmark);
    }

    #[test]
    fn bookmarks_remain_visible_and_the_original_page_title_is_still_searchable() {
        let mut index = index();
        index.library.bookmarks[0].title = "Saved project".into();
        index.library.history[1].title = "Original title".into();
        let picks = Picks::default();
        let pages = search(&index, "*", &picks);
        assert_eq!(titles(&pages), ["Saved project", "Visual Studio Code - Code Editing"]);
        let by_original = search(&index, "*original", &picks);
        assert_eq!(by_original[0].item.actions[0].action, Action::Open("https://github.com/barttob/mochi".into()));
    }

    #[test]
    fn typed_timers_come_first_and_name_the_bit_in_use() {
        let first = |text: &str| search(&index(), text, &Picks::default()).remove(0).item;
        let timer = first("timer 1h 30m");
        assert_eq!((timer.kind, timer.title.as_str()), (PopKind::Timer, "Start a timer for 1 h 30 min"));
        assert_eq!(timer.subtitle, "Until 11:30");
        assert_eq!(timer.actions[0].action, command("bit.egg.start", "5400s"));
        assert_eq!(first("focus 45").actions[0].action, command("bit.egg.focus_start", "2700s"));
        assert_eq!(first("focus").actions[0].action, Action::command("bit.egg.focus_start"));

        let offset_of = |_: &str, _: i64| None;
        let clock = Clock { now: LocalTime::default(), locale: &LocaleNames::english(), utc: 0, offset_of: &offset_of };
        let without = PopSettings { timers: None, ..settings() };
        let found = index().search("timer 10", &without, &Picks::default(), &clock);
        assert!(found.iter().all(|c| c.item.kind != PopKind::Timer), "nothing to run it");
    }

    #[test]
    fn money_is_converted_once_it_is_switched_on_and_the_rates_arrive() {
        let mut index = index();
        let picks = Picks::default();
        let kinds = |index: &Index, text: &str| -> Vec<(PopKind, String)> {
            let found = search(index, text, &picks).into_iter().map(|c| (c.item.kind, c.item.title));
            found.filter(|(kind, _)| matches!(kind, PopKind::Answer | PopKind::Hint)).collect()
        };
        assert_eq!(kinds(&index, "100 eur in usd"), [(PopKind::Hint, "Exchange rates are off".into())]);
        assert!(kinds(&index, "100 eur").is_empty(), "no advertising beside what may be something else");
        index.money = Money { on: true, home: "PLN".into(), ..Money::default() };
        assert!(kinds(&index, "100 eur in usd").is_empty(), "on their way");
        index.money.problem = Some("no connection".into());
        assert_eq!(kinds(&index, "100 eur in usd"), [(PopKind::Hint, "No exchange rates right now".into())]);
        index.money.rates = currency::Rates::read("<Cube time='2026-12-24'><Cube currency='USD' rate='1.2'/></Cube>");
        for text in ["100 eur in usd", "= 100 eur in usd"] {
            assert_eq!(kinds(&index, text), [(PopKind::Answer, "120.00 USD".into())], "old rates beat none: {text}");
        }
    }

    #[test]
    fn folder_names_match_across_accents_but_not_inside_words() {
        let mut index = index();
        index.library.bookmarks[0].folder = Some("Bar/Café".into());
        let picks = Picks::default();
        assert_eq!(titles(&search(&index, "*cafe", &picks)), ["Mochi on GitHub"]);
        assert!(search(&index, "*afe", &picks).is_empty());
    }

    #[test]
    fn keywords_answers_and_prefixes() {
        let index = index();
        let picks = Picks::default();
        let found = search(&index, "gh mochi shell", &picks);
        assert_eq!(found[0].item.actions[0].action, Action::Open("https://github.com/search?q=mochi%20shell".into()));
        let prompt = search(&index, "deploy", &picks);
        assert_eq!(prompt[0].item.actions[0].action, command("pop.open", "deploy "));
        let ready = search(&index, "deploy ", &picks);
        assert_eq!(ready[0].item.actions[0].action, Action::Run("pwsh -File deploy.ps1 ".into()));
        let found = search(&index, "deploy staging eu", &picks);
        assert_eq!(found[0].item.actions[0].action, Action::Run("pwsh -File deploy.ps1 staging eu".into()));
        assert_eq!(script_line("backup", "now"), "backup now");
        let found = search(&index, "12*7+3", &picks);
        assert_eq!((found[0].item.kind, found[0].item.title.as_str()), (PopKind::Answer, "= 87"));
        assert_eq!(found[0].item.actions[0].action, command("text.copy", "87"));
        let found = search(&index, "#89b4fa", &picks);
        assert_eq!(found[0].item.icon, PopIcon::Colour([0x89, 0xb4, 0xfa]));

        assert_eq!(titles(&search(&index, "= 2^10", &picks)), ["= 1024"]);
        let found = search(&index, "@note", &picks);
        assert_eq!(titles(&found), ["notes.txt - Notepad"]);
        assert_eq!(found[0].item.actions[0].action, command("window.focus", "42"));
        assert_eq!(found[0].item.subtitle, "notepad.exe · workspace mail");
        assert!(search(&index, "notepad", &picks).iter().all(|c| c.item.kind != PopKind::Process));
        let found = search(&index, "!notepad", &picks);
        assert_eq!(found[0].item.actions[0].action, command("process.end", "7"));
        assert!(titles(&search(&index, ">", &picks)).contains(&"pop.open"));
        let found = search(&index, "> media.seek 0.5", &picks);
        assert_eq!(found[0].item.actions[0].action, Action::Command(Invocation::with_arg("media.seek", "0.5")));
        assert_eq!(search(&index, "?", &picks).len(), pop::PREFIXES.len() - 1);
        let found = search(&index, ";sig", &picks);
        assert_eq!(found[0].item.actions[0].action, command("text.paste", "Best regards\nAna"));
    }

    #[test]
    fn picks_lift_results_and_fill_the_empty_query() {
        let index = index();
        let mut picks = Picks::default();
        let before = search(&index, "co", &picks);
        assert_ne!(before[0].item.title, "Calculator");
        for _ in 0..5 {
            picks.record("app:Microsoft.WindowsCalculator_8wekyb3d8bbwe!App|Calculator", "co", 1_797_588_000);
        }
        assert_eq!(search(&index, "co", &picks)[0].item.title, "Calculator");

        picks.record("cmd:bit.clock.open", "clock", 1_797_588_000);
        picks.record("app:gone", "x", 1_797_588_000);
        let suggestions = search(&index, "", &picks);
        assert_eq!(
            titles(&suggestions),
            ["Calculator", "Open clock", "Type to search apps, files, settings and the web"]
        );
        assert_eq!(suggestions[0].item.actions.last().unwrap().action, command("pop.forget", &suggestions[0].item.key));
    }

    #[test]
    fn files_join_the_results_above_the_web_search() {
        let index = index();
        let local = search(&index, "roadmap", &Picks::default());
        let files = [
            FoundFile { path: r"D:\DEV\mochi\ROADMAP.md".into(), folder: false },
            FoundFile { path: r"D:\DEV\roadmaps".into(), folder: true },
        ];
        let merged = index.with_files("roadmap", local, &files, &Picks::default(), 0);
        assert_eq!(titles(&merged), ["roadmaps", "ROADMAP.md", "Search the web for roadmap"]);
        assert_eq!(merged[0].item.kind, PopKind::Folder);
        assert_eq!(merged[1].item.key, r"file:D:\DEV\mochi\ROADMAP.md");
        assert_eq!(merged[1].item.actions[1].action, command("shell.reveal", r"D:\DEV\mochi\ROADMAP.md"));
    }

    #[test]
    fn addresses_match_by_their_words_only() {
        let mut index = index();
        let junk = "https://teams.microsoft.com/v2/authv2#code=1.AREAIwVfSB2KY0aSktdPG6bZZcDmPF4fK4VCjUt17nh4c0Y";
        index.library.history.push(Page {
            url: junk.into(),
            title: "Microsoft Teams".into(),
            folder: None,
            visits: 1,
            last: 0,
            profile: 0,
        });
        let found = search(&index, "5 km in mi", &Picks::default());
        assert!(found.iter().all(|c| c.item.kind != PopKind::History), "{:?}", titles(&found));
        let found = search(&index, "barttob", &Picks::default());
        assert_eq!(found[0].item.key, "url:https://github.com/barttob/mochi");
    }

    #[test]
    fn encodes_query_text() {
        assert_eq!(encode("a b&c/ü"), "a%20b%26c%2F%C3%BC");
    }
}
