//! The Captures service: pictures of the screen or a window, saved as PNG files, and the newest files in their folder.
//!
//! The thread sleeps until a command arrives. Every capture waits a moment first, so the menu it was asked from has
//! gone. Choosing a part of the screen and recording are Windows' snipping tool's.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use mochi_core::events::{CaptureKind, CapturesState, Event, PictureFile, ServiceCommand};
use mochi_core::pictures::is_picture;
use mochi_core::time::LocalTime;
use mochi_windows::{capture, locale, tasks, toplevel};

use crate::copies;
use crate::thumbs::Thumbs;
use crate::worker::{Inbox, Wake, Worker};
use crate::{Service, Sink};

/// How long an open look takes to go away.
const SETTLE: Duration = Duration::from_millis(500);
/// Screenshots listed.
const LISTED: usize = 6;

pub(crate) struct Captures(Worker<ServiceCommand>);

impl Service for Captures {
    fn command(&self, command: ServiceCommand) {
        self.0.post(command);
    }
}

/// `folder` is where pictures go, "" for Windows' Screenshots; `copy` puts each on the clipboard too.
pub(crate) fn start(folder: String, copy: bool, sink: Sink) -> Captures {
    Captures(Worker::spawn("mochi-captures", move |inbox| run(folder, copy, &inbox, &sink)))
}

fn run(folder: String, copy: bool, inbox: &Inbox<ServiceCommand>, sink: &Sink) {
    let folder = if folder.is_empty() { capture::folder() } else { Some(PathBuf::from(folder)) };
    let Some(folder) = folder else {
        eprintln!("mochi: Windows has no folder for screenshots");
        return;
    };
    let mut thumbs = Thumbs::default();
    let mut next: Option<(CaptureKind, Instant)> = None;
    loop {
        let woken = match next {
            Some((_, at)) => inbox.wait_until(at),
            None => inbox.wait(None),
        };
        match woken {
            Wake::Stop => return,
            Wake::Message(ServiceCommand::Capture { kind, wait }) => {
                next = Some((kind, Instant::now() + SETTLE.max(Duration::from_secs(wait.into()))));
                continue;
            }
            Wake::Message(ServiceCommand::Refresh) => {}
            // Other services' commands never come here.
            Wake::Message(_) => continue,
            Wake::Timeout => {
                let Some((kind, _)) = next.take() else { continue };
                let taken = match kind {
                    CaptureKind::Region => {
                        capture::snip();
                        continue;
                    }
                    CaptureKind::Record => {
                        capture::record();
                        continue;
                    }
                    CaptureKind::Screen => capture::screen().map_err(|error| error.message()),
                    CaptureKind::Window => window(),
                };
                let saved = taken.and_then(|shot| keep(&shot, &folder, copy));
                if let Err(error) = &saved {
                    eprintln!("mochi: capture: {error}");
                }
                let news = saved.map(|path| {
                    let mut file = thumbs.read(std::slice::from_ref(&path));
                    file.pop().unwrap_or_else(|| crate::thumbs::file(&path, None))
                });
                if !sink.send(Event::Captured(news)) {
                    return;
                }
            }
        }
        let shots = newest(&folder);
        let state = |shots: Vec<PictureFile>| {
            Event::Captures(CapturesState { folder: folder.to_string_lossy().into_owned(), shots })
        };
        // Names at once; the pictures take a moment.
        if !sink.send(state(thumbs.known(&shots))) || !sink.send(state(thumbs.read(&shots))) {
            return;
        }
    }
}

fn window() -> Result<capture::Shot, String> {
    let front = toplevel::foreground().filter(|window| !tasks::is_mochi(*window));
    capture::window(front.ok_or("there is no window in front")?).map_err(|error| error.message())
}

/// Saves the picture in `folder`, named after the time as Windows names its own.
fn keep(shot: &capture::Shot, folder: &Path, copy: bool) -> Result<PathBuf, String> {
    if copy && let Err(error) = shot.copy() {
        // The file is what counts.
        eprintln!("mochi: capture: cannot put the picture on the clipboard: {error}");
    }
    let file = shot.png().map_err(|error| error.message())?;
    copies::save(folder, &name(&locale::now()), &file).map_err(|error| error.to_string())
}

fn name(now: &LocalTime) -> String {
    let LocalTime { year, month, day, hour, minute, second, .. } = now;
    format!("Screenshot {year}-{month:02}-{day:02} {hour:02}{minute:02}{second:02}.png")
}

/// The pictures changed last in `folder`, the newest first; none when there is no such folder yet.
fn newest(folder: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(folder) else { return Vec::new() };
    let mut files: Vec<(SystemTime, PathBuf)> = entries
        .flatten()
        .filter(|entry| is_picture(&entry.file_name().to_string_lossy()))
        .filter_map(|entry| Some((entry.metadata().ok().filter(|d| d.is_file())?.modified().ok()?, entry.path())))
        .collect();
    files.sort_by(|a, b| b.cmp(a));
    files.into_iter().take(LISTED).map(|(_, path)| path).collect()
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;

    use super::*;

    #[test]
    fn takes_the_screen_saves_it_and_lists_it() {
        if mochi_windows::monitors::all().is_empty() {
            return;
        }
        let dir = std::env::temp_dir().join(format!("mochi-captures-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let (tx, rx) = mpsc::channel();
        let service = start(dir.to_string_lossy().into_owned(), false, Sink::detached(tx));
        service.command(ServiceCommand::Capture { kind: CaptureKind::Screen, wait: 0 });
        let next = || rx.recv_timeout(Duration::from_secs(30)).expect("an event");
        let Event::Captured(Ok(file)) = next() else { panic!("a picture") };
        assert!(file.name.starts_with("Screenshot 20") && file.picture.is_some(), "{file:?}");
        assert!(fs::read(&file.path).unwrap().starts_with(b"\x89PNG"));
        let Event::Captures(state) = next() else { panic!("the list") };
        assert_eq!(state.shots, [file]);
        drop(service);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn names_and_lists_pictures_by_time() {
        let at = LocalTime { year: 2026, month: 3, day: 4, hour: 5, minute: 6, second: 7, ..LocalTime::default() };
        assert_eq!(name(&at), "Screenshot 2026-03-04 050607.png");

        let dir = std::env::temp_dir().join(format!("mochi-newest-{}", std::process::id()));
        assert!(newest(&dir).is_empty());
        fs::create_dir_all(dir.join("folder.png")).unwrap();
        for n in 0..8u64 {
            let file = fs::File::create(dir.join(format!("{n}.png"))).unwrap();
            file.set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000 + n)).unwrap();
        }
        fs::write(dir.join("notes.txt"), "x").unwrap();
        let names: Vec<_> = newest(&dir).iter().map(|p| p.file_name().unwrap().to_owned()).collect();
        assert_eq!(names, ["7.png", "6.png", "5.png", "4.png", "3.png", "2.png"]);
        fs::remove_dir_all(&dir).unwrap();
    }
}
