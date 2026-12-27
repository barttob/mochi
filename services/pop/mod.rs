//! The Pop service: Pop's index of apps, browsers, windows and processes, its answers to each query, file searches
//! through Everything or Windows' search index, and what the user picks, remembered in `pop.txt`.
//!
//! One worker thread owns the index and answers `PopQuery` at once from what it holds; files are looked for on a
//! second worker that waits for typing to settle, and join the results in a second `Event::Pop` with the same
//! `seq`. Apps come from the list shared with Box (`crate::apps`) and browsers are read on short-lived threads (at
//! start, and now and then as Pop opens), so a query never waits for them.

mod browsers;
mod index;
mod sqlite;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use mochi_core::events::{Event, IconRef, PopFiles, PopIcon, PopResults, PopSettings, ServiceCommand};
use mochi_core::pop::{self, Scope, currency, learn::Picks};
use mochi_core::time::LocaleNames;
use mochi_windows::files::{self, FoundFile};
use mochi_windows::toplevel::{self, WindowId};
use mochi_windows::{http, icons, locale, process, registry, tasks};

use crate::apps::{AppList, Apps};
use crate::worker::{Inbox, Poster, Wake, Worker};
use crate::{Service, Sink, store};

use browsers::Library;
use index::{Candidate, Clock, IconSource, Index, Money, OpenWindow};

/// Results that get their own icon; the rest show their kind's glyph until scrolled to and searched again.
const ICONS: usize = 16;
/// Files asked for per query.
const FILES: usize = 30;
/// Typing settles this long before files are looked for.
const SETTLE: Duration = Duration::from_millis(120);
const EVERYTHING_WAIT: Duration = Duration::from_millis(1500);
/// Browsers are read again when Pop opens this long after the last read.
const BROWSERS_EVERY: Duration = Duration::from_secs(15 * 60);
const HISTORY_PER_PROFILE: usize = 2000;
/// The European Central Bank's reference rates. They change once every working day, at about 16:00 in Frankfurt.
const RATES: &str = "https://www.ecb.europa.eu/stats/eurofxref/eurofxref-daily.xml";
/// Rates are fetched again for a currency typed this long after the last time.
const RATES_EVERY: Duration = Duration::from_secs(60 * 60);
/// And sooner when that failed.
const RATES_RETRY: Duration = Duration::from_secs(20);
const RATES_WAIT: Duration = Duration::from_secs(10);
/// Icons kept for results no longer on show, at most.
const KEEP_ICONS: usize = 1500;

pub(crate) struct PopService {
    worker: Worker<Message>,
}

impl Service for PopService {
    fn command(&self, command: ServiceCommand) {
        self.worker.post(Message::Command(command));
    }
}

enum Message {
    Command(ServiceCommand),
    Apps(AppList),
    Library(Library),
    Files {
        seq: u64,
        found: Vec<FoundFile>,
    },
    /// The bank's answer.
    Rates(Result<String, String>),
}

struct FileJob {
    seq: u64,
    text: String,
}

pub(crate) fn start(settings: &PopSettings, sink: Sink) -> PopService {
    let settings = settings.clone();
    PopService { worker: Worker::spawn("mochi-pop", move |inbox| run(settings, sink, inbox)) }
}

/// The last query answered, which late apps, browsers and files update.
struct Last {
    seq: u64,
    text: String,
    candidates: Vec<Candidate>,
    /// Files are still being looked for.
    searching: bool,
}

struct State {
    settings: PopSettings,
    locale: LocaleNames,
    sink: Sink,
    poster: Poster<Message>,
    apps: Apps,
    index: Index,
    picks: Picks,
    picks_path: Option<PathBuf>,
    icons: HashMap<String, Option<IconRef>>,
    last: Option<Last>,
    files: Option<Worker<FileJob>>,
    browsers_read: Option<Instant>,
    rates_asked: Option<Instant>,
}

