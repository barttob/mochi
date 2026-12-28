//! The notes of one folder: listing them, writing new ones, adding lines and saving what is typed.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use mochi_core::events::{Note, NotesState};
use mochi_core::notes::{LONGEST, title};

use crate::{copies, store};

/// Notes listed, the newest first; older ones stay in the folder.
const MOST: usize = 200;
/// How much of a note is read, bytes.
const SHOWN: u64 = 16 * 1024;
/// How much of the note shown is: all of any that can be edited, with two bytes for each line break.
const WHOLE: u64 = 2 * LONGEST as u64 + 16;

struct Entry {
    note: Note,
    modified: SystemTime,
    size: u64,
}

pub(super) struct Book {
    folder: PathBuf,
    /// The folder is Mochi's own, made with the first note. One the user named has to be there.
    own: bool,
    entries: Vec<Entry>,
    last_id: u64,
    shown: Option<u64>,
    /// What has been typed and not saved: a note's id and its text.
    unsaved: Option<(u64, String)>,
    /// Saving that failed; it is tried again with the next key or command.
    stuck: bool,
    /// A note whose text now goes to another, because its file was not to be written over.
    moved: Option<(u64, u64)>,
    problem: Option<String>,
}

impl Book {
    pub(super) fn new(folder: PathBuf, own: bool) -> Self {
        Self {
            folder,
            own,
            entries: Vec::new(),
            last_id: 0,
            shown: None,
            unsaved: None,
            stuck: false,
            moved: None,
            problem: None,
        }
    }

    pub(super) fn state(&self) -> NotesState {
        NotesState {
            notes: self.entries.iter().map(|entry| entry.note.clone()).collect(),
            shown: self.shown,
            problem: self.problem.clone(),
        }
    }

    pub(super) fn path(&self, id: u64) -> Option<PathBuf> {
        self.entries.iter().find(|entry| entry.note.id == id).map(|entry| PathBuf::from(&entry.note.path))
    }

    /// Says what went wrong, if anything did, until the next command.
    pub(super) fn failed(&mut self, problem: Option<String>) {
        if let Some(problem) = &problem {
            eprintln!("mochi: notes: {problem}");
        }
        self.problem = self.problem.take().or(problem);
    }

    /// Lists the folder again. Files that have not changed keep what was read of them, and every note its id.
    pub(super) fn read(&mut self) {
        self.problem = None;
        let mut files = match list(&self.folder) {
            Ok(files) => files,
            Err(error) if self.own && error.kind() == io::ErrorKind::NotFound => Vec::new(),
            Err(error) => {
                self.failed(Some(format!("Cannot read {}: {error}", self.folder.display())));
                Vec::new()
            }
        };
        files.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        files.truncate(MOST);
        let mut before = std::mem::take(&mut self.entries);
        for (path, modified, size) in files {
            let place = path.to_string_lossy().into_owned();
            let old = before.iter().position(|entry| entry.note.path == place).map(|at| before.swap_remove(at));
            let id = old.as_ref().map(|entry| entry.note.id);
            let most = if id.is_some() && id == self.shown { WHOLE } else { SHOWN };
            let cut = size > most;
            // A note once read whole stays so until it changes.
            if let Some(old) = old.filter(|old| (old.modified, old.size) == (modified, size) && (!old.note.cut || cut))
            {
                self.entries.push(old);
                continue;
            }
            // A file that cannot be opened now, such as one still in the cloud, is listed without its text.
            let (text, whole) = start(&path, most).unwrap_or_default();
            let editable = whole && !cut && text.len() <= LONGEST;
            let id = id.unwrap_or_else(|| {
                self.last_id += 1;
                self.last_id
            });
            let title = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
            let note = Note { id, title, path: place, text, cut, editable };
            self.entries.push(Entry { note, modified, size });
        }
        if self.shown.is_some_and(|id| self.path(id).is_none()) {
            self.shown = None;
        }
    }

    pub(super) fn show(&mut self, id: Option<u64>) {
        // `read` takes in all of the note shown, and forgets one that is not there.
        self.shown = id;
        self.read();
    }

    /// Takes in a note's new text, for `save`.
    pub(super) fn write(&mut self, id: u64, text: String) {
        let id = self.moved.filter(|(from, _)| *from == id).map_or(id, |(_, to)| to);
        if self.unsaved.as_ref().is_some_and(|(other, _)| *other != id) {
            self.save();
        }
        self.unsaved = Some((id, text));
        self.stuck = false;
    }

