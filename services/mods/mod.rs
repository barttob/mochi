//! The Mods service: runs a Mod's program inside its fence while its Bit is on screen, takes in the looks it sends, and
//! stops it when it hangs, breaks a limit or loses the user's permission (docs/mods.md, decision 0038).
//!
//! A Mod may take two seconds to save and end, which the interface thread must not wait for, so like the camera's this
//! service is not joined: dropping it tells the Mod to stop, and `settle` gives all of them that time when Mochi quits.
//! The same Bit's next Mod starts only after the last one has gone, so two never write to one data folder for a Bit.

mod files;
mod talk;

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use mochi_core::events::{Event, ServiceCommand};
use mochi_core::mods::{self, Controls, Input, Looks, Manifest, Said, State, Status, Terms};
use mochi_core::poke::{Answer, Reply, Request};
use mochi_windows::fence::{self, Fenced, Helper, Launch};
use mochi_windows::filewatch::FileWatch;
use mochi_windows::locale;

use crate::worker::{Inbox, Wake, Worker};
use crate::{Service, Sink};
use files::Log;
pub use files::{Found, Report, allow, find, folder, log_file, refuse, remove_containers, reports, reports_folder};
use talk::Outbox;

/// A Mod that breaks this many times within `MEMORY_OF_FAILURES` stays off; before that it starts again after these.
const PAUSES: [Duration; 3] = [Duration::from_secs(1), Duration::from_secs(10), Duration::from_secs(60)];
const MEMORY_OF_FAILURES: Duration = Duration::from_secs(600);
/// Looks shown a second, at most.
const SHOW_EVERY: Duration = Duration::from_millis(100);
const PEEKS: (usize, Duration) = (6, Duration::from_secs(60));
const RUNS: (usize, Duration) = (10, Duration::from_secs(1));
/// How long the shell may take to answer a command a Mod ran.
const ANSWER: Duration = Duration::from_secs(10);
/// A limit noticed this late says that the PC slept, not that the Mod did.
const SLEPT: Duration = Duration::from_secs(2);

/// How long a Mod gets; shorter in tests.
#[derive(Clone, Copy)]
struct Limits {
    ready: Duration,
    ping_every: Duration,
    pong: Duration,
    stop: Duration,
    pauses: [Duration; 3],
}

const LIMITS: Limits = Limits {
    ready: Duration::from_secs(10),
    ping_every: Duration::from_secs(60),
    pong: Duration::from_secs(5),
    stop: Duration::from_secs(2),
    pauses: PAUSES,
};

/// Where things are and how to start a Mod.
#[derive(Clone)]
struct Setup {
    /// Holds a folder for each Mod.
    mods: PathBuf,
    /// Mochi's own state folder.
    state: PathBuf,
    helper: Helper,
    limits: Limits,
}

