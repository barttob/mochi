//! Provider-owned browser logins and short-lived subscription checks. No credentials enter Mochi.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::windows::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use mochi_core::events::{AiConnection, Subscription, UsageWindow};
use mochi_core::json::{self, Json};
use mochi_core::time::LocalTime;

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
    pub fn codex() -> Result<Self, AiConnection> {
        let mut cli = command("codex.exe").map_err(|_| AiConnection::MissingCli)?;
        let child = cli
            .args(["app-server", "--listen", "stdio://"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .map_err(|_| AiConnection::RefreshFailed)?;
        Self::read(child, "mochi-codex", |input, output| request(output, input.unwrap()))
    }

    pub fn claude() -> Result<Self, AiConnection> {
        let mut cli = command("claude.exe").map_err(|_| AiConnection::MissingCli)?;
        // /usage is a built-in local command. Do not load projects, tools or user-defined commands.
        let child = cli
            .args([
                "--safe-mode",
                "--strict-mcp-config",
                "--tools",
                "",
                "--no-session-persistence",
                "--output-format",
                "stream-json",
                "--verbose",
                "-p",
                "/usage",
            ])
            .stdout(Stdio::piped())
            .spawn()
            .map_err(|_| AiConnection::RefreshFailed)?;
        Self::read(child, "mochi-claude", |_, output| claude_report(output))
    }

    fn read(
        child: Child,
        name: &str,
        read: fn(Option<std::process::ChildStdin>, std::process::ChildStdout) -> Option<Subscription>,
    ) -> Result<Self, AiConnection> {
        let mut process = Process(child);
        let input = process.0.stdin.take();
        let output = process.0.stdout.take().unwrap();
        let reader = thread::Builder::new()
            .name(name.into())
            .spawn(move || read(input, output))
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

fn reset_seconds(text: &str) -> Option<i64> {
    let (date, offset) = if let Some(utc) = text.strip_suffix('Z') {
        (utc, 0)
    } else {
        let at = text.rfind(['+', '-'])?;
        let (hours, minutes) = text[at + 1..].split_once(':')?;
        let hours = hours.parse::<u8>().ok()?;
        let minutes = minutes.parse::<u8>().ok()?;
        if hours > 23 || minutes > 59 {
            return None;
        }
        let sign = if text.as_bytes()[at] == b'-' { -1 } else { 1 };
        (&text[..at], sign * (i64::from(hours) * 3600 + i64::from(minutes) * 60))
    };
    Some(LocalTime::from_iso(date.split('.').next()?)?.epoch_seconds() - offset)
}

fn claude_report(output: impl Read) -> Option<Subscription> {
    for line in BufReader::new(output.take(1024 * 1024)).lines() {
        let line = line.ok()?;
        if !line.contains("\"usage_report\"") {
            continue;
        }
        let message = json::parse(&line)?;
        if message.get("type")?.as_str()? != "assistant" {
            continue;
        }
        let Json::Array(rows) = message.get("usage_report")?.get("rate_limits")?.get("limits")? else { return None };
        let mut sub = Subscription::default();
        for row in rows {
            let target = match row.get("kind").and_then(Json::as_str) {
                Some("session") => &mut sub.five_hour,
                Some("weekly_all") => &mut sub.weekly,
                _ => continue,
            };
            let Some(resets_at) = row.get("resets_at").and_then(Json::as_str).and_then(reset_seconds) else { continue };
            let Some(percent) = number::<f64>(row, "percent") else { continue };
            if (0.0..=100.0).contains(&percent) && resets_at > 0 {
                *target = Some(UsageWindow { percent: percent.round() as u8, resets_at });
            }
        }
        return (sub != Subscription::default()).then_some(sub);
    }
    None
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
    fn usage_report_ignores_scoped_meters_and_converts_iso_resets_to_utc() {
        let output = br#"{"type":"system","subtype":"init"}
{"type":"assistant","usage_report":{"rate_limits":{"limits":[
{"kind":"session","percent":0,"resets_at":"2026-01-02T03:04:05.321Z"},
{"kind":"weekly_all","percent":51.6,"resets_at":"2026-01-02T04:04:05+01:00"},
{"kind":"weekly_scoped","percent":99,"resets_at":"2026-02-02T03:04:05+00:00"}]}}}"#;
        let text = std::str::from_utf8(output).unwrap().replace("[\n", "[").replace(",\n", ",");
        let usage = claude_report(text.as_bytes()).unwrap();
        assert_eq!(usage.five_hour.unwrap().percent, 0);
        assert_eq!(usage.weekly.unwrap().percent, 52);
        assert_eq!(
            usage.weekly.unwrap().resets_at,
            LocalTime::from_iso("2026-01-02T03:04:05").unwrap().epoch_seconds()
        );
        assert_eq!(usage.five_hour.unwrap().resets_at, usage.weekly.unwrap().resets_at);
        assert_eq!(claude_report(br#"{"type":"assistant","usage_report":{"rate_limits":null}}"#.as_slice()), None);
    }

    #[test]
    #[ignore = "queries the signed-in Claude subscription through the installed CLI"]
    fn installed_claude_returns_usage_without_a_conversation() {
        let check = Check::claude().unwrap();
        while !check.finished() {
            thread::sleep(Duration::from_millis(50));
        }
        let usage = check.result().expect("expected a subscription usage report");
        assert!(usage.five_hour.is_some() || usage.weekly.is_some());
    }

    #[test]
    fn signed_out_is_not_zero_usage() {
        let output = b"{\"id\":1,\"result\":{}}\n{\"id\":2,\"error\":{\"code\":-32000}}\n";
        assert_eq!(request(&output[..], io::sink()), None);
    }
}
