//! The Pings service: Windows' notifications with a history of gone ones and the rules the user gave apps.
//!
//! Its thread runs a message loop around a hidden window in a single-threaded apartment, because Windows wants the
//! access request made from a UI thread; the answer, Windows' change note and commands all arrive as wakes, so the
//! loop never waits for the user. Windows' list is read when it reports a change, or every `POLL_MS` where that
//! report is not available. The listener is tried even without package identity, as some Windows builds share
//! notifications with unpackaged apps; where Windows refuses, a process without identity reports
//! `PingsAccess::NoIdentity` with the saved history and still keeps rules and the history. Rules live in
//! `pings.txt`; with `save` the history lives in `pings.bin`, the whole file encrypted for the user.

mod history;

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex};

use mochi_core::events::{Event, PingsAccess, PingsState, ServiceCommand};
use mochi_core::geometry::Rect;
use mochi_windows::notifications::{self, Listener};
use mochi_windows::window::{Window, WindowEvent, WindowKind, WindowSpec};
use mochi_windows::{clipboard, identity, locale};

use self::history::{History, Rules};
use crate::worker::Looper;
use crate::{Service, Sink, store};

const HISTORY_FILE: &str = "pings.bin";
const RULES_FILE: &str = "pings.txt";

/// The timer that reads Windows' list when Windows will not report changes.
const POLL: usize = 1;
const POLL_MS: u32 = 2000;
/// The timer that stops waiting for the answer to the access request; until it fires nothing is sent, so an
/// answer that comes at once does not flash a refusal first.
const ASKING: usize = 2;
const ASKING_MS: u32 = 1500;

pub(crate) struct Pings(Looper);

impl Service for Pings {
    fn command(&self, command: ServiceCommand) {
        self.0.command(command);
    }
}

pub(crate) fn start(keep: u16, save: bool, sink: Sink) -> Pings {
    spawn(store::state_dir().ok(), keep, save, sink)
}

/// `start` with the files in `folder`.
fn spawn(folder: Option<PathBuf>, keep: u16, save: bool, sink: Sink) -> Pings {
    Pings(Looper::spawn("mochi-pings", move |commands| {
        let keeper = Keeper::load(folder, keep, save, sink);
        let listener = Listener::new().ok();
        // The window's handler owns the service, so it goes (on this thread) with the window.
        let run = RefCell::new(Run::new(keeper, listener, commands));
        let flags = Due::default();
        let spec = WindowSpec { title: "Mochi pings service", kind: WindowKind::Hidden, rect: Rect::default() };
        let window = Window::create(&spec, move |window, event| {
            match event {
                WindowEvent::Wake => {}
                WindowEvent::Timer(POLL) => flags.poll.set(true),
                WindowEvent::Timer(ASKING) => {
                    window.kill_timer(ASKING);
                    flags.waited.set(true);
                }
                _ => return,
            }
            // A WinRT call from this apartment may pump messages and bring the loop back here while the service is
            // busy; the outer call then serves again, as everything to do is kept in flags and queues.
            let Ok(mut run) = run.try_borrow_mut() else {
                flags.again.set(true);
                return;
            };
            loop {
                flags.again.set(false);
                run.serve(window, &flags);
                if !flags.again.get() {
                    break;
                }
            }
        })
        .ok()?;
        // The service starts on its first wake, once the loop runs and commands can wake it: a command sent in
        // answer to the first state would otherwise wait for an unrelated wake.
        window.waker().wake();
        Some((window, ()))
    }))
}

/// What the window's handler noted for the service to do.
#[derive(Default)]
struct Due {
    poll: Cell<bool>,
    /// The access request went unanswered for `ASKING_MS`.
    waited: Cell<bool>,
    /// An event came while the service was busy.
    again: Cell<bool>,
}