/// What wakes a Mod's thread. Notes about a program that has been replaced carry an older run number.
enum Note {
    Input(Input),
    Line(u32, Result<String, &'static str>),
    /// Its standard output has closed.
    Closed(u32),
    /// Something changed in the Mods folder, or what the user agreed to.
    Files,
}

pub(crate) struct Mod(Option<Worker<Note>>);

impl Service for Mod {
    fn command(&self, command: ServiceCommand) {
        let input = match command {
            ServiceCommand::Mod(input) => input,
            ServiceCommand::Refresh => Input::Command("refresh".into(), None),
            _ => return,
        };
        if let Some(worker) = &self.0 {
            worker.post(Note::Input(input));
        }
    }
}

impl Drop for Mod {
    fn drop(&mut self) {
        if let Some(worker) = self.0.take() {
            worker.leave();
        }
    }
}

/// `options` is the Bit's options as JSON.
pub(crate) fn start(bit: String, name: String, options: String, sink: Sink) -> Mod {
    let setup = files::mods_dir().and_then(|mods| {
        let state = crate::store::state_dir()?;
        let helper = Helper { exe: std::env::current_exe()?, args: vec!["mod-host".into()] };
        Ok(Setup { mods, state, helper, limits: LIMITS })
    });
    match setup {
        Ok(setup) => start_with(setup, bit, name, options, sink),
        Err(error) => {
            let status = Status::Missing(format!("Mochi's folders cannot be reached: {error}"));
            sink.send(Event::Mod(State { bit, title: name, status, looks: Arc::default(), controls: Arc::default() }));
            Mod(None)
        }
    }
}

fn start_with(setup: Setup, bit: String, name: String, options: String, sink: Sink) -> Mod {
    let place = Turn::queue(&bit);
    Mod(Some(Worker::spawn("mochi-mod", move |inbox| {
        let _turn = place.wait();
        let state = State {
            bit,
            title: name.clone(),
            status: Status::Starting,
            looks: Arc::default(),
            controls: Arc::default(),
        };
        let log = Log::open(&setup.state, &state.bit);
        Keeper { setup, name, options, sink, inbox, log, state, open: false, run: 0, broke: VecDeque::new() }.keep();
    })))
}

/// How many of each Bit's Mods are running or wait for the one before to end, oldest first.
static TURNS: (Mutex<Option<Turns>>, Condvar) = (Mutex::new(None), Condvar::new());

#[derive(Default)]
struct Turns {
    next: u64,
    queues: HashMap<String, VecDeque<u64>>,
}

/// A place in the queue of one Bit's Mods; gives it up when dropped.
struct Turn {
    bit: String,
    number: u64,
}

impl Turn {
    fn queue(bit: &str) -> Self {
        let mut turns = TURNS.0.lock().unwrap_or_else(|e| e.into_inner());
        let turns = turns.get_or_insert_default();
        turns.next += 1;
        turns.queues.entry(bit.to_string()).or_default().push_back(turns.next);
        Self { bit: bit.to_string(), number: turns.next }
    }

    /// Waits until every earlier Mod of this Bit has ended.
    fn wait(self) -> Self {
        let mut turns = TURNS.0.lock().unwrap_or_else(|e| e.into_inner());
        while turns.as_ref().and_then(|t| t.queues.get(&self.bit)?.front()) != Some(&self.number) {
            turns = TURNS.1.wait(turns).unwrap_or_else(|e| e.into_inner());
        }
        drop(turns);
        self
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        let mut turns = TURNS.0.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(turns) = turns.as_mut()
            && let Some(queue) = turns.queues.get_mut(&self.bit)
        {
            queue.retain(|number| *number != self.number);
            if queue.is_empty() {
                turns.queues.remove(&self.bit);
            }
        }
        TURNS.1.notify_all();
    }
}

/// Waits until every Mod told to stop has ended; they get their two seconds, and Windows ends any left with Mochi.
pub fn settle() {
    let deadline = Instant::now() + LIMITS.stop + Duration::from_millis(500);
    let mut turns = TURNS.0.lock().unwrap_or_else(|e| e.into_inner());
    while turns.as_ref().is_some_and(|t| !t.queues.is_empty()) {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return;
        }
        turns = TURNS.1.wait_timeout(turns, left).unwrap_or_else(|e| e.into_inner()).0;
    }
}

/// Why a Mod's program is no longer running.
enum End {
    /// Nothing needs it any more.
    Stop,
    /// Look at its files and the user's permission again, or the user asked for a new start.
    Again { by_user: bool },
    /// It hung, broke a limit or ended by itself; why.
    Broke(String),
}

/// One Mod's thread.
struct Keeper {
    setup: Setup,
    name: String,
    options: String,
    sink: Sink,
    inbox: Inbox<Note>,
    log: Arc<Mutex<Log>>,
    state: State,
    /// The Bit's open look is showing.
    open: bool,
    run: u32,
    /// When it broke lately.
    broke: VecDeque<Instant>,
}

