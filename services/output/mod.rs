//! The Output service: a Custom Bit's text from a command, a file or a web address, now and every `every_ms`.
//!
//! Commands run with `cmd /d /c` without a window, for at most 30 seconds; web requests wait at most 15 seconds.
//! Either is abandoned at once when the service stops. Between runs the thread sleeps until the next run is due
//! or `ServiceCommand::Refresh` arrives; with `every_ms` 0 it only runs on Refresh. A web request that failed, such as
//! one made before the network was up, is made again sooner: after 1, 2, 4 … minutes, but never less often than usual.

use std::io::Read;
use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use mochi_core::events::{Event, ServiceCommand, Source};
use mochi_windows::http::Fetch;

use crate::worker::{Inbox, Wake, Worker};
use crate::{Service, Sink};

const COMMAND_TIMEOUT: Duration = Duration::from_secs(30);
const URL_TIMEOUT: Duration = Duration::from_secs(15);
/// How often a running command is checked on; only while one runs.
const POLL: Duration = Duration::from_millis(25);
/// How long output may keep arriving after the command ended (a program it started may hold the pipe open).
const DRAIN: Duration = Duration::from_millis(500);
/// Keeps the console window of `cmd` from appearing.
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub(crate) enum Note {
    Command(ServiceCommand),
    /// A web request finished; the number says which, so a late answer to an abandoned one is ignored.
    Fetched(u64, Result<String, String>),
}

pub(crate) struct Output(Worker<Note>);

impl Service for Output {
    fn command(&self, command: ServiceCommand) {
        self.0.post(Note::Command(command));
    }
}

pub(crate) fn start(key: String, source: Source, every_ms: u32, sink: Sink) -> Output {
    Output(Worker::spawn("mochi-output", move |inbox| {
        let every = (every_ms > 0).then(|| Duration::from_millis(u64::from(every_ms)));
        let mut requests = 0;
        let mut failures = 0;
        loop {
            let Some(result) = fetch(&source, &inbox, &mut requests) else { return };
            failures = if result.is_err() && matches!(source, Source::Url(_)) { failures + 1 } else { 0 };
            if !sink.send(Event::Output { key: key.clone(), result }) {
                return;
            }
            let due = every.map(|every| Instant::now() + pause(every, failures));
            loop {
                let wake = match due {
                    Some(due) => inbox.wait_until(due),
                    None => inbox.wait(None),
                };
                match wake {
                    Wake::Stop => return,
                    Wake::Timeout | Wake::Message(Note::Command(ServiceCommand::Refresh)) => break,
                    Wake::Message(_) => {}
                }
            }
        }
    }))
}

/// How long to wait after `failures` failed web requests in a row.
fn pause(every: Duration, failures: u32) -> Duration {
    match failures {
        0 => every,
        n => every.min(Duration::from_secs(60) * 2u32.saturating_pow(n - 1)),
    }
}

/// Runs the source once; None when the service was stopped meanwhile.
fn fetch(source: &Source, inbox: &Inbox<Note>, requests: &mut u64) -> Option<Result<String, String>> {
    match source {
        Source::Command(line) => run(line, inbox),
        Source::File(path) => Some(read(path)),
        Source::Url(url) => get(url, inbox, requests),
    }
}

fn read(path: &str) -> Result<String, String> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(text.trim().to_string()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Err(format!("{path} does not exist")),
        Err(e) if e.kind() == std::io::ErrorKind::InvalidData => Err(format!("{path} is not UTF-8 text")),
        Err(e) => Err(format!("cannot read {path}: {e}")),
    }
}

fn get(url: &str, inbox: &Inbox<Note>, requests: &mut u64) -> Option<Result<String, String>> {
    *requests += 1;
    let id = *requests;
    let poster = inbox.poster();
    let request = match Fetch::start(url, move |result| poster.post(Note::Fetched(id, result))) {
        Ok(request) => request,
        Err(reason) => return Some(Err(reason)),
    };
    let deadline = Instant::now() + URL_TIMEOUT;
    loop {
        match inbox.wait_until(deadline) {
            // Dropping the request cancels it.
            Wake::Stop => return None,
            Wake::Timeout => return Some(Err(format!("no answer within {} s", URL_TIMEOUT.as_secs()))),
            Wake::Message(Note::Fetched(done, result)) if done == id => {
                drop(request);
                return Some(result.map(|text| text.trim().to_string()));
            }
            Wake::Message(_) => {}
        }
    }
}