fn run(settings: PopSettings, sink: Sink, inbox: Inbox<Message>) {
    let poster = inbox.poster();
    let listener = inbox.poster();
    let apps = Apps::follow(move |apps| listener.post(Message::Apps(apps)));
    let files = (settings.files != PopFiles::Off).then(|| {
        let (mode, back) = (settings.files, inbox.poster());
        Worker::spawn("mochi-pop-files", move |jobs| search_files(jobs, mode, back))
    });
    let picks_path = store::state_dir().ok().map(|dir| dir.join("pop.txt"));
    let picks = match (&picks_path, settings.learn) {
        (Some(path), true) => std::fs::read_to_string(path).map(|text| Picks::parse(&text)).unwrap_or_default(),
        _ => Picks::default(),
    };
    let money = Money { on: settings.currency, home: locale::currency(), ..Money::default() };
    let mut state = State {
        settings,
        locale: locale::names(),
        sink,
        poster,
        apps,
        index: Index { money, ..Index::default() },
        picks,
        picks_path,
        icons: HashMap::new(),
        last: None,
        files,
        browsers_read: None,
        rates_asked: None,
    };
    state.refresh_windows();
    state.read_browsers();
    loop {
        match inbox.wait(None) {
            Wake::Stop => break,
            Wake::Timeout => {}
            Wake::Message(message) => state.handle(message),
        }
    }
    drop(state.files.take());
    for icon in state.icons.values().flatten() {
        icons::destroy(*icon);
    }
}

impl State {
    fn handle(&mut self, message: Message) {
        match message {
            Message::Command(ServiceCommand::PopQuery { seq, text }) => self.query(seq, text),
            Message::Command(ServiceCommand::PopOpened) => {
                self.refresh_windows();
                if self.browsers_read.is_some_and(|at| at.elapsed() >= BROWSERS_EVERY) {
                    self.read_browsers();
                }
            }
            Message::Command(ServiceCommand::PopPicked { query, key }) => {
                if self.settings.learn {
                    self.picks.record(&key, &query, locale::utc_now_seconds());
                    self.save_picks();
                }
            }
            Message::Command(ServiceCommand::PopForget(key)) => {
                if self.picks.forget(&key) {
                    self.save_picks();
                }
            }
            Message::Command(ServiceCommand::Refresh) => {
                self.apps.read_again();
                self.read_browsers();
            }
            Message::Command(_) => {}
            Message::Apps(apps) => {
                self.index.apps = apps;
                self.again();
            }
            Message::Library(library) => {
                self.index.library = library;
                self.again();
            }
            Message::Rates(answer) => {
                let read = |xml: String| currency::Rates::read(&xml).ok_or("the European Central Bank sent no rates");
                match answer.and_then(|xml| read(xml).map_err(String::from)) {
                    Ok(rates) => (self.index.money.rates, self.index.money.problem) = (Some(rates), None),
                    Err(problem) => {
                        eprintln!("mochi: pop: exchange rates: {problem}");
                        self.index.money.problem = Some(problem);
                    }
                }
                self.again();
            }
            Message::Files { seq, found } => {
                let Some(last) = self.last.as_mut().filter(|last| last.seq == seq) else { return };
                let picks = &self.picks;
                let candidates = std::mem::take(&mut last.candidates);
                last.candidates =
                    self.index.with_files(&last.text, candidates, &found, picks, locale::utc_now_seconds());
                last.searching = false;
                self.send();
            }
        }
    }

    fn clock_answer(&self, text: &str) -> Vec<Candidate> {
        let offset_of = |zone: &str, utc: i64| locale::zone_offset_minutes(zone, utc);
        let (now, utc) = (locale::now(), locale::utc_now_seconds());
        let clock = Clock { now, locale: &self.locale, utc, offset_of: &offset_of };
        self.index.search(text, &self.settings, &self.picks, &clock)
    }