/// The Mod's program and what goes with it.
struct Program {
    fenced: Fenced,
    outbox: Outbox,
    tokens: Receiver<()>,
    terms: Terms,
    looks: Looks,
    controls: Controls,
    ready: bool,
    /// Ends the wait for `ready`, or for the answer to the last ping.
    patience: Option<Instant>,
    ping: u64,
    next_ping: Instant,
    /// Shows the newest look then.
    show_at: Option<Instant>,
    shown: Instant,
    peeks: VecDeque<Instant>,
    runs: VecDeque<Instant>,
    /// Commands the shell has not answered yet: under which request, until when.
    answers: Vec<(Option<String>, Receiver<Reply>, Instant)>,
    /// Mochi empties this field after Enter, which the Mod already knows.
    emptied: Option<String>,
}

impl Keeper {
    fn keep(mut self) {
        let poster = self.inbox.poster();
        // Reading a small file again after any change is cheap, and says for certain whether it matters.
        let watch = |path: &Path, folder: bool| {
            let poster = poster.clone();
            let changed = move || poster.post(Note::Files);
            let watch = if folder { FileWatch::folder(path, changed) } else { FileWatch::start(path, changed) };
            watch.inspect_err(|error| eprintln!("mochi: cannot watch {}: {error}", path.display())).ok()
        };
        let _watches = (watch(&self.setup.mods, true), watch(&files::approvals(&self.setup.state), false));
        // It may have been told to stop while the one before it ended.
        while let Some(wake) = self.inbox.try_next() {
            match wake {
                Wake::Stop => return,
                Wake::Message(Note::Input(Input::Opened(open))) => self.open = open,
                _ => {}
            }
        }
        loop {
            let go_on = match self.allowed() {
                Ok(manifest) => {
                    let terms = manifest.terms.clone();
                    match self.serve(manifest) {
                        End::Stop => false,
                        End::Again { by_user } => {
                            if by_user {
                                self.broke.clear();
                            }
                            true
                        }
                        End::Broke(why) => self.pause(why, &terms),
                    }
                }
                Err(status) => {
                    self.show(status.clone());
                    self.wait_for_change(Err(&status), None)
                }
            };
            if !go_on {
                break;
            }
        }
        files::forget_report(&self.setup.state, &self.state.bit);
    }

    /// The Mod's manifest when the user allows what it asks for.
    fn allowed(&mut self) -> Result<Manifest, Status> {
        let manifest = files::manifest(&self.setup.mods, &self.name).map_err(Status::Missing)?;
        self.state.title = manifest.title.clone();
        let agreed = files::read_approvals(&self.setup.state).allows(&self.name, &manifest.terms);
        if agreed { Ok(manifest) } else { Err(Status::Waiting) }
    }

    /// Shows a Mod that is not running.
    fn show(&mut self, status: Status) {
        self.state.looks = Arc::default();
        self.state.controls = Arc::default();
        self.report(status, None);
        self.publish();
    }

    fn publish(&self) {
        self.sink.send(Event::Mod(self.state.clone()));
    }

    /// Notes how it is doing for Tune.
    fn report(&mut self, status: Status, pid: Option<u32>) {
        let (word, why) = status.parts();
        files::write_report(&self.setup.state, &self.state.bit, &self.name, word, why, pid);
        self.state.status = status;
    }

    fn note(&self, text: &str) {
        self.log.lock().unwrap_or_else(|e| e.into_inner()).note(text);
    }

    /// Waits until the files change or the user starts it, or until `deadline`; false when nothing needs it any more.
    /// `before` is what was last decided: the terms it may run under, or why it may not. Reading that here instead
    /// would miss an answer given since, whose note would then seem to change nothing.
    fn wait_for_change(&mut self, before: Result<&Terms, &Status>, deadline: Option<Instant>) -> bool {
        loop {
            let wake = match deadline {
                Some(deadline) => self.inbox.wait_until(deadline),
                None => self.inbox.wait(None),
            };
            match wake {
                Wake::Stop => return false,
                Wake::Timeout => return true,
                Wake::Message(Note::Input(Input::Opened(open))) => self.open = open,
                Wake::Message(Note::Input(Input::Start)) => {
                    self.broke.clear();
                    return true;
                }
                Wake::Message(Note::Files) => {
                    if self.allowed().as_ref().map(|manifest| &manifest.terms) != before {
                        self.broke.clear();
                        return true;
                    }
                }
                Wake::Message(_) => {}
            }
        }
    }

