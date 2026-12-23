//! Signed updates: a manifest and its signature from the latest GitHub release, checked against the public key built
//! into Mochi, and a download whose size and SHA-256 must match the manifest.

use std::cmp::Ordering;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use mochi_services::store::{state_dir, write_atomically};
use mochi_windows::{crypto, http};

use crate::{DETACHED_PROCESS, REPO, VERSION, hex};

/// The latest release's manifest; its signature is at the same address plus `.sig`.
const FEED: &str = "https://github.com/barttob/mochi/releases/latest/download/mochi-update.txt";

/// Every setup program an update may download comes from this repository's releases.
const DOWNLOADS: &str = "https://github.com/barttob/mochi/releases/download/";

/// The release signing key's public half (X then Y), from `mochi release keygen`. All zeros: this build cannot
/// check updates.
pub const PUBLIC_KEY: [u8; 64] = [
    0xba, 0xef, 0x6f, 0x07, 0x14, 0x79, 0xcd, 0x8a, 0x6b, 0x33, 0xa9, 0xcd, 0xc5, 0x15, 0x2a, 0x14, 0x81, 0x7d, 0x99,
    0x38, 0x39, 0x10, 0x68, 0x39, 0xdb, 0x10, 0x9e, 0xf9, 0x62, 0x99, 0xf3, 0x47, 0xba, 0x41, 0x18, 0x76, 0x89, 0x26,
    0x42, 0x62, 0xd8, 0xe9, 0xc4, 0x33, 0x98, 0xa1, 0x0b, 0x9d, 0x18, 0x77, 0xc1, 0x8f, 0xbb, 0xe8, 0x52, 0x45, 0x62,
    0x53, 0x5a, 0x81, 0x18, 0x5f, 0x11, 0x7f,
];

const CHECK_TIMEOUT: Duration = Duration::from_secs(20);
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(5 * 60);

/// How often a daily check runs.
const DAY_SECS: u64 = 24 * 60 * 60;

/// What the latest release offers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Manifest {
    pub version: String,
    /// The setup program to download.
    pub url: String,
    pub size: u64,
    pub sha256: [u8; 32],
    /// One paragraph about what changed.
    pub notes: String,
}

/// The page with this build's release notes, or every release for a preview, which has none of its own.
pub fn notes_url() -> String {
    notes_url_of(VERSION)
}

fn notes_url_of(version: &str) -> String {
    let releases = format!("https://github.com/{REPO}/releases");
    if version.contains('-') { releases } else { format!("{releases}/tag/v{version}") }
}

/// Fetches and verifies the latest release's manifest; Some when it is newer than this build. Blocks for up to
/// about 20 s: call it off the interface thread.
pub fn check() -> Result<Option<Manifest>, String> {
    if PUBLIC_KEY == [0; 64] {
        return Err("this build has no update key".into());
    }
    let fetch = |url: &str| {
        http::get(url, CHECK_TIMEOUT)
            .map_err(|e| format!("cannot get the latest release from github.com/{REPO} ({})", e.trim_end_matches('.')))
    };
    let manifest = fetch(FEED)?;
    let signature = fetch(&format!("{FEED}.sig"))?;
    let manifest = verify_with(&PUBLIC_KEY, manifest.as_bytes(), &signature)?;
    Ok(is_newer(&manifest.version, VERSION).then_some(manifest))
}

/// Downloads the setup program the manifest names into `%LOCALAPPDATA%\MochiShell\update`, checks its size and
/// SHA-256, and returns its path. Blocks: call it off the interface thread.
pub fn download(manifest: &Manifest) -> Result<PathBuf, String> {
    check_url(&manifest.url)?;
    let bytes = http::get_bytes(&manifest.url, DOWNLOAD_TIMEOUT)?;
    check_download(manifest, &bytes)?;
    let folder = state_dir().map_err(|e| e.to_string())?.join("update");
    std::fs::create_dir_all(&folder).map_err(|e| format!("cannot make {}: {e}", folder.display()))?;
    let path = folder.join(setup_name(&manifest.version)?);
    write_atomically(&path, &bytes).map_err(|e| format!("cannot save {}: {e}", path.display()))?;
    Ok(path)
}

