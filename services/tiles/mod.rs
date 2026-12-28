//! The Tiles service: the workspaces of Mochi Tiles, for the Workspaces Bit. Tiles writes its `status.json` whenever a
//! workspace or the window in front on one changes, which wakes this; the answer to what there is now comes from its pipe.

use std::path::PathBuf;
use std::time::Duration;

use mochi_core::events::{Event, ServiceCommand};
use mochi_windows::filewatch::FileWatch;
use mochi_windows::tiles;
use mochi_windows::toplevel::WindowId;

use crate::windows::Wardrobe;
use crate::worker::{Inbox, Wake, Worker};
use crate::{Service, Sink};

/// How soon to ask again when Tiles is there but does not answer; twice as long each time, up to `LOOK`.
const AGAIN: Duration = Duration::from_secs(1);
/// How often to look for Tiles' folder, which there is from its first start on.
const LOOK: Duration = Duration::from_secs(60);

pub(crate) struct Tiles(Worker<()>);

impl Service for Tiles {
    fn command(&self, command: ServiceCommand) {
        if command == ServiceCommand::Refresh {
            self.0.post(());
        }
    }
}

pub(crate) fn start(sink: Sink) -> Tiles {
    Tiles(Worker::spawn("mochi-workspaces", move |inbox| run(&sink, &inbox)))
}

fn run(sink: &Sink, inbox: &Inbox<()>) {
    let file =
        std::env::var_os("LOCALAPPDATA").map(|local| PathBuf::from(local).join("MochiTiles").join("status.json"));
    let mut watch = None;
    let mut sent = None;
    let mut again = AGAIN;
    let mut wardrobe = Wardrobe::default();
    loop {
        if watch.is_none()
            && let Some(file) = &file
        {
            let changed = inbox.poster();
            watch = FileWatch::start(file, move || changed.post(())).ok();
        }
        let now = tiles::state();
        let wait = match now {
            // One that is busy for a moment still has the workspaces it had.
            Err(_) => {
                let wait = again;
                again = LOOK.min(again * 2);
                Some(wait)
            }
            Ok(mut now) => {
                again = AGAIN;
                let workspaces = now.iter_mut().flat_map(|tiles| &mut tiles.workspaces);
                let mut known = Vec::new();
                for workspace in workspaces {
                    workspace.icon = workspace.windows.iter().find_map(|id| wardrobe.icon(WindowId::from_raw(*id)));
                    known.extend_from_slice(&workspace.windows);
                }
                wardrobe.keep_only(&known);
                if sent.as_ref() != Some(&now) {
                    sink.send(Event::Tiles(now.clone()));
                    sent = Some(now);
                }
                watch.is_none().then_some(LOOK)
            }
        };
        match inbox.wait(wait) {
            Wake::Stop => return,
            Wake::Timeout | Wake::Message(()) => {}
        }
    }
}
