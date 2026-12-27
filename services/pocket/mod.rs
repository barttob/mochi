//! The Pocket service: named pockets of files, text and links, kept in `pocket.txt` in the state folder.
//!
//! Dropped data is saved as files of Pocket's own in `pocket\` beside it; those are the only files Pocket ever
//! deletes. The thread sleeps until a command arrives; every change is written at once and reported with
//! `Event::Pocket`, and again once small pictures of the newest picture files are read.

mod pockets;

use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};

use mochi_core::events::{Event, PictureFile, PocketKind, PocketState, ServiceCommand};
use mochi_core::pictures::is_picture;
use mochi_windows::dragdrop;

use crate::store;
use crate::thumbs::Thumbs;
use crate::worker::{Inbox, Wake, Worker};
use crate::{Service, Sink};
use pockets::Pockets;

/// How many picture files get a small picture.
const PICTURES: usize = 2;

pub(crate) struct Pocket(Worker<ServiceCommand>);

impl Service for Pocket {
    fn command(&self, command: ServiceCommand) {
        self.0.post(command);
    }
}

pub(crate) fn start(sink: Sink) -> Pocket {
    Pocket(Worker::spawn("mochi-pocket", move |inbox| run(&inbox, &sink)))
}

fn run(inbox: &Inbox<ServiceCommand>, sink: &Sink) {
    let mut path = match store::state_dir() {
        Ok(dir) => Some(dir.join("pocket.txt")),
        Err(error) => {
            eprintln!("mochi: no state folder for the pocket: {error}");
            None
        }
    };
    let mut pockets = store::load(&mut path, |path| pockets::load(path, Some(path.with_file_name("pocket"))))
        .unwrap_or_else(|| Pockets::new(None));
    let mut thumbs = Thumbs::default();
    if !report(pockets.state(), &mut thumbs, sink) {
        return;
    }
    loop {
        let command = match inbox.wait(None) {
            Wake::Stop => return,
            Wake::Timeout => continue,
            Wake::Message(command) => command,
        };
        let changed = match command {
            ServiceCommand::PocketAdd(items) => pockets.add(items),
            ServiceCommand::PocketPaste => match dragdrop::read_clipboard() {
                Ok(items) if items.is_empty() => {
                    eprintln!("mochi: nothing on the clipboard to put in the pocket");
                    false
                }
                Ok(items) => pockets.add(items),
                Err(error) => {
                    eprintln!("mochi: cannot read the clipboard: {error}");
                    false
                }
            },
            ServiceCommand::PocketCopy(id) => {
                let changed = pockets.refresh();
                if let Some(items) = pockets.copy(id)
                    && let Err(error) = dragdrop::write_clipboard(&items, pockets.moves())
                {
                    eprintln!("mochi: cannot put the pocket on the clipboard: {error}");
                }
                changed
            }
            ServiceCommand::PocketRemove(id) => pockets.remove(id),
            ServiceCommand::PocketClear => pockets.clear(),
            ServiceCommand::PocketMoves(moves) => pockets.set_moves(moves),
            ServiceCommand::PocketNew(name) => pockets.new_pocket(&name),
            ServiceCommand::PocketSwitch(name) => pockets.switch(&name),
            ServiceCommand::PocketRename(name) => pockets.rename(&name),
            ServiceCommand::PocketDelete => pockets.delete(),
            ServiceCommand::PocketDragged(ids, effect) => pockets.dragged(&ids, effect),
            ServiceCommand::Refresh => pockets.refresh(),
            // Other services' commands never come here.
            _ => false,
        };
        if !changed {
            continue;
        }
        if let Some(path) = &path
            && let Err(error) = pockets.save(path)
        {
            eprintln!("mochi: cannot save the pocket: {error}");
        }
        if !report(pockets.state(), &mut thumbs, sink) {
            return;
        }
    }
}

/// Sends `state` at once, and again if there were pictures to read. False when nobody listens any more.
fn report(mut state: PocketState, thumbs: &mut Thumbs, sink: &Sink) -> bool {
    let files = state.items.iter().filter(|item| item.kind == PocketKind::File && !item.missing);
    let pictures = files.filter(|item| is_picture(&item.value)).map(|item| PathBuf::from(&item.value));
    let paths: Vec<PathBuf> = pictures.filter(|path| on_this_pc(path)).take(PICTURES).collect();
    show(&mut state, thumbs.known(&paths));
    if !sink.send(Event::Pocket(state.clone())) {
        return false;
    }
    let sent = state.clone();
    show(&mut state, thumbs.read(&paths));
    state == sent || sink.send(Event::Pocket(state))
}

fn show(state: &mut PocketState, files: Vec<PictureFile>) {
    for file in files {
        for item in state.items.iter_mut().filter(|item| item.value == file.path) {
            item.picture.clone_from(&file.picture);
        }
    }
}

/// Whether reading a file does not make a cloud drive download it first.
fn on_this_pc(path: &Path) -> bool {
    const OFFLINE: u32 = 0x1000;
    const RECALL_ON_DATA_ACCESS: u32 = 0x40_0000;
    path.metadata().is_ok_and(|data| data.file_attributes() & (OFFLINE | RECALL_ON_DATA_ACCESS) == 0)
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;

    use mochi_core::events::PocketItem;

    use super::*;

    #[test]
    fn the_newest_pictures_follow_the_list_and_are_read_once() {
        let dir = std::env::temp_dir().join(format!("mochi-pocket-pictures-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for name in ["a.bmp", "b.bmp", "c.bmp"] {
            std::fs::write(dir.join(name), crate::thumbs::tests::bmp(0, 0, 200)).unwrap();
        }
        std::fs::write(dir.join("notes.txt"), "hello").unwrap();
        let names = ["notes.txt", "a.bmp", "gone.bmp", "b.bmp", "c.bmp"];
        let items = names.iter().zip(1..).map(|(name, id)| PocketItem {
            id,
            kind: PocketKind::File,
            value: dir.join(name).to_string_lossy().into_owned(),
            missing: *name == "gone.bmp",
            saved: false,
            picture: None,
        });
        let state = PocketState { items: items.collect(), ..PocketState::default() };
        let (tx, rx) = mpsc::channel();
        let (sink, mut thumbs) = (Sink::detached(tx), Thumbs::default());
        let mut sent = || -> Vec<Vec<bool>> {
            assert!(report(state.clone(), &mut thumbs, &sink));
            let states = rx.try_iter().map(|event| match event {
                Event::Pocket(state) => state.items.iter().map(|item| item.picture.is_some()).collect(),
                other => panic!("{other:?}"),
            });
            states.collect()
        };
        let both = vec![false, true, false, true, false];
        assert_eq!(sent(), [vec![false; 5], both.clone()], "the list does not wait for its pictures");
        assert_eq!(sent(), [both], "known pictures come with it");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
