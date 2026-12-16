//! The Pocket service: named pockets of files, text and links, kept in `pocket.txt` in the state folder.
//!
//! Dropped data is saved as files of Pocket's own in `pocket\` beside it; those are the only files Pocket ever
//! deletes. The thread sleeps until a command arrives; every change is written at once and reported with
//! `Event::Pocket`.

mod copies;
mod pockets;

use mochi_core::events::{Event, ServiceCommand};
use mochi_windows::dragdrop;

use crate::store;
use crate::worker::{Inbox, Wake, Worker};
use crate::{Service, Sink};
use pockets::Pockets;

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
    let (path, folder) = match store::state_dir() {
        Ok(dir) => (Some(dir.join("pocket.txt")), Some(dir.join("pocket"))),
        Err(error) => {
            eprintln!("mochi: no state folder for the pocket: {error}");
            (None, None)
        }
    };
    let mut pockets = match &path {
        Some(path) => pockets::load(path, folder.clone()).unwrap_or_else(|error| {
            eprintln!("mochi: cannot read the pocket: {error}");
            Pockets::new(folder)
        }),
        None => Pockets::new(folder),
    };
    if !sink.send(Event::Pocket(pockets.state())) {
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
            && let Err(error) = store::write_atomically(path, pockets.to_text().as_bytes())
        {
            eprintln!("mochi: cannot save the pocket: {error}");
        }
        if !sink.send(Event::Pocket(pockets.state())) {
            return;
        }
    }
}