/// The service on its thread: the keeper, Windows' listener and what other threads hand over.
struct Run {
    keeper: Keeper,
    /// None when Windows has no listener for this process.
    listener: Option<Listener>,
    /// This process has package identity, so a refusal is not for want of it.
    identity: bool,
    /// Windows' list has been read once, so a failed read is not for want of identity.
    read_once: bool,
    commands: Receiver<ServiceCommand>,
    /// The answer to the access request, from a Windows thread.
    answer: Arc<Mutex<Option<PingsAccess>>>,
    /// Set by Windows' change note.
    news: Arc<AtomicBool>,
    /// Windows' change note took, or polling started.
    following: bool,
    /// `start` has run.
    started: bool,
}

impl Run {
    fn new(keeper: Keeper, listener: Option<Listener>, commands: Receiver<ServiceCommand>) -> Self {
        Self {
            keeper,
            listener,
            identity: identity::has_identity(),
            read_once: false,
            commands,
            answer: Arc::default(),
            news: Arc::default(),
            following: false,
            started: false,
        }
    }

    /// Finds out whether Mochi may read notifications, reads them if so, and sends the first state.
    fn start(&mut self, window: Window) {
        match self.listener.as_ref().map(Listener::access) {
            None => self.refused(PingsAccess::Unavailable),
            Some(Some(PingsAccess::Allowed)) => self.allowed(window),
            Some(Some(access)) => self.refused(access),
            Some(None) => self.ask(window),
        }
        self.keeper.changed();
    }

    fn serve(&mut self, window: Window, due: &Due) {
        if !self.started {
            self.started = true;
            self.start(window);
        }
        let mut changed = false;
        let answer = self.answer.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(access) = answer {
            window.kill_timer(ASKING);
            self.keeper.asking = false;
            match access {
                PingsAccess::Allowed => self.allowed(window),
                access => self.refused(access),
            }
            changed = true;
        }
        if due.waited.take() && self.keeper.asking {
            // Still no answer: say no for now; a later answer is taken all the same.
            self.keeper.asking = false;
            self.refused(PingsAccess::Denied);
            changed = true;
        }
        while let Ok(command) = self.commands.try_recv() {
            changed |= self.obey(window, command);
        }
        if self.news.swap(false, Ordering::SeqCst) | due.poll.take() {
            changed |= self.read();
        }
        if changed {
            self.keeper.changed();
        }
    }

    /// Asks the user for access; the answer comes as a wake.
    fn ask(&mut self, window: Window) {
        let Some(listener) = &self.listener else { return };
        if self.keeper.asking {
            return;
        }
        let (answer, waker) = (self.answer.clone(), window.waker());
        let asked = listener.request_access(move |access| {
            *answer.lock().unwrap_or_else(|e| e.into_inner()) = Some(access);
            waker.wake();
        });
        if asked {
            self.keeper.asking = true;
            window.set_timer(ASKING, ASKING_MS);
        } else {
            self.refused(PingsAccess::Unavailable);
        }
    }

    /// Access is given: follow Windows' changes and read the list.
    fn allowed(&mut self, window: Window) {
        self.keeper.access = PingsAccess::Allowed;
        let Some(listener) = &mut self.listener else { return };
        if !self.following {
            let (news, waker) = (self.news.clone(), window.waker());
            let watched = listener.watch(move || {
                news.store(true, Ordering::SeqCst);
                waker.wake();
            });
            if !watched {
                window.set_timer(POLL, POLL_MS);
            }
            self.following = true;
        }
        self.read();
    }

    /// Access is refused or gone: nothing Mochi holds is known to be current any more. Without identity the
    /// refusal is put down to that, which Mochi's installer can mend.
    fn refused(&mut self, access: PingsAccess) {
        self.keeper.access = if self.identity { access } else { PingsAccess::NoIdentity };
        self.keeper.history.clear();
    }

