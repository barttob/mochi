//! A Mod's three pipes, each on a thread of its own, since any of them can stand still: what Mochi sends, the lines the
//! Mod answers, and its notes for the log.

use std::collections::VecDeque;
use std::fs::File;
use std::io::{BufRead, BufReader, Read, Write};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Condvar, Mutex};

use super::Note;
use super::files::Log;
use crate::worker::Poster;

/// The longest line a Mod may send, in bytes.
const MAX_LINE: u64 = 256 * 1024;
/// Messages that may wait for the Mod to read them, and lines from it that may wait for Mochi.
const WAITING: usize = 64;

#[derive(Default)]
struct Waiting {
    /// Each with the control it sets, if it does.
    lines: VecDeque<(Option<String>, String)>,
    /// The Mod left more unread than it may.
    full: bool,
    /// Nothing comes after what is there.
    done: bool,
}

/// What waits for the Mod to read it. Closes the Mod's standard input when dropped, once everything is written.
pub(super) struct Outbox(Arc<(Mutex<Waiting>, Condvar)>);

/// Kept by the reader of a Mod's lines: one for each line nobody has dealt with yet.
pub(super) type Tokens = Receiver<()>;

impl Outbox {
    pub fn start(mut stdin: File) -> Self {
        let shared = Arc::new((Mutex::new(Waiting::default()), Condvar::new()));
        let theirs = shared.clone();
        // Spawning fails only when the system is out of threads; the Mod then hears nothing and is stopped.
        let _ = std::thread::Builder::new().name("mochi-mod-in".into()).spawn(move || {
            loop {
                let mut waiting = theirs.0.lock().unwrap_or_else(|e| e.into_inner());
                let line = loop {
                    if let Some((_, line)) = waiting.lines.pop_front() {
                        break line;
                    }
                    if waiting.done {
                        return;
                    }
                    waiting = theirs.1.wait(waiting).unwrap_or_else(|e| e.into_inner());
                };
                drop(waiting);
                // Fails once the Mod has ended, which the reader of its output notices.
                if stdin.write_all(format!("{line}\n").as_bytes()).is_err() {
                    return;
                }
            }
        });
        Self(shared)
    }

    fn push(&self, control: Option<String>, line: String) {
        let mut waiting = self.0.0.lock().unwrap_or_else(|e| e.into_inner());
        if let (Some(control), Some((Some(last), waits))) = (&control, waiting.lines.back_mut())
            && last == control
        {
            // A slider dragged along: only where it is now matters.
            *waits = line;
        } else if waiting.lines.len() < WAITING {
            waiting.lines.push_back((control, line));
        } else {
            waiting.full = true;
        }
        self.0.1.notify_one();
    }

    pub fn send(&self, line: String) {
        self.push(None, line);
    }

    /// Sends that control `id` changed, in place of an earlier change that still waits.
    pub fn set(&self, id: String, line: String) {
        self.push(Some(id), line);
    }

    pub fn full(&self) -> bool {
        self.0.0.lock().unwrap_or_else(|e| e.into_inner()).full
    }

    /// Sends a last line and closes the Mod's input.
    pub fn finish(self, line: String) {
        self.send(line);
    }
}

impl Drop for Outbox {
    fn drop(&mut self) {
        self.0.0.lock().unwrap_or_else(|e| e.into_inner()).done = true;
        self.0.1.notify_one();
    }
}

/// Posts each line of `stdout` until it closes. Take one token for each; without them the reader stands still after
/// 64 lines, and once they are dropped it reads on and drops what it reads.
pub(super) fn read_lines(stdout: File, run: u32, poster: Poster<Note>) -> Tokens {
    let (tokens, taken) = mpsc::sync_channel(WAITING);
    let _ = std::thread::Builder::new().name("mochi-mod-out".into()).spawn(move || {
        let mut stdout = BufReader::new(stdout);
        let mut listening = true;
        loop {
            let mut line = Vec::new();
            match (&mut stdout).take(MAX_LINE + 1).read_until(b'\n', &mut line) {
                Ok(0) | Err(_) => break,
                Ok(_) if !listening => continue,
                Ok(_) => {}
            }
            let line = if line.len() as u64 > MAX_LINE {
                Err("it sent a line longer than 256 KB")
            } else {
                String::from_utf8(line).map_err(|_| "it sent something that is not UTF-8")
            };
            let last = line.is_err();
            listening = tokens.send(()).is_ok();
            if listening {
                poster.post(Note::Line(run, line));
            }
            listening &= !last;
        }
        poster.post(Note::Closed(run));
    });
    taken
}

/// Writes what the Mod says on standard error to its log.
pub(super) fn keep_notes(stderr: File, log: Arc<Mutex<Log>>) {
    let _ = std::thread::Builder::new().name("mochi-mod-err".into()).spawn(move || {
        let mut stderr = BufReader::new(stderr);
        loop {
            let used = match stderr.fill_buf() {
                Ok([]) | Err(_) => return,
                Ok(bytes) => {
                    log.lock().unwrap_or_else(|e| e.into_inner()).write(bytes);
                    bytes.len()
                }
            };
            stderr.consume(used);
        }
    });
}