    /// Whether to save once the typing pauses.
    pub(super) fn has_unsaved(&self) -> bool {
        self.unsaved.is_some() && !self.stuck
    }

    /// Saves what was typed in its note's file. If that is not as it was last read, or cannot be written, the text goes
    /// into a new note beside it, which is then the one shown.
    pub(super) fn save(&mut self) {
        let Some((id, text)) = self.unsaved.take() else { return };
        let Some(note) = self.entries.iter().map(|entry| &entry.note).find(|note| note.id == id && note.editable)
        else {
            return self.failed(Some("That note cannot be changed here".into()));
        };
        let (path, name) = (PathBuf::from(&note.path), note.title.clone());
        if text.trim_end() == note.text {
            return;
        }
        let why = match replace(&path, &note.text, &text) {
            Ok(true) => return self.read(),
            Ok(false) => format!("\"{name}\" was changed elsewhere"),
            Err(error) => format!("Could not save \"{name}\": {error}"),
        };
        let file = path.file_name().unwrap_or_default().to_string_lossy();
        let copy = copies::save(&self.folder, &file, ended(&text, "\n").as_bytes());
        self.read();
        match copy {
            Ok(copy) => {
                let place = copy.to_string_lossy();
                let copy = self.entries.iter().map(|entry| &entry.note).find(|note| note.path == place);
                let to = copy.map(|note| (note.id, note.title.clone()));
                if let Some((to, title)) = to {
                    self.moved = Some((id, to));
                    if self.shown.is_none_or(|shown| shown == id) {
                        self.show(Some(to));
                    }
                    self.failed(Some(format!("{why}. What you wrote is in \"{title}\"")));
                }
            }
            Err(error) => {
                self.unsaved = Some((id, text));
                self.stuck = true;
                self.failed(Some(format!("{why}, nor in a new note: {error}")));
            }
        }
    }

    /// Writes a new note, called after its first words.
    pub(super) fn add(&mut self, text: &str) {
        let written = if self.own || self.folder.is_dir() {
            let name = format!("{}.md", title(text).unwrap_or_else(|| "Note".into()));
            copies::save(&self.folder, &name, format!("{}\n", text.trim()).as_bytes()).map(drop)
        } else {
            Err(io::Error::new(io::ErrorKind::NotFound, "the folder is not there"))
        };
        self.read();
        self.failed(written.err().map(|error| format!("Could not save the note: {error}")));
    }

    /// Adds a line at the end of the note shown.
    pub(super) fn append(&mut self, line: &str) {
        let Some(path) = self.shown.and_then(|id| self.path(id)) else {
            return self.failed(Some("No note is open to add to".into()));
        };
        let written = append(&path, line);
        self.read();
        self.failed(written.err().map(|error| format!("Could not add to the note: {error}")));
    }
}

fn is_note(path: &Path) -> bool {
    let known = |kind: &std::ffi::OsStr| ["md", "txt", "markdown"].iter().any(|known| kind.eq_ignore_ascii_case(known));
    path.extension().is_some_and(known)
}

fn list(folder: &Path) -> io::Result<Vec<(PathBuf, SystemTime, u64)>> {
    let files = fs::read_dir(folder)?.flatten().filter_map(|entry| {
        let path = entry.path();
        let data = entry.metadata().ok().filter(|data| data.is_file() && is_note(&path))?;
        Some((path, data.modified().unwrap_or(SystemTime::UNIX_EPOCH), data.len()))
    });
    Ok(files.collect())
}

/// The first `most` bytes of a file as text, without half a character at the end, and whether they are UTF-8.
fn start(path: &Path, most: u64) -> io::Result<(String, bool)> {
    let mut bytes = Vec::new();
    File::open(path)?.take(most).read_to_end(&mut bytes)?;
    if let Err(error) = std::str::from_utf8(&bytes)
        && error.error_len().is_none()
    {
        bytes.truncate(error.valid_up_to());
    }
    let text = String::from_utf8_lossy(&bytes);
    // A file with zeros in it is no text, whatever it is called.
    let plain = matches!(text, std::borrow::Cow::Borrowed(_)) && !text.contains('\0');
    Ok((plainly(&text), plain))
}

/// A file's text as the Bit shows it.
fn plainly(text: &str) -> String {
    text.trim_start_matches('\u{feff}').trim_end().replace("\r\n", "\n")
}

