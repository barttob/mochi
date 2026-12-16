//! Commands from other processes: `mochi run <command>` over the session's pipe, delivered as `Event::Command`.

use std::time::Duration;

use mochi_core::command::{Invocation, is_command};
use mochi_core::events::Event;
use mochi_windows::pipe::{self, PipeServer};

use crate::Sink;

/// How long `mochi run` waits for the shell to take its command.
const SEND_TIMEOUT: Duration = Duration::from_secs(5);

/// Takes commands on the pipe while it lives; dropping it closes the pipe and joins its thread.
pub struct CommandServer {
    _server: PipeServer,
}

/// Serves this session's command pipe. Fails when another Mochi in this session already does.
pub fn serve_commands(sink: Sink) -> mochi_windows::Result<CommandServer> {
    let server = PipeServer::start(move |line| answer(&line, |invocation| sink.send(Event::Command(invocation))))?;
    Ok(CommandServer { _server: server })
}

/// Sends `text` (a command name and optional argument) to the running shell; Ok with its reply, or the reason.
pub fn send_command(text: &str) -> Result<String, String> {
    let reply = pipe::send(&format!("run {}", text.trim()), SEND_TIMEOUT)?;
    match reply.strip_prefix("error: ") {
        Some(reason) => Err(reason.to_string()),
        None => Ok(reply),
    }
}

/// The reply to one request line; `deliver` hands a valid command on and says whether anyone took it.
fn answer(line: &str, deliver: impl FnOnce(Invocation) -> bool) -> String {
    let Some(text) = line.strip_prefix("run ").map(str::trim).filter(|t| !t.is_empty()) else {
        return "error: expected `run <command>`".into();
    };
    let invocation = Invocation::parse(text);
    if !is_command(&invocation.name) {
        return format!("error: unknown command `{}`", invocation.name);
    }
    if deliver(invocation) { "ok".into() } else { "error: Mochi is shutting down".into() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_requests() {
        let mut got = None;
        assert_eq!(answer("run media.seek 0.5", |i| got.replace(i).is_none()), "ok");
        assert_eq!(got, Some(Invocation::with_arg("media.seek", "0.5")));
        assert_eq!(answer("run  power.lock ", |_| true), "ok");
        assert_eq!(answer("run power.dance", |_| true), "error: unknown command `power.dance`");
        assert_eq!(answer("run ", |_| true), "error: expected `run <command>`");
        assert_eq!(answer("hello", |_| true), "error: expected `run <command>`");
        assert_eq!(answer("run mochi.quit", |_| false), "error: Mochi is shutting down");
    }
}