    /// The Mod broke while it ran under `terms`: waits before the next start, or for the user when it broke too often.
    fn pause(&mut self, why: String, terms: &Terms) -> bool {
        self.note(&format!("stopped: {why}"));
        eprintln!("mochi: the Mod {} ({}) stopped: {why}", self.name, self.state.bit);
        let now = Instant::now();
        self.broke.push_back(now);
        self.broke.retain(|at| now.duration_since(*at) < MEMORY_OF_FAILURES);
        match self.setup.limits.pauses.get(self.broke.len() - 1).copied() {
            Some(pause) => {
                self.show(Status::Again(why));
                self.wait_for_change(Ok(terms), Some(now + pause))
            }
            None => {
                self.note("it stays off until you start it again");
                self.show(Status::Off(why));
                self.wait_for_change(Ok(terms), None)
            }
        }
    }

    /// Runs the program until it has to end.
    fn serve(&mut self, manifest: Manifest) -> End {
        self.show(Status::Starting);
        let mut program = match self.launch(manifest) {
            Ok(program) => program,
            Err(why) => return End::Broke(format!("it could not be started: {why}")),
        };
        let end = self.talk(&mut program);
        if matches!(end, End::Broke(_)) {
            program.fenced.end();
            return end;
        }
        // Whatever it still writes is read and dropped, so that it can get to its end.
        let Program { fenced, outbox, tokens, .. } = program;
        drop(tokens);
        outbox.finish(mods::stop());
        if fenced.ended(self.setup.limits.stop).is_none() {
            self.note("ended for it: it had not ended two seconds after stop");
            fenced.end();
        }
        // The next one can start only when this one's files are free.
        fenced.ended(Duration::from_secs(5));
        end
    }

    fn launch(&mut self, manifest: Manifest) -> Result<Program, String> {
        let folder = self.setup.mods.join(&self.name);
        let program_files = std::env::var_os("ProgramFiles").map(PathBuf::from).unwrap_or_default();
        let path = manifest.terms.program(&folder, &program_files);
        if !path.is_file() {
            return Err(format!("there is no {}", path.display()));
        }
        let terms = manifest.terms;
        let mut fenced = fence::start(
            &Launch {
                name: &files::container(&self.name),
                title: &manifest.title,
                folder: &folder,
                program: &path,
                args: &terms.args,
                memory_mb: terms.memory,
                internet: terms.permissions.internet,
            },
            &self.setup.helper,
        )
        .map_err(|error| error.message())?;
        self.run += 1;
        self.note(&format!("started as process {}", fenced.pid));
        let pipes = (fenced.stdin.take(), fenced.stdout.take(), fenced.stderr.take());
        let (Some(stdin), Some(stdout), Some(stderr)) = pipes else { unreachable!("a new program has its pipes") };
        let outbox = Outbox::start(stdin);
        let tokens = talk::read_lines(stdout, self.run, self.inbox.poster());
        talk::keep_notes(stderr, self.log.clone());
        outbox.send(mods::hello(&mods::Hello {
            mochi: env!("CARGO_PKG_VERSION"),
            bit: &self.state.bit,
            locale: &locale::tag(),
            data: &fenced.data.to_string_lossy(),
            options: &self.options,
        }));
        self.report(Status::Starting, Some(fenced.pid));
        let now = Instant::now();
        Ok(Program {
            fenced,
            outbox,
            tokens,
            terms,
            looks: Looks::default(),
            controls: Controls::default(),
            ready: false,
            patience: Some(now + self.setup.limits.ready),
            ping: 0,
            next_ping: now + self.setup.limits.ping_every,
            show_at: None,
            shown: now,
            peeks: VecDeque::new(),
            runs: VecDeque::new(),
            answers: Vec::new(),
            emptied: None,
        })
    }

