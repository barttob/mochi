//! Provider-owned browser logins and short-lived Codex app-server requests. No credentials enter Mochi.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::windows::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use mochi_core::events::{AiConnection, Subscription};
use mochi_core::json::{self, Json};

use super::{number, window};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn command(name: &str) -> io::Result<Command> {
    // Never let Windows search the shell's working directory for a login executable.
    let path = std::env::var_os("PATH").ok_or(io::ErrorKind::NotFound)?;
    let exe = std::env::split_paths(&path)
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join(name))
        .find(|path| path.is_file())
        .ok_or(io::ErrorKind::NotFound)?;
    let mut command = Command::new(exe);
    command.creation_flags(CREATE_NO_WINDOW).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    if let Some(home) = std::env::home_dir() {
        command.current_dir(home);
    }
    Ok(command)
}

struct Process(Child);

impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

pub(super) struct Login {
    process: Process,
    deadline: Instant,
}

impl Login {
    pub fn codex() -> Result<Self, AiConnection> {
        Self::start("codex.exe", &["login"])
    }

    pub fn claude() -> Result<Self, AiConnection> {
        Self::start("claude.exe", &["auth", "login", "--claudeai"])
    }

    fn start(name: &str, args: &[&str]) -> Result<Self, AiConnection> {
        let mut cli = command(name).map_err(|_| AiConnection::MissingCli)?;
        let child = cli.args(args).spawn().map_err(|_| AiConnection::LoginFailed)?;
        Ok(Self { process: Process(child), deadline: Instant::now() + Duration::from_secs(300) })
    }

    pub fn poll(&mut self) -> Option<AiConnection> {
        match self.process.0.try_wait() {
            Ok(None) if Instant::now() < self.deadline => None,
            Ok(Some(status)) if status.success() => Some(AiConnection::SignedIn),
            _ => Some(AiConnection::LoginFailed),
        }
    }
}

pub(super) struct Check {
    process: Process,
    reader: JoinHandle<Option<Subscription>>,
    deadline: Instant,
}

impl Check {
    pub fn start() -> Result<Self, AiConnection> {
        let mut cli = command("codex.exe").map_err(|_| AiConnection::MissingCli)?;
        let child = cli
            .args(["app-server", "--listen", "stdio://"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .map_err(|_| AiConnection::RefreshFailed)?;
        let mut process = Process(child);
        let input = process.0.stdin.take().unwrap();
        let output = process.0.stdout.take().unwrap();
        let reader = thread::Builder::new()
            .name("mochi-codex".into())
            .spawn(move || request(output, input))
            .map_err(|_| AiConnection::RefreshFailed)?;
        Ok(Self { process, reader, deadline: Instant::now() + Duration::from_secs(30) })
    }

    pub fn finished(&self) -> bool {
        self.reader.is_finished() || Instant::now() >= self.deadline
    }

    pub fn result(self) -> Option<Subscription> {
        drop(self.process);
        self.reader.join().ok().flatten()
    }
}

fn request(output: impl Read, mut input: impl Write) -> Option<Subscription> {
    let mut lines = BufReader::new(output.take(1024 * 1024)).lines();
    let mut response = |id: u32| {
        for line in lines.by_ref() {
            let message = json::parse(&line.ok()?)?;
            if number::<u32>(&message, "id") == Some(id) && message.get("method").is_none() {
                return Some(message);
            }
        }
        None
    };
    let version = env!("CARGO_PKG_VERSION");
    writeln!(input, r#"{{"id":1,"method":"initialize","params":{{"clientInfo":{{"name":"mochi_shell","title":"Mochi Shell","version":"{version}"}}}}}}"#).ok()?;
    response(1)?.get("result")?;
    input
        .write_all(
            br#"{"method":"initialized"}
{"id":2,"method":"account/rateLimits/read","params":{"excludeResetCreditDetails":true}}
"#,
        )
        .ok()?;
    let reply = response(2)?;
    let result = reply.get("result")?;
    let limits =
        result.get("rateLimitsByLimitId").and_then(|map| map.get("codex")).or_else(|| result.get("rateLimits"))?;
    if limits.get("limitId").and_then(Json::as_str).is_some_and(|id| id != "codex") {
        return None;
    }
    let mut sub = Subscription::default();
    for key in ["primary", "secondary"] {
        let Some(value) = limits.get(key) else { continue };
        match number::<u32>(value, "windowDurationMins") {
            Some(300) => sub.five_hour = window(value, "usedPercent", "resetsAt"),
            Some(10080) => sub.weekly = window(value, "usedPercent", "resetsAt"),
            _ => {}
        }
    }
    (sub != Subscription::default()).then_some(sub)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_codex_limits_after_initialization_and_notifications() {
        let output = br#"{"id":1,"result":{}}
{"method":"account/updated","params":{}}
{"id":2,"result":{"rateLimitsByLimitId":{"codex":{"primary":{"usedPercent":31,"windowDurationMins":300,"resetsAt":2000000000},"secondary":{"usedPercent":90,"windowDurationMins":10080,"resetsAt":2000100000}}}}}
"#;
        let mut sent = Vec::new();
        let sub = request(&output[..], &mut sent).unwrap();
        assert_eq!(sub.five_hour.unwrap().percent, 31);
        assert_eq!(sub.weekly.unwrap().resets_at, 2000100000);
        let sent = String::from_utf8(sent).unwrap();
        let methods: Vec<_> = sent
            .lines()
            .map(|line| json::parse(line).unwrap().get("method").unwrap().as_str().unwrap().to_owned())
            .collect();
        assert_eq!(methods, ["initialize", "initialized", "account/rateLimits/read"]);
    }

    #[test]
    fn signed_out_is_not_zero_usage() {
        let output = b"{\"id\":1,\"result\":{}}\n{\"id\":2,\"error\":{\"code\":-32000}}\n";
        assert_eq!(request(&output[..], io::sink()), None);
    }
}