fn run(line: &str, inbox: &Inbox<Note>) -> Option<Result<String, String>> {
    let spawned = Command::new("cmd")
        .raw_arg(format!("/d /c {line}"))
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn();
    let mut child = match spawned {
        Ok(child) => child,
        Err(e) => return Some(Err(format!("cannot start cmd: {e}"))),
    };
    let stdout = child.stdout.take().map(Collector::start);
    let stderr = child.stderr.take().map(Collector::start);
    let deadline = Instant::now() + COMMAND_TIMEOUT;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < deadline => {}
            Ok(None) | Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                return Some(Err(format!("still running after {} s; stopped", COMMAND_TIMEOUT.as_secs())));
            }
        }
        if let Wake::Stop = inbox.wait(Some(POLL)) {
            let _ = child.kill();
            let _ = child.wait();
            return None;
        }
    };
    let until = Instant::now() + DRAIN;
    let stdout = stdout.map(|c| c.finish(until)).unwrap_or_default();
    let stderr = stderr.map(|c| c.finish(until)).unwrap_or_default();
    Some(if status.success() {
        Ok(String::from_utf8_lossy(&stdout).trim().to_string())
    } else {
        let code = status.code().map_or_else(|| "unknown".into(), |c| c.to_string());
        let stderr = String::from_utf8_lossy(&stderr);
        match stderr.lines().map(str::trim).find(|l| !l.is_empty()) {
            Some(first) => Err(format!("exit code {code}: {first}")),
            None => Err(format!("exit code {code}")),
        }
    })
}

/// Reads a pipe to its end on a thread of its own, so a full pipe never blocks the command.
struct Collector {
    bytes: Arc<Mutex<Vec<u8>>>,
    done: mpsc::Receiver<()>,
}

impl Collector {
    fn start(mut pipe: impl Read + Send + 'static) -> Self {
        let bytes = Arc::new(Mutex::new(Vec::new()));
        let (tx, done) = mpsc::channel();
        let sink = bytes.clone();
        let _ = std::thread::Builder::new().name("mochi-output-pipe".into()).spawn(move || {
            let mut chunk = [0u8; 4096];
            while let Ok(n) = pipe.read(&mut chunk)
                && n > 0
            {
                sink.lock().unwrap_or_else(|e| e.into_inner()).extend_from_slice(&chunk[..n]);
            }
            let _ = tx.send(());
        });
        Self { bytes, done }
    }

    /// What arrived by the time the pipe closed, or by `until` if a program the command started keeps it open.
    fn finish(self, until: Instant) -> Vec<u8> {
        let _ = self.done.recv_timeout(until.saturating_duration_since(Instant::now()));
        std::mem::take(&mut *self.bytes.lock().unwrap_or_else(|e| e.into_inner()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::Receiver;

    fn output(source: Source) -> (Output, Receiver<Event>) {
        let (tx, rx) = mpsc::channel();
        (start("k".into(), source, 0, Sink::detached(tx)), rx)
    }

    fn next(rx: &Receiver<Event>) -> Result<String, String> {
        match rx.recv_timeout(Duration::from_secs(20)).expect("an output event") {
            Event::Output { key, result } => {
                assert_eq!(key, "k");
                result
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn asks_again_sooner_after_failures() {
        let every = Duration::from_secs(300);
        assert_eq!([0, 1, 2, 3, 4, 40].map(|n| pause(every, n).as_secs()), [300, 60, 120, 240, 300, 300]);
        assert_eq!(pause(Duration::from_secs(5), 1).as_secs(), 5);
    }

    #[test]
    fn runs_commands() {
        let (service, rx) = output(Source::Command("echo hello".into()));
        assert_eq!(next(&rx), Ok("hello".into()));
        service.command(ServiceCommand::Refresh);
        assert_eq!(next(&rx), Ok("hello".into()));
        drop(service);
        assert!(rx.recv_timeout(Duration::from_millis(100)).is_err());
    }

    #[test]
    fn reports_failing_commands() {
        let (_service, rx) = output(Source::Command("echo broken 1>&2 & exit /b 3".into()));
        assert_eq!(next(&rx), Err("exit code 3: broken".into()));
        let (_service, rx) = output(Source::Command("exit /b 2".into()));
        assert_eq!(next(&rx), Err("exit code 2".into()));
    }

    #[test]
    fn stops_a_running_command_promptly() {
        // An endless loop inside cmd itself, so stopping leaves no other program behind.
        let (service, _rx) = output(Source::Command("for /l %i in (1,0,2) do @rem".into()));
        std::thread::sleep(Duration::from_millis(200));
        let started = Instant::now();
        drop(service);
        assert!(started.elapsed() < Duration::from_secs(2));
    }

    #[test]
    fn reads_files() {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let path = std::env::temp_dir().join(format!("mochi-output-{}-{nanos}.txt", std::process::id()));
        std::fs::write(&path, "  42 °C\r\n").unwrap();
        let (_service, rx) = output(Source::File(path.to_string_lossy().into_owned()));
        assert_eq!(next(&rx), Ok("42 °C".into()));
        std::fs::remove_file(&path).unwrap();
        let (_service, rx) = output(Source::File(path.to_string_lossy().into_owned()));
        assert!(next(&rx).unwrap_err().ends_with("does not exist"));
    }

    #[test]
    fn refuses_non_web_addresses() {
        let (_service, rx) = output(Source::Url("ftp://example.com/x".into()));
        assert!(next(&rx).is_err());
    }
}
