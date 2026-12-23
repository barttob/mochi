//! Release tooling for the maintainer: the update signing key and signing a manifest.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use mochi_windows::clipboard::ClipboardWatcher;
use mochi_windows::{clipboard, crypto};

use crate::{hex, update};

/// `BCRYPT_ECCPRIVATE_BLOB` for P-256: an 8-byte header (magic, key length 32), then X, Y and the private d.
const PRIVATE_BLOB_LEN: usize = 8 + 3 * 32;

/// Makes the signing key in `%USERPROFILE%\.mochi-release\update-key.bin` (encrypted for this Windows user) unless it
/// exists, and returns the public key as 128 hex digits, to build into `update::PUBLIC_KEY`.
pub fn keygen() -> Result<String, String> {
    let path = key_path()?;
    if path.exists() {
        return Ok(hex::encode(&public_of(&load_key(&path)?)?));
    }
    let (private, public) = crypto::generate_key().map_err(|e| format!("cannot make a key: {e}"))?;
    let protected = clipboard::protect(&private).map_err(|e| format!("cannot encrypt the key: {e}"))?;
    let folder = path.parent().ok_or("the key has no folder")?;
    fs::create_dir_all(folder).map_err(|e| format!("cannot make {}: {e}", folder.display()))?;
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
        .map_err(|e| format!("cannot write {}: {e}", path.display()))?;
    file.write_all(&protected).map_err(|e| format!("cannot write {}: {e}", path.display()))?;
    Ok(hex::encode(&public))
}

/// The key as hex digits, for a PC without the key file (GitHub's release job).
const KEY_VARIABLE: &str = "MOCHI_UPDATE_KEY";

/// Puts the key on the clipboard as the hex digits `MOCHI_UPDATE_KEY` takes, kept out of clipboard histories.
pub fn copy_key() -> Result<(), String> {
    let private = load_key(&key_path()?)?;
    check_key(&private, &update::PUBLIC_KEY)?;
    ClipboardWatcher::start(|_| {})
        .and_then(|clipboard| clipboard.set_text(&hex::encode(&private), true))
        .map_err(|e| format!("cannot copy the key: {e}"))
}

/// Signs `manifest` with that key, or the one in `MOCHI_UPDATE_KEY`, writing `<manifest>.sig` next to it.
pub fn sign(manifest: &Path) -> Result<PathBuf, String> {
    let bytes = fs::read(manifest).map_err(|e| format!("cannot read {}: {e}", manifest.display()))?;
    check_manifest(&bytes)?;
    let private = match std::env::var(KEY_VARIABLE) {
        Ok(text) => parse_key(&text)?,
        Err(_) => load_key(&key_path()?)?,
    };
    check_key(&private, &update::PUBLIC_KEY)?;
    let signature = crypto::sign(&private, &bytes).map_err(|e| format!("cannot sign: {e}"))?;
    if !crypto::verify(&public_of(&private)?, &bytes, &signature) {
        return Err("the new signature does not verify; the key file may be damaged".into());
    }
    let mut path = manifest.as_os_str().to_owned();
    path.push(".sig");
    let path = PathBuf::from(path);
    fs::write(&path, hex::encode(&signature)).map_err(|e| format!("cannot write {}: {e}", path.display()))?;
    Ok(path)
}

fn key_path() -> Result<PathBuf, String> {
    let home = std::env::var_os("USERPROFILE").ok_or("USERPROFILE is not set")?;
    Ok(PathBuf::from(home).join(".mochi-release").join("update-key.bin"))
}

fn load_key(path: &Path) -> Result<Vec<u8>, String> {
    let protected =
        fs::read(path).map_err(|e| format!("cannot read {}: {e} (run `mochi release keygen`)", path.display()))?;
    clipboard::unprotect(&protected).map_err(|e| format!("cannot decrypt {}: {e}", path.display()))
}

fn parse_key(text: &str) -> Result<Vec<u8>, String> {
    let key = hex::decode::<PRIVATE_BLOB_LEN>(text.trim());
    key.map(Vec::from).ok_or_else(|| format!("{KEY_VARIABLE} is not {} hex digits", PRIVATE_BLOB_LEN * 2))
}

/// Refuses a key whose signatures installed copies of Mochi would not accept.
fn check_key(private: &[u8], trusted: &[u8; 64]) -> Result<(), String> {
    if public_of(private)? != *trusted {
        return Err("this is not the update key Mochi trusts (`update::PUBLIC_KEY`)".into());
    }
    Ok(())
}

/// The public key (X then Y) inside a P-256 private key blob.
fn public_of(private: &[u8]) -> Result<[u8; 64], String> {
    let key_length = private.get(4..8).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    if private.len() != PRIVATE_BLOB_LEN || key_length != Some(32) {
        return Err("the key file does not hold a P-256 private key".into());
    }
    let mut public = [0; 64];
    public.copy_from_slice(&private[8..72]);
    Ok(public)
}

/// Refuses to sign a file Mochi would not accept as a manifest.
fn check_manifest(bytes: &[u8]) -> Result<(), String> {
    let text = std::str::from_utf8(bytes).map_err(|_| "the manifest is not UTF-8 text")?;
    if text.starts_with('\u{feff}') {
        return Err("the manifest starts with a byte order mark; save it as UTF-8 without one".into());
    }
    update::parse_manifest(text).map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_public_key_in_the_private_blob() {
        let (private, public) = crypto::generate_key().unwrap();
        assert_eq!(public_of(&private).unwrap(), public);
        assert!(public_of(&private[1..]).is_err());
    }

    #[test]
    fn reads_the_key_from_text_and_knows_a_wrong_one() {
        let (private, public) = crypto::generate_key().unwrap();
        let text = hex::encode(&private);
        assert_eq!(parse_key(&format!("{text}\r\n")).unwrap(), private);
        assert!(parse_key("").is_err());
        assert!(parse_key(&text[2..]).is_err());
        assert_eq!(check_key(&private, &public), Ok(()));
        let (other, _) = crypto::generate_key().unwrap();
        assert!(check_key(&other, &public).is_err());
    }

    #[test]
    fn refuses_to_sign_bad_manifests() {
        let good = "version=1.0.0\nurl=https://github.com/barttob/mochi/releases/download/v1.0.0/MochiShellSetup.exe\n\
                    size=1\nsha256=00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff\nnotes=Hi\n";
        assert_eq!(check_manifest(good.as_bytes()), Ok(()));
        assert!(check_manifest(format!("\u{feff}{good}").as_bytes()).unwrap_err().contains("byte order mark"));
        assert!(check_manifest(good.replace("notes=Hi\n", "").as_bytes()).is_err());
    }
}