/// `text` as it goes into a file, with a line end after the last line.
fn ended(text: &str, end: &str) -> String {
    let text = text.trim_end();
    if text.is_empty() { String::new() } else { format!("{}{end}", text.replace('\n', end)) }
}

/// Puts `text` in the file at `path`, keeping its mark at the start and its kind of line ends. False, and the file left
/// alone, when it no longer says `known`.
fn replace(path: &Path, known: &str, text: &str) -> io::Result<bool> {
    let now = match fs::read(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
        read => read?,
    };
    let Ok(now) = String::from_utf8(now) else { return Ok(false) };
    if plainly(&now) != known {
        return Ok(false);
    }
    let mark = if now.starts_with('\u{feff}') { "\u{feff}" } else { "" };
    let end = if now.contains("\r\n") { "\r\n" } else { "\n" };
    // A link stays one: what it leads to is replaced.
    let path = fs::canonicalize(path)?;
    if fs::metadata(&path)?.permissions().readonly() {
        return Err(io::Error::new(io::ErrorKind::PermissionDenied, "the file is read-only"));
    }
    store::write_atomically(&path, format!("{mark}{}", ended(text, end)).as_bytes())?;
    Ok(true)
}

/// Adds `line` to the end of a UTF-8 file, with its kind of line ends. In any other encoding it would come out as
/// rubbish, so those are left alone.
fn append(path: &Path, line: &str) -> io::Result<()> {
    let text = fs::read_to_string(path)?;
    let end = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let gap = if text.is_empty() || text.ends_with('\n') { "" } else { end };
    OpenOptions::new().append(true).open(path)?.write_all(format!("{gap}{}{end}", line.trim()).as_bytes())
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("mochi-notes-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    fn titles(book: &Book) -> Vec<String> {
        book.state().notes.into_iter().map(|note| note.title).collect()
    }

    fn age(path: &Path, seconds: u64) {
        let then = SystemTime::now() - Duration::from_secs(seconds);
        File::options().write(true).open(path).unwrap().set_modified(then).unwrap();
    }

    #[test]
    fn writes_adds_and_never_replaces() {
        let dir = folder("write");
        let mut book = Book::new(dir.clone(), true);
        book.read();
        assert_eq!(book.state(), NotesState::default(), "no folder yet is no problem");
        book.add("Plan: 1/2 done?");
        age(&dir.join("Plan_ 1_2 done_.md"), 60);
        book.add("Plan: 1/2 done?");
        assert_eq!(titles(&book), ["Plan_ 1_2 done_ (2)", "Plan_ 1_2 done_"], "the newest first");

        let older = book.state().notes[1].id;
        book.show(Some(older));
        book.append(" and more ");
        let state = book.state();
        assert_eq!((state.shown, &state.problem), (Some(older), &None));
        let note = state.notes.iter().find(|note| note.id == older).unwrap();
        assert_eq!(note.text, "Plan: 1/2 done?\nand more", "it keeps its id as it changes");

        fs::remove_file(&note.path).unwrap();
        book.read();
        assert_eq!((book.state().shown, titles(&book).len()), (None, 1), "a note gone is not shown");
        book.append("lost");
        assert!(book.state().problem.is_some());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn lists_only_text_and_keeps_other_encodings_whole() {
        let dir = folder("list");
        fs::create_dir_all(dir.join("inside.md")).unwrap();
        fs::write(dir.join("windows.txt"), "\u{feff}one\r\ntwo").unwrap();
        let utf16: Vec<u8> = "\u{feff}old".encode_utf16().flat_map(u16::to_le_bytes).collect();
        fs::write(dir.join("old.txt"), &utf16).unwrap();
        fs::write(dir.join("photo.png"), "x").unwrap();
        fs::write(dir.join("long.md"), "ż".repeat(20_000)).unwrap();
        let mut book = Book::new(dir.clone(), false);
        book.read();
        let mut listed = titles(&book);
        listed.sort();
        assert_eq!(listed, ["long", "old", "windows"]);
        let id = |title: &str| book.state().notes.iter().find(|note| note.title == title).unwrap().clone();
        let (long, windows, old) = (id("long"), id("windows"), id("old"));
        assert!(long.cut && !windows.cut);
        assert!(long.text.chars().all(|c| c == 'ż'), "no half characters");
        assert_eq!(windows.text, "one\ntwo");
        assert!(windows.editable && !old.editable && !long.editable);

        book.show(Some(windows.id));
        book.append("three");
        assert_eq!(fs::read_to_string(dir.join("windows.txt")).unwrap(), "\u{feff}one\r\ntwo\r\nthree\r\n");
        book.show(Some(old.id));
        book.append("new");
        assert!(book.state().problem.is_some());
        assert_eq!(fs::read(dir.join("old.txt")).unwrap(), utf16);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn saves_what_is_typed_in_the_files_own_way() {
        let dir = folder("save");
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("list.txt");
        fs::write(&path, "\u{feff}one\r\ntwo\r\n").unwrap();
        let mut book = Book::new(dir.clone(), false);
        book.read();
        let id = book.state().notes[0].id;
        book.show(Some(id));
        book.write(id, "one\n".into());
        book.write(id, "one\n\n three\n\n".into());
        assert!(book.has_unsaved() && fs::read_to_string(&path).unwrap().contains("two"), "not at every key");
        book.save();
        assert_eq!(fs::read_to_string(&path).unwrap(), "\u{feff}one\r\n\r\n three\r\n");
        let state = book.state();
        assert_eq!((state.shown, state.problem, book.has_unsaved()), (Some(id), None, false));
        assert_eq!(state.notes[0].text, "one\n\n three");

        book.write(id, String::new());
        book.save();
        assert_eq!(fs::read_to_string(&path).unwrap(), "\u{feff}", "an emptied note stays, empty");
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1, "nothing is left behind");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_file_changed_elsewhere_is_not_written_over() {
        let dir = folder("clash");
        let mut book = Book::new(dir.clone(), true);
        book.add("plan");
        let id = book.state().notes[0].id;
        book.show(Some(id));
        let path = dir.join("plan.md");
        fs::write(&path, "theirs").unwrap();
        book.write(id, "mine".into());
        book.save();
        assert_eq!(fs::read_to_string(&path).unwrap(), "theirs");
        assert_eq!(fs::read_to_string(dir.join("plan (2).md")).unwrap(), "mine\n");
        let state = book.state();
        let shown = state.notes.iter().find(|note| Some(note.id) == state.shown).unwrap();
        assert_eq!(shown.title, "plan (2)");
        assert!(state.problem.unwrap().contains("changed elsewhere"));
        // A key pressed before the Bit heard of it.
        book.write(id, "mine too".into());
        book.save();
        assert_eq!(fs::read_to_string(dir.join("plan (2).md")).unwrap(), "mine too\n");

        // One deleted elsewhere is written again, and one that is read-only is kept.
        let mine = book.state().shown.unwrap();
        fs::remove_file(dir.join("plan (2).md")).unwrap();
        book.write(mine, "still here".into());
        book.save();
        assert_eq!(fs::read_to_string(dir.join("plan (2).md")).unwrap(), "still here\n");
        let mut locked = fs::metadata(&path).unwrap().permissions();
        locked.set_readonly(true);
        fs::set_permissions(&path, locked.clone()).unwrap();
        book.show(Some(id));
        book.write(id, "new".into());
        book.save();
        assert_eq!(fs::read_to_string(&path).unwrap(), "theirs");
        assert_eq!(fs::read_to_string(dir.join("plan (3).md")).unwrap(), "new\n");
        #[allow(clippy::permissions_set_readonly_false)]
        locked.set_readonly(false);
        fs::set_permissions(&path, locked).unwrap();
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_long_note_is_read_whole_when_shown() {
        let dir = folder("long");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("long.md"), "word ".repeat(5_000)).unwrap();
        fs::write(dir.join("book.md"), "word ".repeat(50_000)).unwrap();
        let mut book = Book::new(dir.clone(), false);
        book.read();
        let ids: Vec<(String, u64)> = book.state().notes.into_iter().map(|n| (n.title, n.id)).collect();
        for (title, id) in ids {
            book.show(Some(id));
            let state = book.state();
            let note = state.notes.iter().find(|note| note.id == id).unwrap();
            assert_eq!((note.editable, note.cut), (title == "long", title != "long"), "{title}");
        }
        let book_id = book.state().notes.iter().find(|n| n.title == "book").unwrap().id;
        book.write(book_id, "short".into());
        book.save();
        assert_eq!(fs::metadata(dir.join("book.md")).unwrap().len(), 250_000, "only part of it was ever shown");
        assert!(book.state().problem.is_some());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_named_folder_has_to_be_there() {
        let dir = folder("missing");
        let mut book = Book::new(dir.clone(), false);
        book.read();
        assert!(book.state().problem.is_some());
        book.add("hello");
        assert!(book.state().problem.is_some() && !dir.exists());
    }
}