    fn query(&mut self, seq: u64, text: String) {
        let candidates = self.clock_answer(&text);
        let query = pop::parse(&text);
        if matches!(query.scope, Scope::All | Scope::Calculator) && currency::question(query.text).is_some() {
            self.fetch_rates();
        }
        let wants_files = match query.scope {
            Scope::All => {
                query.text.chars().nth(1).is_some() && pop::keyword(&text).is_none_or(|(k, _)| !self.is_keyword(k))
            }
            Scope::Files => !query.text.is_empty(),
            _ => false,
        };
        let searching = match (&self.files, wants_files) {
            (Some(files), true) => {
                files.post(FileJob { seq, text: query.text.to_string() });
                true
            }
            _ => false,
        };
        self.last = Some(Last { seq, text, candidates, searching });
        self.send();
    }

    fn is_keyword(&self, word: &str) -> bool {
        self.settings.web.iter().any(|(k, _)| k == word) || self.settings.scripts.iter().any(|(k, _)| k == word)
    }

    /// Answers the last query again with what has just been read, keeping files already found.
    fn again(&mut self) {
        let Some(last) = &self.last else { return };
        let (text, seq, searching) = (last.text.clone(), last.seq, last.searching);
        let files: Vec<FoundFile> = last
            .candidates
            .iter()
            .filter_map(|c| {
                let (kind, path) = c.item.key.split_once(':')?;
                matches!(kind, "file" | "folder")
                    .then(|| FoundFile { path: path.to_string(), folder: kind == "folder" })
            })
            .collect();
        let mut candidates = self.clock_answer(&text);
        if !files.is_empty() {
            candidates = self.index.with_files(&text, candidates, &files, &self.picks, locale::utc_now_seconds());
        }
        self.last = Some(Last { seq, text, candidates, searching });
        self.send();
    }

    /// Sends the last results, with icons for those near the top.
    fn send(&mut self) {
        let Some(last) = &self.last else { return };
        let mut items = Vec::with_capacity(last.candidates.len());
        for (i, candidate) in last.candidates.iter().enumerate() {
            let mut item = candidate.item.clone();
            if i < ICONS
                && let Some(source) = &candidate.icon
                && let Some(icon) = icon(&mut self.icons, source)
            {
                item.icon = PopIcon::App(icon);
            }
            items.push(item);
        }
        if self.icons.len() > KEEP_ICONS {
            let shown: HashSet<String> =
                last.candidates.iter().filter_map(|c| c.icon.as_ref()).map(cache_key).collect();
            self.icons.retain(|key, icon| {
                let keep = shown.contains(key);
                if !keep && let Some(icon) = icon {
                    icons::destroy(*icon);
                }
                keep
            });
        }
        self.sink.send(Event::Pop(PopResults { seq: last.seq, items, searching: last.searching }));
    }

    /// The open windows, front to back, without Mochi's own, and the processes. Those that Mochi Tiles hides are open too.
    fn refresh_windows(&mut self) {
        self.index.processes = process::list();
        self.index.processes.sort_by_key(|p| p.name.to_lowercase());
        let programs: HashMap<u32, &str> = self.index.processes.iter().map(|p| (p.pid, p.name.as_str())).collect();
        self.index.windows = tasks::switch_windows(None)
            .into_iter()
            .map(|window| OpenWindow {
                id: window.id.raw(),
                program: programs.get(&toplevel::pid_of(window.id)).copied().unwrap_or_default().to_string(),
                title: window.title,
                workspace: window.workspace,
            })
            .collect();
    }

    /// Reads the browsers on a short-lived thread, when `[pop] browsers` is on.
    fn read_browsers(&mut self) {
        if !self.settings.browsers {
            return;
        }
        self.browsers_read = Some(Instant::now());
        let back = self.poster.clone();
        let _ = std::thread::Builder::new().name("mochi-pop-browsers".into()).spawn(move || {
            let (Some(local), Some(roaming)) = (std::env::var_os("LOCALAPPDATA"), std::env::var_os("APPDATA")) else {
                return;
            };
            let library = browsers::read(local.as_ref(), roaming.as_ref(), &registry::app_path, HISTORY_PER_PROFILE);
            back.post(Message::Library(library));
        });
    }