/// Starts the downloaded setup program to replace this installation (`install --update`), which quits the running
/// shell, installs, and starts it again.
pub fn launch(setup: &Path) -> Result<(), String> {
    Command::new(setup)
        .args(["install", "--update"])
        .creation_flags(DETACHED_PROCESS)
        .spawn()
        .map(drop)
        .map_err(|e| format!("cannot start {}: {e}", setup.display()))
}

/// Whether a daily check is due (none in the last 24 hours), and remembering that one ran.
pub fn due() -> bool {
    let last = check_file().ok().and_then(|path| std::fs::read_to_string(path).ok());
    is_due(last.as_deref().and_then(|text| text.trim().parse().ok()), unix_now())
}

pub fn record_check() {
    if let Ok(path) = check_file() {
        let _ = write_atomically(&path, unix_now().to_string().as_bytes());
    }
}

fn check_file() -> std::io::Result<PathBuf> {
    Ok(state_dir()?.join("fresh-check.txt"))
}

fn unix_now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// Due when no check is recorded, the last one is a day old, or the clock went back past it.
fn is_due(last: Option<u64>, now: u64) -> bool {
    last.is_none_or(|last| now < last || now - last >= DAY_SECS)
}

/// The manifest, when `signature` (128 hex digits, r then s) signs its exact bytes for `key`.
fn verify_with(key: &[u8; 64], manifest: &[u8], signature: &str) -> Result<Manifest, String> {
    let signature = hex::decode::<64>(signature.trim()).ok_or("the update signature is not 128 hex digits")?;
    if !crypto::verify(key, manifest, &signature) {
        return Err("the update manifest's signature does not match this build's key".into());
    }
    let text = std::str::from_utf8(manifest).map_err(|_| "the update manifest is not UTF-8 text")?;
    parse_manifest(text)
}

/// Reads `key=value` lines; unknown keys are ignored and every known key is required.
pub(crate) fn parse_manifest(text: &str) -> Result<Manifest, String> {
    let (mut version, mut url, mut size, mut sha256, mut notes) = (None, None, None, None, None);
    for line in text.lines() {
        let Some((key, value)) = line.split_once('=') else { continue };
        let value = value.trim();
        match key.trim() {
            "version" => version = Some(value),
            "url" => url = Some(value),
            "size" => size = Some(value),
            "sha256" => sha256 = Some(value),
            "notes" => notes = Some(value),
            _ => {}
        }
    }
    let missing = |key: &str| format!("the update manifest has no `{key}`");
    let version = version.ok_or_else(|| missing("version"))?;
    if parse_version(version).is_none() {
        return Err(format!("the update manifest's version `{version}` is not a version number"));
    }
    let url = url.ok_or_else(|| missing("url"))?;
    check_url(url)?;
    let size = size.ok_or_else(|| missing("size"))?;
    let size = size.parse().map_err(|_| format!("the update manifest's size `{size}` is not a number"))?;
    let sha256 = sha256.ok_or_else(|| missing("sha256"))?;
    let sha256 = hex::decode::<32>(sha256).ok_or("the update manifest's sha256 is not 64 hex digits")?;
    let notes = notes.ok_or_else(|| missing("notes"))?;
    Ok(Manifest { version: version.into(), url: url.into(), size, sha256, notes: notes.into() })
}

/// Refuses any download that is not one of this repository's release files.
fn check_url(url: &str) -> Result<(), String> {
    match url.strip_prefix(DOWNLOADS) {
        Some(rest) if !rest.is_empty() => Ok(()),
        _ => Err(format!("the update comes from an unexpected address: {url}")),
    }
}