    /// Takes in Windows' list; returns whether anything changed.
    fn read(&mut self) -> bool {
        let Some(listener) = &self.listener else { return false };
        if self.keeper.access != PingsAccess::Allowed {
            return false;
        }
        match listener.toasts() {
            Ok(toasts) => {
                self.read_once = true;
                self.keeper.history.merge(toasts, locale::now())
            }
            // Access may have been taken away in Settings, or a process without identity may never have had it;
            // anything else is tried again with the next change.
            Err(_) => match listener.access() {
                Some(PingsAccess::Allowed) if self.identity || self.read_once => false,
                access => {
                    self.refused(access.unwrap_or(PingsAccess::Denied));
                    true
                }
            },
        }
    }

    /// Carries out a command; returns whether the state changed.
    fn obey(&mut self, window: Window, command: ServiceCommand) -> bool {
        let history = &mut self.keeper.history;
        match command {
            ServiceCommand::PingDismiss(id) => {
                let Some(windows_id) = history.dismiss(id) else { return false };
                // A notification Windows kept is current again after a fresh read.
                if self.listener.as_ref().is_some_and(|listener| listener.remove(windows_id).is_err()) {
                    self.read();
                }
                true
            }
            ServiceCommand::PingClear => {
                if !history.clear() {
                    return false;
                }
                if self.listener.as_ref().is_some_and(|listener| listener.clear().is_err()) {
                    self.read();
                }
                true
            }
            ServiceCommand::PingForget(id) => {
                let Some(item) = history.forget(id) else { return false };
                if item.ping.current
                    && let Some(listener) = &self.listener
                {
                    let _ = listener.remove(item.windows_id);
                }
                true
            }
            ServiceCommand::PingForgetHistory => history.forget_history(),
            ServiceCommand::PingRule(app, rule) => {
                let rules = &mut self.keeper.rules;
                let name = history.app_name(&app).or(rules.name(&app)).unwrap_or(&app).to_string();
                rules.set(&app, &name, rule)
            }
            ServiceCommand::Refresh => {
                self.keeper.sent = None;
                match self.listener.as_ref().map(Listener::access) {
                    Some(Some(PingsAccess::Allowed)) => self.allowed(window),
                    Some(Some(access)) => self.refused(access),
                    Some(None) => self.ask(window),
                    None => {}
                }
                true
            }
            // Other services' commands never come here.
            _ => false,
        }
    }
}

/// The history, the rules and where they go: the interface thread and the files.
struct Keeper {
    history: History,
    rules: Rules,
    access: PingsAccess,
    /// Waiting for the answer to the access request; nothing is sent meanwhile.
    asking: bool,
    sink: Sink,
    save: bool,
    folder: Option<PathBuf>,
    /// What `pings.bin` holds now (before encryption), to write only when that changes.
    written: Option<Vec<u8>>,
    /// What `pings.txt` holds now.
    rules_written: Option<String>,
    /// The last state sent, without `busy`.
    sent: Option<PingsState>,
}

impl Keeper {
    fn load(folder: Option<PathBuf>, keep: u16, save: bool, sink: Sink) -> Self {
        // Missing files count as empty, so nothing is written until there is something to keep.
        let rules_written = match folder.as_ref().map(|dir| std::fs::read_to_string(dir.join(RULES_FILE))) {
            Some(Ok(text)) => Some(text),
            Some(Err(error)) if error.kind() != std::io::ErrorKind::NotFound => None,
            _ => Some(String::new()),
        };
        let rules = Rules::parse(rules_written.as_deref().unwrap_or_default());
        let history_file = folder.as_ref().map(|dir| dir.join(HISTORY_FILE));
        let written = match (&history_file, save) {
            // A damaged or foreign file (another user's, another machine's) starts an empty history and is replaced.
            (Some(path), true) => match std::fs::read(path) {
                Ok(sealed) => clipboard::unprotect(&sealed).ok(),
                Err(_) => Some(history::encode(&[])),
            },
            // Without `save` nothing outlives the run: an earlier run's history goes.
            (Some(path), false) => {
                let _ = std::fs::remove_file(path);
                None
            }
            (None, _) => None,
        };
        let saved = written.as_deref().and_then(history::decode).unwrap_or_default();
        Self {
            history: History::restore(usize::from(keep), saved),
            rules,
            access: PingsAccess::Allowed,
            asking: false,
            sink,
            save,
            folder,
            written,
            rules_written,
            sent: None,
        }
    }

