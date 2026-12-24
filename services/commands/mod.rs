//! Poke's two ends: the shell serves this session's pipe and hands each request to the interface thread as
//! `Event::Poke`; `ask` is the client other processes use (`mochi run`, `mochi flavour`, the installer).

use std::sync::mpsc::RecvTimeoutError;
use std::time::Duration;

use mochi_core::events::Event;
use mochi_core::poke::{self, Answer, Reply, Request};
use mochi_windows::pipe::{self, PipeServer};

use crate::Sink;

/// How long the interface thread may take over a request, such as starting an app that is slow to start.
const ANSWER_TIMEOUT: Duration = Duration::from_secs(10);
/// How long `ask` waits: longer, so the shell's own reason for a late answer arrives.
const ASK_TIMEOUT: Duration = Duration::from_secs(12);

/// Takes requests on the pipe while it lives; dropping it closes the pipe and joins its thread.
pub struct CommandServer {
    _server: PipeServer,
}

/// Serves this session's command pipe. Fails when another Mochi in this session already does.
pub fn serve_commands(sink: Sink) -> mochi_windows::Result<CommandServer> {
    let server =
        PipeServer::start(move |line| poke::reply_line(&answer(&line, ANSWER_TIMEOUT, |event| sink.send(event))))?;
    Ok(CommandServer { _server: server })
}

/// Asks the running shell and waits for what came of it.
pub fn ask(request: &Request) -> Reply {
    poke::read_reply(&pipe::send(&request.to_string(), ASK_TIMEOUT)?)
}

/// Answers one request line; `deliver` hands the request to the interface thread and says whether it is there.
fn answer(line: &str, timeout: Duration, deliver: impl FnOnce(Event) -> bool) -> Reply {
    let request = Request::parse(line)?;
    // The interface thread stops once it has quit, so that answer does not wait for it.
    let quits = matches!(&request, Request::Run(invocation) if invocation.name == "mochi.quit");
    let (answer, answered) = Answer::channel();
    if !deliver(Event::Poke(request, answer)) {
        return Err("Mochi is shutting down".into());
    }
    if quits {
        return Ok(Vec::new());
    }
    answered.recv_timeout(timeout).unwrap_or_else(|error| {
        Err(match error {
            RecvTimeoutError::Timeout => "Mochi is busy and has not finished this yet",
            RecvTimeoutError::Disconnected => "Mochi is shutting down",
        }
        .into())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use mochi_core::command::Invocation;

    const SHORT: Duration = Duration::from_millis(20);

    #[test]
    fn passes_on_what_the_interface_thread_says() {
        let reply = answer("run media.seek 0.5", SHORT, |event| {
            let Event::Poke(request, answer) = event else { panic!("{event:?}") };
            assert_eq!(request, Request::Run(Invocation::with_arg("media.seek", "0.5")));
            answer.send(Err("nothing plays".into()));
            true
        });
        assert_eq!(reply, Err("nothing plays".into()));
    }

    #[test]
    fn unknown_commands_never_reach_the_interface_thread() {
        assert!(answer("run power.dance", SHORT, |_| panic!("delivered")).is_err());
    }

    #[test]
    fn never_waits_for_an_answer_that_cannot_come() {
        let mut kept = None;
        let busy = answer("run power.lock", SHORT, |event| kept.replace(event).is_none());
        assert!(busy.unwrap_err().contains("busy"));
        // Dropped with the interface thread's queue.
        let long = Duration::from_secs(60);
        assert_eq!(answer("flavours", long, |_| true), Err("Mochi is shutting down".into()));
        assert_eq!(answer("flavours", long, |_| false), Err("Mochi is shutting down".into()));
        assert_eq!(answer("run mochi.quit", long, |event| kept.replace(event).is_some()), Ok(Vec::new()));
    }
}
