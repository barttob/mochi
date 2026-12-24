//! The two shapes of service thread: one that waits on its inbox, and one that runs a message loop for window
//! messages and WinEvent hooks. Both stop promptly when dropped and are joined before the drop returns.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use mochi_core::events::ServiceCommand;
use mochi_windows::window::{self, Waker, Window};

enum Letter<T> {
    Stop,
    Message(T),
}

/// Why a wait on an `Inbox` ended.
pub(crate) enum Wake<T> {
    /// The service is being dropped; return now.
    Stop,
    Timeout,
    Message(T),
}

/// The receiving end of a worker thread.
pub(crate) struct Inbox<T> {
    rx: Receiver<Letter<T>>,
    tx: Sender<Letter<T>>,
}

impl<T> Inbox<T> {
    /// Waits for a message, at most `timeout` (None: no limit).
    pub(crate) fn wait(&self, timeout: Option<Duration>) -> Wake<T> {
        let letter = match timeout {
            Some(timeout) => match self.rx.recv_timeout(timeout) {
                Ok(letter) => letter,
                Err(RecvTimeoutError::Timeout) => return Wake::Timeout,
                Err(RecvTimeoutError::Disconnected) => Letter::Stop,
            },
            None => self.rx.recv().unwrap_or(Letter::Stop),
        };
        match letter {
            Letter::Stop => Wake::Stop,
            Letter::Message(message) => Wake::Message(message),
        }
    }

    pub(crate) fn wait_until(&self, deadline: Instant) -> Wake<T> {
        self.wait(Some(deadline.saturating_duration_since(Instant::now())))
    }

    /// The next message already waiting, if any.
    pub(crate) fn try_next(&self) -> Option<Wake<T>> {
        match self.rx.try_recv() {
            Ok(Letter::Stop) | Err(TryRecvError::Disconnected) => Some(Wake::Stop),
            Ok(Letter::Message(message)) => Some(Wake::Message(message)),
            Err(TryRecvError::Empty) => None,
        }
    }

    /// A handle other threads (Windows callbacks) can post messages to this inbox with.
    pub(crate) fn poster(&self) -> Poster<T> {
        Poster(self.tx.clone())
    }
}

/// Posts messages to a worker's inbox from any thread.
pub(crate) struct Poster<T>(Sender<Letter<T>>);

impl<T> Clone for Poster<T> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<T> Poster<T> {
    /// Posting to a worker that has stopped does nothing.
    pub(crate) fn post(&self, message: T) {
        let _ = self.0.send(Letter::Message(message));
    }
}

/// A service thread that waits on its inbox.
pub(crate) struct Worker<T> {
    tx: Sender<Letter<T>>,
    thread: Option<JoinHandle<()>>,
}

impl<T: Send + 'static> Worker<T> {
    pub(crate) fn spawn(name: &str, run: impl FnOnce(Inbox<T>) + Send + 'static) -> Self {
        let (tx, rx) = mpsc::channel();
        let inbox = Inbox { rx, tx: tx.clone() };
        // Spawning fails only when the system is out of threads; the service then just reports nothing.
        let thread = std::thread::Builder::new().name(name.into()).spawn(move || run(inbox)).ok();
        Self { tx, thread }
    }

    pub(crate) fn post(&self, message: T) {
        let _ = self.tx.send(Letter::Message(message));
    }
}

impl<T> Worker<T> {
    /// Asks the thread to stop without waiting for it, for one that has something slow to end first.
    pub(crate) fn leave(mut self) {
        self.thread = None;
    }
}

impl<T> Drop for Worker<T> {
    fn drop(&mut self) {
        let _ = self.tx.send(Letter::Stop);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[derive(Default)]
struct LooperState {
    thread_id: AtomicU32,
    stopping: AtomicBool,
    waker: Mutex<Option<Waker>>,
}

/// A service thread running a message loop around a hidden window, for window messages and WinEvent hooks.
/// Commands arrive on the receiver given to `make`, announced by `WindowEvent::Wake` on the window.
pub(crate) struct Looper {
    state: Arc<LooperState>,
    commands: Sender<ServiceCommand>,
    thread: Option<JoinHandle<()>>,
}

impl Looper {
    /// Runs `make` on the new thread to create the hidden window and whatever must live as long as the loop
    /// (hooks, watchers); both are dropped on that thread when the loop ends. A `make` that fails ends the thread.
    pub(crate) fn spawn<G: 'static>(
        name: &str,
        make: impl FnOnce(Receiver<ServiceCommand>) -> Option<(Window, G)> + Send + 'static,
    ) -> Self {
        let state = Arc::new(LooperState::default());
        let (commands, rx) = mpsc::channel();
        let shared = state.clone();
        let thread = std::thread::Builder::new()
            .name(name.into())
            .spawn(move || {
                let Some((window, keep)) = make(rx) else { return };
                *shared.waker.lock().unwrap_or_else(|e| e.into_inner()) = Some(window.waker());
                // A command sent while `make` ran was queued before there was a window to wake.
                window.waker().wake();
                // Publish the thread id before looking at `stopping`; `drop` does the opposite, so one of the two
                // always sees the other and the loop cannot miss its quit message.
                shared.thread_id.store(window::current_thread_id(), Ordering::SeqCst);
                if !shared.stopping.load(Ordering::SeqCst) {
                    window::run_message_loop();
                }
                drop(keep);
                window.destroy();
            })
            .ok();
        Self { state, commands, thread }
    }

    pub(crate) fn command(&self, command: ServiceCommand) {
        if self.commands.send(command).is_ok()
            && let Some(waker) = *self.state.waker.lock().unwrap_or_else(|e| e.into_inner())
        {
            waker.wake();
        }
    }
}

impl Drop for Looper {
    fn drop(&mut self) {
        self.state.stopping.store(true, Ordering::SeqCst);
        let thread_id = self.state.thread_id.load(Ordering::SeqCst);
        if thread_id != 0 {
            window::quit_thread(thread_id);
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