fn check_download(manifest: &Manifest, bytes: &[u8]) -> Result<(), String> {
    if bytes.len() as u64 != manifest.size {
        return Err(format!("the download has {} bytes, not the {} the manifest names", bytes.len(), manifest.size));
    }
    if crypto::sha256(bytes) != manifest.sha256 {
        return Err("the download's SHA-256 does not match the manifest".into());
    }
    Ok(())
}

/// `MochiShellSetup-<version>.exe`; the version was checked to be safe in a file name.
fn setup_name(version: &str) -> Result<String, String> {
    parse_version(version).ok_or_else(|| format!("`{version}` is not a version number"))?;
    Ok(format!("MochiShellSetup-{version}.exe"))
}

/// Dotted numbers with an optional `-suffix` of letters, digits, dots and dashes.
fn parse_version(text: &str) -> Option<(Vec<u64>, Option<&str>)> {
    let (numbers, suffix) = match text.split_once('-') {
        Some((numbers, suffix)) => (numbers, Some(suffix)),
        None => (text, None),
    };
    if suffix.is_some_and(|s| s.is_empty() || !s.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')) {
        return None;
    }
    let numbers = numbers
        .split('.')
        .map(|part| if part.bytes().all(|b| b.is_ascii_digit()) { part.parse().ok() } else { None })
        .collect::<Option<Vec<u64>>>()?;
    Some((numbers, suffix))
}

/// Orders versions by their numbers (missing parts count as 0); a `-suffix` sorts before the plain version.
fn compare_versions(a: &str, b: &str) -> Option<Ordering> {
    let ((a_numbers, a_suffix), (b_numbers, b_suffix)) = (parse_version(a)?, parse_version(b)?);
    let length = a_numbers.len().max(b_numbers.len());
    let part = |numbers: &[u64], i: usize| numbers.get(i).copied().unwrap_or(0);
    let numbers = (0..length).map(|i| part(&a_numbers, i).cmp(&part(&b_numbers, i))).find(|o| o.is_ne());
    Some(numbers.unwrap_or_else(|| match (a_suffix, b_suffix) {
        (None, None) => Ordering::Equal,
        (None, Some(_)) => Ordering::Greater,
        (Some(_), None) => Ordering::Less,
        (Some(a), Some(b)) => a.cmp(b),
    }))
}