    fn talk(&mut self, program: &mut Program) -> End {
        loop {
            let mut deadline = program.next_ping;
            for at in [program.patience, program.show_at].into_iter().flatten() {
                deadline = deadline.min(at);
            }
            if !program.answers.is_empty() {
                deadline = deadline.min(Instant::now() + Duration::from_millis(20));
            }
            let end = match self.inbox.wait_until(deadline) {
                Wake::Stop => Some(End::Stop),
                Wake::Timeout => None,
                Wake::Message(Note::Input(Input::Start)) => Some(End::Again { by_user: true }),
                Wake::Message(Note::Input(input)) => {
                    self.did(program, input);
                    None
                }
                Wake::Message(Note::Files) => {
                    let still = files::terms(&self.setup.mods, &self.setup.state, &self.name);
                    (still.as_ref() != Some(&program.terms)).then_some(End::Again { by_user: false })
                }
                Wake::Message(Note::Line(run, line)) if run == self.run => {
                    // Lets the reader go on; it stops after 64 lines nobody has dealt with.
                    let _ = program.tokens.recv();
                    match line {
                        Ok(line) => self.said(program, &line).err().map(End::Broke),
                        Err(why) => Some(End::Broke(why.into())),
                    }
                }
                Wake::Message(Note::Closed(run)) if run == self.run => Some(End::Broke(why_it_ended(program))),
                Wake::Message(Note::Line(..) | Note::Closed(_)) => None,
            };
            if let Some(end) = end.or_else(|| self.time(program)) {
                return end;
            }
        }
    }

    /// Does what is due now.
    fn time(&mut self, program: &mut Program) -> Option<End> {
        let limits = self.setup.limits;
        let now = Instant::now();
        if program.outbox.full() {
            return Some(End::Broke("it does not read what Mochi sends".into()));
        }
        if let Some(at) = program.patience.filter(|at| now >= *at) {
            let limit = if program.ready { limits.pong } else { limits.ready };
            if now.duration_since(at) < SLEPT {
                return Some(End::Broke(match program.ready {
                    true => format!("it did not answer for {} seconds", limit.as_secs().max(1)),
                    false => format!("it did not get ready within {} seconds", limit.as_secs().max(1)),
                }));
            }
            program.patience = Some(now + limit);
        }
        if now >= program.next_ping {
            self.ping(program);
        }
        if program.show_at.is_some_and(|at| now >= at) {
            program.show_at = None;
            program.shown = now;
            self.state.looks = Arc::new(program.looks.clone());
            self.state.controls = Arc::new(program.controls.shown.clone());
            self.publish();
        }
        let mut answered = Vec::new();
        program.answers.retain(|(request, reply, until)| {
            let error = match reply.try_recv() {
                Ok(Ok(_)) => None,
                Ok(Err(error)) => Some(error),
                Err(std::sync::mpsc::TryRecvError::Empty) if now < *until => return true,
                Err(_) => Some("Mochi did not answer".into()),
            };
            answered.push((request.clone(), error));
            false
        });
        for (request, error) in answered {
            if let Some(error) = &error {
                self.note(&format!("a command failed: {error}"));
            }
            if let Some(request) = request {
                program.outbox.send(mods::result(&request, error.as_deref()));
            }
        }
        None
    }

    fn ping(&self, program: &mut Program) {
        let now = Instant::now();
        program.next_ping = now + self.setup.limits.ping_every;
        if program.ready && program.patience.is_none() {
            program.ping += 1;
            program.patience = Some(now + self.setup.limits.pong);
            program.outbox.send(mods::ping(program.ping));
        }
    }

    /// Shows the program's looks soon: at once, unless something was shown a moment ago.
    fn soon(program: &mut Program) {
        program.show_at.get_or_insert(program.shown + SHOW_EVERY);
    }

