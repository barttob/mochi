//! Small squares of picture files, each read once until its file changes.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use mochi_core::events::{Picture, PictureFile};
use mochi_windows::pictures;

/// Pixels each way: enough for a third of an open look at 200%.
const SIDE: u32 = 208;
/// Larger files are not read, bytes.
const MOST: u64 = 64 << 20;

/// None as the picture: the file cannot be shown.
#[derive(Default)]
pub(crate) struct Thumbs(HashMap<PathBuf, (SystemTime, Option<Picture>)>);

impl Thumbs {
    /// The picture files at `paths` with those pictures already read.
    pub(crate) fn known(&self, paths: &[PathBuf]) -> Vec<PictureFile> {
        paths.iter().map(|path| file(path, self.0.get(path).and_then(|(_, picture)| picture.clone()))).collect()
    }

    /// The picture files at `paths`, reading what is new or changed, and forgetting every other.
    pub(crate) fn read(&mut self, paths: &[PathBuf]) -> Vec<PictureFile> {
        self.0.retain(|path, _| paths.contains(path));
        for path in paths {
            let Ok(data) = fs::metadata(path) else {
                self.0.remove(path);
                continue;
            };
            let modified = data.modified().unwrap_or(SystemTime::UNIX_EPOCH);
            if self.0.get(path).is_some_and(|(known, _)| *known == modified) {
                continue;
            }
            let bytes = (data.len() <= MOST).then(|| fs::read(path).ok()).flatten();
            let picture = bytes.and_then(|bytes| pictures::square(&bytes, SIDE).ok());
            self.0.insert(path.clone(), (modified, picture));
        }
        self.known(paths)
    }
}

pub(crate) fn file(path: &Path, picture: Option<Picture>) -> PictureFile {
    let name = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    PictureFile { path: path.to_string_lossy().into_owned(), name, picture }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A one-pixel BMP file of this colour.
    pub(crate) fn bmp(blue: u8, green: u8, red: u8) -> Vec<u8> {
        let mut out = b"BM".to_vec();
        for word in [58u32, 0, 54, 40, 1, 1, 1 | 24 << 16, 0, 4, 0, 0, 0, 0] {
            out.extend(word.to_le_bytes());
        }
        out.extend([blue, green, red, 0]);
        out
    }

    #[test]
    fn reads_a_picture_again_only_when_its_file_changed() {
        let dir = std::env::temp_dir().join(format!("mochi-thumbs-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let (red, text) = (dir.join("red.bmp"), dir.join("not a picture.png"));
        fs::write(&red, bmp(0, 0, 200)).unwrap();
        fs::write(&text, "hello").unwrap();
        let paths = [red.clone(), text.clone(), dir.join("gone.png")];
        let mut thumbs = Thumbs::default();
        assert!(thumbs.known(&paths).iter().all(|file| file.picture.is_none()));
        let read = thumbs.read(&paths);
        assert_eq!(read[0].picture.as_ref().unwrap().pixels(), [0, 0, 200, 255]);
        assert_eq!((read[1].name.as_str(), &read[1].picture), ("not a picture", &None));
        assert_eq!(thumbs.known(&paths), read);

        fs::write(&red, bmp(200, 0, 0)).unwrap();
        let later = SystemTime::now() + std::time::Duration::from_secs(5);
        fs::File::options().write(true).open(&red).unwrap().set_modified(later).unwrap();
        assert_eq!(thumbs.read(&paths)[0].picture.as_ref().unwrap().pixels(), [200, 0, 0, 255]);
        thumbs.read(&[text]);
        assert!(!thumbs.0.contains_key(&red), "pictures out of sight are let go");
        fs::remove_dir_all(&dir).unwrap();
    }
}