fn is_newer(candidate: &str, current: &str) -> bool {
    compare_versions(candidate, current) == Some(Ordering::Greater)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHA: &str = "00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff";

    fn manifest_text() -> String {
        format!(
            "version=0.2.0\r\nurl=https://github.com/barttob/mochi/releases/download/v0.2.0/MochiShellSetup.exe\n\
             size=1234\nsha256={SHA}\nchannel=stable\nnotes=Faster Blob = happier.\n"
        )
    }

    #[test]
    fn parses_manifests() {
        let manifest = parse_manifest(&manifest_text()).unwrap();
        assert_eq!(manifest.version, "0.2.0");
        assert_eq!(manifest.url, "https://github.com/barttob/mochi/releases/download/v0.2.0/MochiShellSetup.exe");
        assert_eq!(manifest.size, 1234);
        assert_eq!(hex::encode(&manifest.sha256), SHA);
        assert_eq!(manifest.notes, "Faster Blob = happier.");
    }

    #[test]
    fn refuses_broken_manifests() {
        let text = manifest_text();
        for key in ["version", "url", "size", "sha256", "notes"] {
            let without: String = text.lines().filter(|l| !l.starts_with(key)).map(|l| format!("{l}\n")).collect();
            assert_eq!(parse_manifest(&without).unwrap_err(), format!("the update manifest has no `{key}`"));
        }
        let broken = |from: &str, to: &str| parse_manifest(&text.replace(from, to)).unwrap_err();
        assert!(broken("size=1234", "size=big").contains("not a number"));
        assert!(broken(SHA, &SHA[2..]).contains("64 hex digits"));
        assert!(broken("version=0.2.0", "version=two").contains("not a version number"));
        assert!(broken("version=0.2.0", "version=0.2.0-../../x").contains("not a version number"));
    }

    #[test]
    fn refuses_other_addresses() {
        let text = manifest_text();
        for url in [
            "https://github.com/barttob/mochi-evil/releases/download/x.exe",
            "http://github.com/barttob/mochi/releases/download/v0.2.0/MochiShellSetup.exe",
            "https://example.com/barttob/mochi/releases/download/x.exe",
            "https://github.com/barttob/mochi/releases/download/",
        ] {
            let other =
                text.replace("https://github.com/barttob/mochi/releases/download/v0.2.0/MochiShellSetup.exe", url);
            assert!(parse_manifest(&other).unwrap_err().contains("unexpected address"), "{url}");
        }
    }

    #[test]
    fn orders_versions() {
        assert!(is_newer("0.2.0", "0.1.9"));
        assert!(is_newer("0.10.0", "0.9.0"));
        assert!(is_newer("1.0", "0.99.99"));
        assert!(is_newer("0.2.0", "0.2.0-beta.1"));
        assert!(is_newer("0.2.0-beta.2", "0.2.0-beta.1"));
        assert!(is_newer("0.2.1-beta", "0.2.0"));
        assert!(!is_newer("0.2.0-beta", "0.2.0"));
        assert!(!is_newer("0.2.0", "0.2.0"));
        assert!(!is_newer("0.2", "0.2.0"));
        assert!(!is_newer("0.1.0", "0.2.0"));
        assert!(!is_newer("v0.3", "0.2.0"));
        assert!(!is_newer("0..3", "0.2.0"));
    }

    #[test]
    fn links_to_release_notes() {
        assert_eq!(notes_url_of("0.1.1"), "https://github.com/barttob/mochi/releases/tag/v0.1.1");
        assert_eq!(notes_url_of("0.1.2-preview.30"), "https://github.com/barttob/mochi/releases");
    }

    #[test]
    fn verifies_signatures() {
        let (private, public) = crypto::generate_key().unwrap();
        let text = manifest_text();
        let signature = hex::encode(&crypto::sign(&private, text.as_bytes()).unwrap());
        assert_eq!(verify_with(&public, text.as_bytes(), &format!("{signature}\n")).unwrap().version, "0.2.0");

        let tampered = text.replace("size=1234", "size=1235");
        assert!(verify_with(&public, tampered.as_bytes(), &signature).unwrap_err().contains("does not match"));

        let (_, other) = crypto::generate_key().unwrap();
        assert!(verify_with(&other, text.as_bytes(), &signature).unwrap_err().contains("does not match"));

        assert!(verify_with(&public, text.as_bytes(), &signature[2..]).unwrap_err().contains("128 hex digits"));
    }

    #[test]
    fn checks_downloads() {
        let bytes = b"setup program".to_vec();
        let mut manifest = parse_manifest(&manifest_text()).unwrap();
        manifest.size = bytes.len() as u64;
        manifest.sha256 = crypto::sha256(&bytes);
        assert_eq!(check_download(&manifest, &bytes), Ok(()));
        assert!(check_download(&manifest, b"setup programs").unwrap_err().contains("bytes"));
        assert!(check_download(&manifest, b"setup Program").unwrap_err().contains("SHA-256"));
        assert_eq!(setup_name("0.2.0-rc.1").unwrap(), "MochiShellSetup-0.2.0-rc.1.exe");
        assert!(setup_name("0.2.0\\..\\x").is_err());
    }

    #[test]
    fn checks_daily() {
        assert!(is_due(None, 1000));
        assert!(!is_due(Some(1000), 1000 + DAY_SECS - 1));
        assert!(is_due(Some(1000), 1000 + DAY_SECS));
        assert!(is_due(Some(5000), 1000));
    }
}
