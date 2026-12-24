//! The Wallpapers service: the pictures of a folder, making one the wallpaper, and a new one every so often.
//!
//! The thread sleeps until a command arrives or the next change is due. Pictures are read a page at a time, and only
//! once the Bit has been opened. When the wallpaper last changed is kept in `wallpaper.txt` in the state folder, so
//! "every day" also holds on a PC that is switched off at night.

use std::fs;
use std::hash::{BuildHasher, Hasher, RandomState};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use mochi_core::events::{Event, ServiceCommand, WallpapersState};
use mochi_core::pictures::is_picture;
use mochi_windows::wallpaper;

use crate::store;
use crate::thumbs::Thumbs;
use crate::worker::{Inbox, Wake, Worker};
use crate::{Service, Sink};

/// Pictures on a page.
const PAGE: usize = 9;
/// Pictures listed, and how deep folders are looked into.
const MOST: usize = 5000;
const DEPTH: usize = 4;
/// Longest sleep before looking at the clock again: a wait does not count the time the PC sleeps.
const LOOK: Duration = Duration::from_secs(15 * 60);

pub(crate) struct Wallpapers(Worker<ServiceCommand>);

impl Service for Wallpapers {
    fn command(&self, command: ServiceCommand) {
        self.0.post(command);
    }
}

/// `folder` holds the pictures, "" for those that come with Windows; `every_s` 0 changes nothing by itself.
pub(crate) fn start(folder: String, every_s: u32, shuffle: bool, sink: Sink) -> Wallpapers {
    Wallpapers(Worker::spawn("mochi-wallpapers", move |inbox| run(folder, every_s, shuffle, &inbox, &sink)))
}

fn run(folder: String, every_s: u32, shuffle: bool, inbox: &Inbox<ServiceCommand>, sink: &Sink) {
    let folder = if folder.is_empty() { windows_own() } else { PathBuf::from(folder) };
    let clock = store::state_dir().ok().map(|dir| dir.join("wallpaper.txt"));
    let mut changed = clock.as_deref().and_then(read_time).unwrap_or(0);
    if every_s != 0 && changed == 0 {
        // The first time here: the wallpaper there is gets its turn.
        changed = now();
        write_time(clock.as_deref(), changed);
    }
    let mut album = Album { folder, ..Album::default() };
    album.list();
    if !sink.send(Event::Wallpapers(album.state(Vec::new()))) {
        return;
    }
    let mut thumbs = Thumbs::default();
    let mut opened = false;
    loop {
        let wait = (every_s != 0).then(|| due(changed, every_s, now()).min(LOOK));
        album.problem = None;
        match inbox.wait(wait) {
            Wake::Stop => return,
            Wake::Timeout => {
                if !due(changed, every_s, now()).is_zero() {
                    continue;
                }
                album.list();
                album.step(1, shuffle);
                // Also after a failure, or it would be tried again and again.
                changed = now();
                write_time(clock.as_deref(), changed);
            }
            Wake::Message(command) => match command {
                ServiceCommand::WallpaperSet(_) | ServiceCommand::WallpaperStep(_) => {
                    if let ServiceCommand::WallpaperSet(path) = command {
                        album.set(&path);
                    } else if let ServiceCommand::WallpaperStep(steps) = command {
                        album.list();
                        album.step(steps, shuffle);
                    }
                    if every_s != 0 {
                        changed = now();
                        write_time(clock.as_deref(), changed);
                    }
                }
                ServiceCommand::WallpaperPage(page) => {
                    album.page = page;
                    opened = true;
                }
                ServiceCommand::Refresh => {
                    album.list();
                    if !opened {
                        album.page = album.position().unwrap_or(0) / PAGE;
                    }
                    opened = true;
                }
                // Other services' commands never come here.
                _ => continue,
            },
        }
        let shown = if opened { album.shown().to_vec() } else { Vec::new() };
        // Names at once; the pictures take a moment.
        if !sink.send(Event::Wallpapers(album.state(thumbs.known(&shown))))
            || !sink.send(Event::Wallpapers(album.state(thumbs.read(&shown))))
        {
            return;
        }
    }
}

/// The folder of the pictures that come with Windows.
fn windows_own() -> PathBuf {
    let windows = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
    PathBuf::from(windows).join(r"Web\Wallpaper")
}

#[derive(Default)]
struct Album {
    folder: PathBuf,
    /// By name, folder after folder.
    pictures: Vec<PathBuf>,
    page: usize,
    current: Option<String>,
    problem: Option<String>,
}

impl Album {
    fn list(&mut self) {
        self.pictures.clear();
        if let Err(error) = gather(&self.folder, DEPTH, &mut self.pictures) {
            self.problem = Some(format!("Cannot read the folder: {error}"));
        }
        self.pictures.sort_by_cached_key(|path| path.to_string_lossy().to_lowercase());
        self.current = wallpaper::current();
        self.page = self.page.min(self.pages().saturating_sub(1));
    }

    fn pages(&self) -> usize {
        self.pictures.len().div_ceil(PAGE)
    }

    fn shown(&self) -> &[PathBuf] {
        self.pictures.chunks(PAGE).nth(self.page).unwrap_or_default()
    }

    /// Where the wallpaper is among the pictures.
    fn position(&self) -> Option<usize> {
        let current = self.current.as_deref()?.to_lowercase();
        self.pictures.iter().position(|path| path.to_string_lossy().to_lowercase() == current)
    }

