//! Crash reports: written to `%LOCALAPPDATA%\MochiShell\crashes` when Mochi panics or crashes, kept on this PC, and
//! sent only when the user opens one as a GitHub issue.

use std::backtrace::Backtrace;
use std::fs;
use std::io::{self, Write};
use std::panic::PanicHookInfo;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};

use mochi_windows::crash::NativeCrash;

use crate::{REPO, VERSION};

/// The role given to `install`, for native crash reports (their handler is a plain `fn`).
static ROLE: OnceLock<&'static str> = OnceLock::new();

/// A backtrace longer than this is cut.
const MAX_BACKTRACE: usize = 8 * 1024;

/// The issue link stays under this many characters, which browsers and GitHub accept.
const MAX_URL: usize = 7000;

const LAST_LINE: &str = "This report stays on this PC unless you send it.";
const CUT_NOTE: &str = "(The report was cut to fit a link; the full text is in the report file on my PC.)";

/// One saved report.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Report {
    pub path: PathBuf,
    /// When it happened, as local time text, e.g. `2026-12-17 00:41`.
    pub when: String,
    /// The first line, e.g. `panic: index out of bounds … at bits/clock/view.rs:42`.
    pub summary: String,
    pub text: String,
}

/// Writes a report on a panic or a native crash of this process; `role` goes into the report (`shell`, `tune`).
pub fn install(role: &'static str) {
    let _ = ROLE.set(role);
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let (file, line) = info.location().map_or(("unknown", 0), |l| (l.file(), l.line()));
        let backtrace = Backtrace::force_capture().to_string();
        let text = panic_report(role, &now_text(), &panic_message(info), file, line, &backtrace);
        // Release builds abort right after the hooks, so the report is written before going on.
        if let Ok(folder) = folder() {
            let _ = save_in(&folder, unix_now(), &text);
        }
        previous(info);
    }));
    mochi_windows::crash::on_native_crash(native_crash);
}

/// Every saved report, newest first.
pub fn reports() -> Vec<Report> {
    folder().map(|folder| reports_in(&folder)).unwrap_or_default()
}

/// Reports written since `mark_seen` was last called.
pub fn unseen() -> Vec<Report> {
    folder().map(|folder| unseen_in(&folder)).unwrap_or_default()
}

/// Remembers that the user has been told about every report so far.
pub fn mark_seen() {
    if let Ok(folder) = folder() {
        let _ = mark_seen_in(&folder);
    }
}

/// Deletes one report (only files inside the reports folder).
pub fn delete(path: &Path) -> io::Result<()> {
    delete_in(&folder()?, path)
}

/// The reports folder, created if missing.
pub fn folder() -> io::Result<PathBuf> {
    let folder = mochi_services::store::state_dir()?.join("crashes");
    fs::create_dir_all(&folder)?;
    Ok(folder)
}

/// A link that opens a new GitHub issue with the report filled in, for the user to read and submit.
pub fn issue_url(report: &Report) -> String {
    let title = format!("Crash: {}", cut_chars(&report.summary, 120));
    let mut url = format!("https://github.com/{REPO}/issues/new?title={}&body=", encode(&title));
    let (open, close) = ("```\n", "\n```\n");
    let fixed = encoded_len(open) + encoded_len(close);
    if url.len() + fixed + encoded_len(&report.text) <= MAX_URL {
        url.extend([encode(open), encode(&report.text), encode(close)]);
        return url;
    }
    let room = MAX_URL.saturating_sub(url.len() + fixed + encoded_len(CUT_NOTE));
    let mut end = 0;
    let mut used = 0;
    for (i, c) in report.text.char_indices() {
        used += encoded_char_len(c);
        if used > room {
            break;
        }
        end = i + c.len_utf8();
    }
    let kept = &report.text[..end];
    let kept = kept.rfind('\n').map_or(kept, |newline| &kept[..newline]);
    url.extend([encode(open), encode(kept), encode(close), encode(CUT_NOTE)]);
    url
}

/// Writes a report on an unhandled exception; runs on the dying thread, so it does as little as it can.
fn native_crash(crash: &NativeCrash) {
    let role = ROLE.get().copied().unwrap_or("unknown");
    let text = native_report(role, &now_text(), crash);
    if let Ok(folder) = folder() {
        let _ = save_in(&folder, unix_now(), &text);
    }
}

fn panic_message(info: &PanicHookInfo) -> String {
    let payload = info.payload();
    match (payload.downcast_ref::<&str>(), payload.downcast_ref::<String>()) {
        (Some(text), _) => (*text).to_string(),
        (_, Some(text)) => text.clone(),
        _ => "(no message)".into(),
    }
}

fn panic_report(role: &str, when: &str, message: &str, file: &str, line: u32, backtrace: &str) -> String {
    let mut backtrace = backtrace.trim_end();
    let mut cut = "";
    if backtrace.len() > MAX_BACKTRACE {
        backtrace = &backtrace[..floor_char_boundary(backtrace, MAX_BACKTRACE)];
        backtrace = backtrace.rfind('\n').map_or(backtrace, |newline| &backtrace[..newline]);
        cut = "\n(backtrace cut)";
    }
    format!(
        "Mochi {VERSION} ({role})\n{when}\npanic: {message} at {file}:{line}\n\nbacktrace:\n{backtrace}{cut}\n\n\
         {LAST_LINE}\n"
    )
}