    /// Passes on what the user did.
    fn did(&mut self, program: &mut Program, input: Input) {
        if let Input::Opened(open) = input {
            self.open = open;
        }
        if !program.ready {
            return;
        }
        let emptied = program.emptied.take();
        let line = match input {
            Input::Press(id) => mods::press(&id),
            Input::Set(id, text) => {
                let Some(value) = program.controls.set(&id, &text) else { return };
                // Bits made later, for another screen, start from this.
                Self::soon(program);
                if text.is_empty() && emptied.as_ref() == Some(&id) {
                    return;
                }
                let line = mods::set(&id, &value);
                program.outbox.set(id, line);
                self.ping(program);
                return;
            }
            Input::Submit(id, text) => {
                let line = mods::submit(&id, &text);
                program.emptied = Some(id);
                line
            }
            Input::Click(button) => mods::click(button),
            Input::Wheel(steps) => mods::wheel(steps),
            Input::Command(name, argument) => mods::command(&name, argument.as_deref()),
            Input::Opened(open) => mods::opened(open),
            Input::Start => return,
        };
        program.outbox.send(line);
        self.ping(program);
    }

    /// Takes in a line from the program; an error ends it.
    fn said(&mut self, program: &mut Program, line: &str) -> Result<(), String> {
        if line.trim().is_empty() {
            return Ok(());
        }
        let refused = match mods::parse(line, &program.terms.permissions) {
            Ok(Said::Ready) if !program.ready => {
                program.ready = true;
                program.patience = None;
                self.report(Status::Running, Some(program.fenced.pid));
                self.publish();
                if self.open {
                    program.outbox.send(mods::opened(true));
                }
                return Ok(());
            }
            Err(error) if !program.ready && error.starts_with("ready") => return Err(error),
            Err(error) => error,
            Ok(Said::Ready) => "ready comes once".into(),
            Ok(_) if !program.ready => "ready comes first".into(),
            Ok(Said::Pong(n)) => {
                if n == program.ping {
                    program.patience = None;
                }
                return Ok(());
            }
            Ok(Said::Look(change)) => {
                program.looks.apply(*change);
                program.controls.look(program.looks.open.as_ref());
                Self::soon(program);
                return Ok(());
            }
            Ok(Said::Peek(peek)) => {
                if within(&mut program.peeks, PEEKS) {
                    self.sink.send(Event::ModPeek { bit: self.state.bit.clone(), peek });
                    return Ok(());
                }
                format!("at most {} peeks a minute", PEEKS.0)
            }
            Ok(Said::Run(invocation, request)) => {
                if within(&mut program.runs, RUNS) {
                    let (answer, reply) = Answer::channel();
                    self.sink.send(Event::Poke(Request::Run(invocation), answer));
                    program.answers.push((request, reply, Instant::now() + ANSWER));
                    return Ok(());
                }
                format!("at most {} commands a second", RUNS.0)
            }
        };
        self.note(&format!("not used: {refused}"));
        program.outbox.send(mods::error(&refused));
        Ok(())
    }
}

/// Whether one more fits into `count` in every `span`, counting it if so.
fn within(times: &mut VecDeque<Instant>, (count, span): (usize, Duration)) -> bool {
    let now = Instant::now();
    times.retain(|at| now.duration_since(*at) < span);
    let fits = times.len() < count;
    if fits {
        times.push_back(now);
    }
    fits
}

fn why_it_ended(program: &Program) -> String {
    let code = program.fenced.ended(Duration::from_secs(1));
    if program.fenced.wanted_more_memory() {
        return format!("it needed more than its {} MB of memory", program.terms.memory);
    }
    match code {
        None => "it closed its standard output".into(),
        Some(code) if code < 0x1_0000 => format!("it ended by itself, with code {code}"),
        Some(code) => format!("it crashed, with code {code:#X}"),
    }
}

#[cfg(test)]
mod tests;