    fn step(&mut self, steps: isize, shuffle: bool) {
        let any = (shuffle && steps > 0).then(|| RandomState::new().build_hasher().finish());
        let Some(to) = next(self.position(), self.pictures.len(), steps, any) else {
            self.problem.get_or_insert_with(|| "There are no pictures in the folder".into());
            return;
        };
        let path = self.pictures[to].to_string_lossy().into_owned();
        self.set(&path);
        self.page = to / PAGE;
    }

    fn set(&mut self, path: &str) {
        match wallpaper::set(path) {
            Ok(()) => self.current = Some(path.to_string()),
            Err(error) => {
                eprintln!("mochi: wallpaper {path}: {error}");
                self.problem = Some(format!("Windows cannot show that picture: {}", error.message()));
            }
        }
    }

    fn state(&self, shown: Vec<mochi_core::events::PictureFile>) -> WallpapersState {
        WallpapersState {
            folder: self.folder.to_string_lossy().into_owned(),
            count: self.pictures.len(),
            page: self.page,
            pages: self.pages(),
            shown,
            current: self.current.clone(),
            problem: self.problem.clone(),
        }
    }
}

/// Adds the pictures in `folder` and the folders below it, `depth` deep; folders inside that cannot be read are
/// left out.
fn gather(folder: &Path, depth: usize, out: &mut Vec<PathBuf>) -> std::io::Result<()> {
    for entry in fs::read_dir(folder)?.flatten() {
        if out.len() >= MOST {
            break;
        }
        // A link to a folder is not a folder here, so links cannot lead round in circles.
        let Ok(kind) = entry.file_type() else { continue };
        if kind.is_dir() && depth > 1 {
            let _ = gather(&entry.path(), depth - 1, out);
        } else if kind.is_file() && is_picture(&entry.file_name().to_string_lossy()) {
            out.push(entry.path());
        }
    }
    Ok(())
}

/// Which of `count` pictures comes `steps` after the one at `at`, going round; with `any`, a random number, one of
/// the others by chance.
fn next(at: Option<usize>, count: usize, steps: isize, any: Option<u64>) -> Option<usize> {
    if count == 0 {
        return None;
    }
    Some(match (at, any) {
        (Some(at), Some(any)) if count > 1 => (at + 1 + (any % (count as u64 - 1)) as usize) % count,
        (None, Some(any)) => (any % count as u64) as usize,
        (Some(at), _) => (at as isize + steps).rem_euclid(count as isize) as usize,
        (None, None) => (steps - steps.signum().max(0)).rem_euclid(count as isize) as usize,
    })
}

/// How long until the wallpaper that came at `changed` has had its time. A clock set back does not make it stay
/// longer than `every_s`.
fn due(changed: u64, every_s: u32, now: u64) -> Duration {
    let every = u64::from(every_s);
    Duration::from_secs((changed + every).saturating_sub(now).min(every))
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_secs())
}

fn read_time(path: &Path) -> Option<u64> {
    fs::read_to_string(path).ok()?.trim().parse().ok()
}

fn write_time(path: Option<&Path>, time: u64) {
    if let Some(path) = path
        && let Err(error) = store::write_atomically(path, format!("{time}\n").as_bytes())
    {
        eprintln!("mochi: cannot save when the wallpaper changed: {error}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_go_round_and_chance_never_picks_the_same() {
        assert_eq!(next(Some(2), 3, 1, None), Some(0));
        assert_eq!(next(Some(0), 3, -1, None), Some(2));
        assert_eq!((next(None, 3, 1, None), next(None, 3, -1, None)), (Some(0), Some(2)), "from another folder's");
        assert_eq!(next(None, 0, 1, Some(7)), None);
        assert_eq!(next(Some(0), 1, 1, Some(7)), Some(0), "the only one");
        for any in 0..20 {
            let to = next(Some(1), 4, 1, Some(any)).unwrap();
            assert!(to != 1 && to < 4, "{any}: {to}");
        }
    }

    #[test]
    fn a_picture_has_its_time_whatever_the_clock_does() {
        let hour = Duration::from_secs(3600);
        assert_eq!(due(1000, 3600, 1000), hour);
        assert_eq!(due(1000, 3600, 2800), hour / 2);
        assert!(due(1000, 3600, 9000).is_zero(), "the PC was off meanwhile");
        assert_eq!(due(9000, 3600, 1000), hour, "the clock was set back");
    }

    #[test]
    fn finds_pictures_in_folders_by_name() {
        let dir = std::env::temp_dir().join(format!("mochi-wallpapers-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("b")).unwrap();
        for file in ["c.png", "A.JPG", "b\\inside.bmp", "notes.txt"] {
            fs::write(dir.join(file), "x").unwrap();
        }
        let mut album = Album { folder: dir.clone(), page: 7, ..Album::default() };
        album.list();
        let names: Vec<_> = album.pictures.iter().map(|p| p.strip_prefix(&dir).unwrap().to_owned()).collect();
        assert_eq!(names, ["A.JPG", "b\\inside.bmp", "c.png"].map(PathBuf::from));
        assert_eq!((album.page, album.shown().len()), (0, 3));
        album.current = Some(dir.join("C.png").to_string_lossy().into_owned());
        assert_eq!(album.position(), Some(2), "whatever its case");
        fs::remove_dir_all(&dir).unwrap();
        album.list();
        assert!(album.problem.is_some() && album.shown().is_empty());
        album.step(1, false);
        assert!(album.problem.unwrap().starts_with("Cannot read"), "says what is really wrong");
    }
}