    /// Asks for the exchange rates on a short-lived thread, when `[pop] currency` is on and those here are not fresh.
    /// All of them are fetched at once, so the bank does not learn what was typed.
    fn fetch_rates(&mut self) {
        let money = &self.index.money;
        let every = if money.rates.is_some() && money.problem.is_none() { RATES_EVERY } else { RATES_RETRY };
        if !money.on || self.rates_asked.is_some_and(|at| at.elapsed() < every) {
            return;
        }
        self.rates_asked = Some(Instant::now());
        let back = self.poster.clone();
        let fetch = move || back.post(Message::Rates(http::get(RATES, RATES_WAIT)));
        let _ = std::thread::Builder::new().name("mochi-pop-rates".into()).spawn(fetch);
    }

    fn save_picks(&self) {
        let Some(path) = &self.picks_path else { return };
        if let Err(error) = store::write_atomically(path, self.picks.to_text().as_bytes()) {
            eprintln!("mochi: pop: cannot save {}: {error}", path.display());
        }
    }
}

fn cache_key(source: &IconSource) -> String {
    match source {
        IconSource::Target(target) => target.to_lowercase(),
        IconSource::Window(id) => format!("window {id}"),
    }
}

/// The icon for a result: an app's or file's from the cache or Explorer, a window's own (which its app owns).
fn icon(cache: &mut HashMap<String, Option<IconRef>>, source: &IconSource) -> Option<IconRef> {
    match source {
        IconSource::Window(id) => tasks::window_icon(WindowId::from_raw(*id)),
        IconSource::Target(target) => *cache.entry(cache_key(source)).or_insert_with(|| tasks::app_icon(target)),
    }
}

/// Whether a found file is no longer there: Windows' index can name files long after they are deleted. Shares are not
/// asked, as one that is offline takes seconds to say so.
fn is_gone(path: &str) -> bool {
    !path.starts_with(r"\\") && matches!(std::fs::exists(path), Ok(false))
}

/// The file search worker: waits for typing to settle, then asks Everything or Windows' index.
fn search_files(jobs: Inbox<FileJob>, mode: PopFiles, back: Poster<Message>) {
    loop {
        let mut job = match jobs.wait(None) {
            Wake::Message(job) => job,
            Wake::Stop => return,
            Wake::Timeout => continue,
        };
        loop {
            match jobs.wait(Some(SETTLE)) {
                Wake::Message(newer) => job = newer,
                Wake::Timeout => break,
                Wake::Stop => return,
            }
        }
        let everything = || files::search_everything(&job.text, FILES, EVERYTHING_WAIT);
        let indexed = || files::search_index(&job.text, FILES);
        let found = match mode {
            PopFiles::Auto if files::everything_running() => everything().or_else(|_| indexed()),
            PopFiles::Auto | PopFiles::Windows => indexed(),
            PopFiles::Everything => everything(),
            PopFiles::Off => continue,
        };
        let mut found = found.map_err(|error| eprintln!("mochi: pop: file search: {error}")).unwrap_or_default();
        found.retain(|file| !is_gone(&file.path));
        back.post(Message::Files { seq: job.seq, found });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    #[test]
    fn only_files_known_to_be_deleted_are_gone() {
        let here = std::env::current_exe().unwrap();
        assert!(!is_gone(here.to_str().unwrap()));
        assert!(is_gone(here.with_file_name("no such file").to_str().unwrap()));
        assert!(!is_gone(r"\\no-such-server\share\file.txt"));
    }

    #[test]
    fn answers_each_query_with_its_seq() {
        let (tx, rx) = mpsc::channel();
        let settings = PopSettings { files: PopFiles::Off, ..PopSettings::default() };
        let service = start(&settings, Sink::detached(tx));
        service.command(ServiceCommand::PopOpened);
        service.command(ServiceCommand::PopQuery { seq: 3, text: "= 6*7".into() });
        let results = loop {
            match rx.recv_timeout(Duration::from_secs(20)).expect("an answer") {
                Event::Pop(results) if results.seq == 3 => break results,
                Event::Pop(_) => {}
                other => panic!("unexpected {other:?}"),
            }
        };
        assert!(!results.searching, "files are off");
        assert_eq!(results.items[0].title, "= 42");
        drop(service);
    }
}