fn native_report(role: &str, when: &str, crash: &NativeCrash) -> String {
    format!(
        "Mochi {VERSION} ({role})\n{when}\ncrash: 0x{:08X} in {}+0x{:X}\n\n{LAST_LINE}\n",
        crash.code, crash.module, crash.offset
    )
}

/// The local time as `2026-12-17 00:41`.
fn now_text() -> String {
    let t = mochi_windows::locale::now();
    format!("{:04}-{:02}-{:02} {:02}:{:02}", t.year, t.month, t.day, t.hour, t.minute)
}

fn unix_now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// Writes `crash-<secs>.txt` (or `crash-<secs>-<n>.txt` when that exists) without replacing any file.
fn save_in(folder: &Path, secs: u64, text: &str) -> io::Result<PathBuf> {
    for n in 0..100 {
        let name = if n == 0 { format!("crash-{secs}.txt") } else { format!("crash-{secs}-{n}.txt") };
        let path = folder.join(name);
        match fs::OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(mut file) => {
                file.write_all(text.as_bytes())?;
                return Ok(path);
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::new(io::ErrorKind::AlreadyExists, "too many reports in one second"))
}

/// The seconds and same-second number in a report's file name, or None for any other file.
fn report_key(name: &str) -> Option<(u64, u32)> {
    let stem = name.strip_prefix("crash-")?.strip_suffix(".txt")?;
    let (secs, n) = stem.split_once('-').unwrap_or((stem, "0"));
    Some((secs.parse().ok()?, n.parse().ok()?))
}

/// Reports with their seconds, newest first.
fn listed(folder: &Path) -> Vec<(u64, Report)> {
    let Ok(entries) = fs::read_dir(folder) else { return Vec::new() };
    let mut reports: Vec<((u64, u32), Report)> = entries
        .flatten()
        .filter_map(|entry| {
            let key = report_key(entry.file_name().to_str()?)?;
            let text = fs::read_to_string(entry.path()).ok()?;
            Some((key, read_report(entry.path(), text)))
        })
        .collect();
    reports.sort_by_key(|(key, _)| std::cmp::Reverse(*key));
    reports.into_iter().map(|((secs, _), report)| (secs, report)).collect()
}

fn read_report(path: PathBuf, text: String) -> Report {
    let first = text.lines().next().unwrap_or_default();
    let when = text.lines().nth(1).unwrap_or_default().trim().to_string();
    let summary = text
        .lines()
        .find(|line| line.starts_with("panic: ") || line.starts_with("crash: "))
        .unwrap_or(first)
        .to_string();
    Report { path, when, summary, text }
}

fn reports_in(folder: &Path) -> Vec<Report> {
    listed(folder).into_iter().map(|(_, report)| report).collect()
}

fn seen_secs(folder: &Path) -> u64 {
    fs::read_to_string(folder.join("seen")).ok().and_then(|text| text.trim().parse().ok()).unwrap_or(0)
}

fn unseen_in(folder: &Path) -> Vec<Report> {
    let seen = seen_secs(folder);
    listed(folder).into_iter().filter(|(secs, _)| *secs > seen).map(|(_, report)| report).collect()
}

fn mark_seen_in(folder: &Path) -> io::Result<()> {
    let newest = listed(folder).first().map_or(0, |(secs, _)| *secs);
    if newest > seen_secs(folder) {
        mochi_services::store::write_atomically(&folder.join("seen"), newest.to_string().as_bytes())?;
    }
    Ok(())
}

/// Deletes `path` only when it is a report directly inside `folder`.
fn delete_in(folder: &Path, path: &Path) -> io::Result<()> {
    let refuse = || io::Error::new(io::ErrorKind::InvalidInput, format!("{} is not a crash report", path.display()));
    let name = path.file_name().and_then(|n| n.to_str()).ok_or_else(refuse)?;
    report_key(name).ok_or_else(refuse)?;
    let parent = path.parent().ok_or_else(refuse)?.canonicalize()?;
    if parent != folder.canonicalize()? {
        return Err(refuse());
    }
    fs::remove_file(parent.join(name))
}

/// Percent-encodes everything but letters, digits and `-_.~`, as UTF-8 bytes.
fn encode(text: &str) -> String {
    const DIGITS: &[u8; 16] = b"0123456789ABCDEF";
    let mut encoded = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            encoded.push(byte as char);
        } else {
            encoded.extend(['%', DIGITS[usize::from(byte >> 4)] as char, DIGITS[usize::from(byte & 0xf)] as char]);
        }
    }
    encoded
}

fn encoded_char_len(c: char) -> usize {
    if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '~') { 1 } else { 3 * c.len_utf8() }
}