    /// Tells the Bits if the state differs from the last one sent, and writes the files if what they should hold
    /// changed. A failed write is tried again with the next change; the state in memory is still right.
    fn changed(&mut self) {
        if !self.asking {
            let state = PingsState {
                access: self.access,
                pings: self.history.pings(),
                rules: self.rules.list().to_vec(),
                busy: false,
            };
            if self.sent.as_ref() != Some(&state) {
                self.sink.send(Event::Pings(PingsState { busy: notifications::busy(), ..state.clone() }));
                self.sent = Some(state);
            }
        }
        let Some(folder) = &self.folder else { return };
        if self.save {
            let bytes = self.history.saved();
            if self.written.as_ref() != Some(&bytes)
                && let Ok(sealed) = clipboard::protect(&bytes)
                && store::write_atomically(&folder.join(HISTORY_FILE), &sealed).is_ok()
            {
                self.written = Some(bytes);
            }
        }
        let text = self.rules.text();
        if self.rules_written.as_ref() != Some(&text)
            && store::write_atomically(&folder.join(RULES_FILE), text.as_bytes()).is_ok()
        {
            self.rules_written = Some(text);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mochi_core::events::{Ping, PingRule};
    use mochi_core::time::LocalTime;
    use mochi_windows::notifications::Toast;
    use std::sync::mpsc::{self, Receiver};
    use std::time::Duration;

    /// An empty folder of its own for each test.
    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("mochi-pings-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn toast(id: u32, title: &str) -> Toast {
        Toast {
            id,
            app: "Contoso.Mail_abc!App".into(),
            app_name: "Mail".into(),
            title: title.into(),
            body: "Your code is 123456".into(),
            created: 1_797_670_800 + i64::from(id),
        }
    }

    fn keeper(dir: &std::path::Path, keep: u16, save: bool) -> (Keeper, Receiver<Event>) {
        let (tx, rx) = mpsc::channel();
        (Keeper::load(Some(dir.to_path_buf()), keep, save, Sink::detached(tx)), rx)
    }

    fn pings(rx: &Receiver<Event>) -> PingsState {
        match rx.recv_timeout(Duration::from_secs(10)).expect("an event") {
            Event::Pings(state) => state,
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn files_round_trip() {
        let dir = folder("files");
        let (mut keeper, rx) = keeper(&dir, 10, true);
        keeper.changed();
        assert!(pings(&rx).pings.is_empty());
        // Nothing to keep yet: no files.
        assert!(!dir.join(HISTORY_FILE).exists() && !dir.join(RULES_FILE).exists());

        let now = LocalTime::from_epoch_seconds(0);
        keeper.history.merge(vec![toast(1, "Sign in"), toast(2, "Hello")], now);
        keeper.rules.set("Contoso.Mail_abc!App", "Mail", PingRule::Quiet);
        keeper.changed();
        let sent = pings(&rx);
        assert_eq!(
            sent.pings.iter().map(|p| (p.title.as_str(), p.current)).collect::<Vec<_>>(),
            [("Hello", true), ("Sign in", true)]
        );
        assert_eq!(sent.rules, [("Contoso.Mail_abc!App".to_string(), "Mail".to_string(), PingRule::Quiet)]);
        // The same state is not sent twice.
        keeper.changed();
        assert!(rx.try_recv().is_err());

        // Encrypted for the user, not readable as is.
        let sealed = std::fs::read(dir.join(HISTORY_FILE)).unwrap();
        assert!(!sealed.windows(5).any(|w| w == b"Hello"));
        assert_eq!(std::fs::read_to_string(dir.join(RULES_FILE)).unwrap(), "quiet\tContoso.Mail_abc!App\tMail\n");

        // The next run has the history, none of it current, and the rules.
        let (mut again, rx) = self::keeper(&dir, 10, true);
        again.changed();
        let restored = pings(&rx);
        let expected: Vec<Ping> =
            sent.pings.into_iter().zip(1..).map(|(p, id)| Ping { id, current: false, ..p }).collect();
        assert_eq!((restored.pings, restored.rules), (expected, sent.rules.clone()));

        // Without `save` the history file goes, and the rules stay.
        let (mut unsaved, rx) = self::keeper(&dir, 10, false);
        assert!(!dir.join(HISTORY_FILE).exists());
        unsaved.history.merge(vec![toast(3, "New")], now);
        unsaved.changed();
        assert_eq!((pings(&rx).rules, dir.join(HISTORY_FILE).exists()), (sent.rules, false));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn damaged_history_starts_empty_and_is_replaced() {
        let dir = folder("damaged");
        std::fs::write(dir.join(HISTORY_FILE), b"not encrypted").unwrap();
        let (mut keeper, rx) = keeper(&dir, 10, true);
        keeper.changed();
        assert!(pings(&rx).pings.is_empty());
        let restored = clipboard::unprotect(&std::fs::read(dir.join(HISTORY_FILE)).unwrap()).unwrap();
        assert_eq!(history::decode(&restored), Some(Vec::new()));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// The next state that passes `check`; a poll may send others before it when this PC's notifications change.
    fn until(rx: &Receiver<Event>, check: impl Fn(&PingsState) -> bool) -> PingsState {
        loop {
            let state = pings(rx);
            if check(&state) {
                return state;
            }
        }
    }

    /// This test process has no package identity, as a build that is not installed: depending on the Windows build
    /// it may read notifications or not, but it reports at once either way, and keeps rules and the history.
    /// Never dismisses or clears: those would touch this PC's notifications.
    #[test]
    fn without_identity_reports_promptly_and_keeps_rules() {
        assert!(!identity::has_identity());
        let dir = folder("service");
        let (tx, rx) = mpsc::channel();
        {
            let (mut seed, _) = keeper(&dir, 10, true);
            seed.history.merge(vec![toast(1, "Old")], LocalTime::from_epoch_seconds(0));
            seed.changed();
        }
        let started = std::time::Instant::now();
        let service = spawn(Some(dir.clone()), 10, true, Sink::detached(tx));
        let state = pings(&rx);
        assert!(started.elapsed() < Duration::from_secs(3), "took {:?}", started.elapsed());
        let access = state.access;
        assert!(matches!(access, PingsAccess::Allowed | PingsAccess::NoIdentity), "{access:?}");
        let old = |state: &PingsState| state.pings.iter().find(|p| p.title == "Old").map(|p| (p.id, p.current));
        let (id, current) = old(&state).expect("the saved ping");
        assert!(!current);
        if access == PingsAccess::NoIdentity {
            assert_eq!(state.pings.len(), 1);
        }

        service.command(ServiceCommand::PingRule("Contoso.Mail_abc!App".into(), PingRule::Hide));
        let rule = [("Contoso.Mail_abc!App".to_string(), "Mail".to_string(), PingRule::Hide)];
        until(&rx, |state| state.rules == rule);
        service.command(ServiceCommand::PingForget(id));
        until(&rx, |state| old(state).is_none());
        service.command(ServiceCommand::Refresh);
        assert_eq!(pings(&rx).access, access);
        drop(service);
        assert_eq!(std::fs::read_to_string(dir.join(RULES_FILE)).unwrap(), "hide\tContoso.Mail_abc!App\tMail\n");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
