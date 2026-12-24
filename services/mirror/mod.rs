//! The Mirror service: the camera's picture about 15 times a second, while the mirror is open.
//!
//! A camera takes a second to start or stop, which the interface thread must not wait for, so unlike other services
//! this one is not joined: dropping it asks its thread to stop, which switches the camera off within a frame and
//! sends nothing more. One thread at a time has the camera.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use mochi_core::events::{Event, MirrorNews, ServiceCommand};
use mochi_windows::camera::{Camera, CameraError};

use crate::{Service, Sink};

const FRAME: Duration = Duration::from_millis(66);
/// A camera without a frame for this long is in use elsewhere, or broken.
const PATIENCE: Duration = Duration::from_secs(8);

static CAMERA: Mutex<()> = Mutex::new(());

pub(crate) struct Mirror {
    stop: Arc<AtomicBool>,
}

impl Service for Mirror {
    fn command(&self, _: ServiceCommand) {}
}

impl Drop for Mirror {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
    }
}

/// `camera` is part of the camera's name, "" for the first one; `flip` shows it as a mirror does.
pub(crate) fn start(camera: String, flip: bool, sink: Sink) -> Mirror {
    let stop = Arc::new(AtomicBool::new(false));
    let stopped = stop.clone();
    // Spawning fails only when the system is out of threads; the mirror then stays empty.
    let _ = std::thread::Builder::new().name("mochi-mirror".into()).spawn(move || {
        let _camera = CAMERA.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(problem) = run(&camera, flip, &sink, &stopped)
            && !stopped.load(Ordering::Acquire)
        {
            sink.send(Event::Mirror(problem));
        }
    });
    Mirror { stop }
}

/// Sends frames until asked to stop; returns why there are none.
fn run(name: &str, flip: bool, sink: &Sink, stop: &AtomicBool) -> Option<MirrorNews> {
    if stop.load(Ordering::Acquire) {
        return None;
    }
    let camera = match Camera::start((!name.is_empty()).then_some(name)) {
        Ok(camera) => camera,
        Err(CameraError::Missing) => return Some(MirrorNews::Missing),
        Err(CameraError::Denied) => return Some(MirrorNews::Denied),
        Err(CameraError::Failed(error)) => {
            eprintln!("mochi: camera: {error}");
            return Some(MirrorNews::Failed(error.message()));
        }
    };
    let mut seen = Instant::now();
    while !stop.load(Ordering::Acquire) {
        match camera.frame(flip) {
            Ok(Some(picture)) => {
                seen = Instant::now();
                if stop.load(Ordering::Acquire) || !sink.send(Event::Mirror(MirrorNews::Frame(picture))) {
                    return None;
                }
            }
            Ok(None) if seen.elapsed() < PATIENCE => {}
            Ok(None) => return Some(MirrorNews::Failed("The camera sends no picture".into())),
            Err(error) => {
                eprintln!("mochi: camera: {error}");
                return Some(MirrorNews::Failed(error.message()));
            }
        }
        std::thread::sleep(FRAME);
    }
    None
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;

    use super::*;

    #[test]
    fn says_when_there_is_no_such_camera_unless_stopped() {
        let start = |sink| start("no camera is called this".into(), true, sink);
        let (tx, rx) = mpsc::channel();
        let mirror = start(Sink::detached(tx));
        assert_eq!(rx.recv_timeout(Duration::from_secs(20)), Ok(Event::Mirror(MirrorNews::Missing)));
        drop(mirror);

        let (tx, rx) = mpsc::channel();
        let held = CAMERA.lock().unwrap();
        drop(start(Sink::detached(tx)));
        drop(held);
        assert_eq!(rx.recv_timeout(Duration::from_secs(20)), Err(mpsc::RecvTimeoutError::Disconnected));
    }
}