fn encoded_len(text: &str) -> usize {
    text.chars().map(encoded_char_len).sum()
}

fn cut_chars(text: &str, max: usize) -> &str {
    text.char_indices().nth(max).map_or(text, |(i, _)| &text[..i])
}

fn floor_char_boundary(text: &str, index: usize) -> usize {
    (0..=index.min(text.len())).rev().find(|&i| text.is_char_boundary(i)).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("mochi-fresh-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        folder
    }

    #[test]
    fn writes_reports() {
        let text =
            panic_report("shell", "2026-12-17 00:41", "index out of bounds", "bits/clock/view.rs", 42, "0: main");
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines[0], format!("Mochi {VERSION} (shell)"));
        assert_eq!(lines[1], "2026-12-17 00:41");
        assert_eq!(lines[2], "panic: index out of bounds at bits/clock/view.rs:42");
        assert!(text.contains("0: main"));
        assert_eq!(lines.last(), Some(&LAST_LINE));

        let long = "frame\n".repeat(4000);
        let cut = panic_report("tune", "now", "boom", "a.rs", 1, &long);
        assert!(cut.len() < MAX_BACKTRACE + 300 && cut.contains("(backtrace cut)"));

        let crash = NativeCrash { code: 0xC000_0005, module: "mochi.exe".into(), offset: 0x1a2b };
        let native = native_report("shell", "2026-12-17 00:41", &crash);
        assert_eq!(native.lines().nth(2), Some("crash: 0xC0000005 in mochi.exe+0x1A2B"));
    }

    #[test]
    fn lists_marks_and_deletes_reports() {
        let folder = temp_folder("crashes");
        let older = save_in(
            &folder,
            100,
            &native_report("shell", "then", &NativeCrash { code: 5, module: "ntdll.dll".into(), offset: 1 }),
        )
        .unwrap();
        let newer = save_in(&folder, 200, &panic_report("tune", "now", "boom", "a.rs", 3, "")).unwrap();
        let same_second = save_in(&folder, 200, &panic_report("tune", "now", "again", "a.rs", 4, "")).unwrap();
        assert_ne!(newer, same_second);
        fs::write(folder.join("notes.txt"), "not a report").unwrap();

        let reports = reports_in(&folder);
        assert_eq!(reports.iter().map(|r| r.path.clone()).collect::<Vec<_>>(), [same_second, newer.clone(), older]);
        assert_eq!(reports[1].when, "now");
        assert_eq!(reports[1].summary, "panic: boom at a.rs:3");
        assert_eq!(reports[2].summary, "crash: 0x00000005 in ntdll.dll+0x1");

        assert_eq!(unseen_in(&folder).len(), 3);
        mark_seen_in(&folder).unwrap();
        assert!(unseen_in(&folder).is_empty());
        save_in(&folder, 300, "Mochi\nlater\ncrash: 0x1 in a.dll+0x2\n").unwrap();
        assert_eq!(unseen_in(&folder).len(), 1);

        assert_eq!(delete_in(&folder, &folder.join("notes.txt")).unwrap_err().kind(), io::ErrorKind::InvalidInput);
        let outside = temp_folder("outside");
        fs::write(outside.join("crash-1.txt"), "x").unwrap();
        assert!(delete_in(&folder, &outside.join("crash-1.txt")).is_err());
        assert!(delete_in(&folder, &folder.join("..").join(outside.file_name().unwrap()).join("crash-1.txt")).is_err());
        assert!(outside.join("crash-1.txt").exists());
        delete_in(&folder, &newer).unwrap();
        assert!(!newer.exists());
        assert_eq!(reports_in(&folder).len(), 3);
        assert!(folder.join("notes.txt").exists());

        fs::remove_dir_all(&folder).unwrap();
        fs::remove_dir_all(&outside).unwrap();
    }

    fn report(summary: &str, text: &str) -> Report {
        Report { path: PathBuf::new(), when: String::new(), summary: summary.into(), text: text.into() }
    }

    #[test]
    fn encodes_issue_links() {
        assert_eq!(encode("a b&c=d/é~"), "a%20b%26c%3Dd%2F%C3%A9~");
        let url = issue_url(&report("panic: x", "line one\nline two"));
        assert_eq!(
            url,
            "https://github.com/barttob/mochi/issues/new?title=Crash%3A%20panic%3A%20x\
             &body=%60%60%60%0Aline%20one%0Aline%20two%0A%60%60%60%0A"
        );
    }

    #[test]
    fn cuts_long_issue_links() {
        let text: String = (0..2000).map(|i| format!("frame {i}: é\n")).collect();
        let url = issue_url(&report("panic: long", &text));
        assert!(url.len() <= MAX_URL, "{}", url.len());
        assert!(url.len() > MAX_URL - 200);
        assert!(url.ends_with(&encode(CUT_NOTE)));
        assert!(url.contains(&encode("frame 0: é\nframe 1")));
        // Cut at a line end, then closed.
        assert!(url.contains(&encode("é\n```\n")));
        assert!(!url.contains(&encode("frame 1999")));
    }
}
