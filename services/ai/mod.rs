//! Subscription limits from local snapshots and opt-in queries to the signed-in CLIs.

mod connections;
mod provider;
mod status_line;

pub use status_line::remove_claude_status_line;

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use mochi_core::events::{AiConnection, AiUsage, Event, ServiceCommand, Subscription, UsageWindow};
use mochi_core::json::{self, Json};
use mochi_core::time::LocalTime;

use crate::worker::{Wake, Worker};
use crate::{Service, Sink, store};

pub(crate) struct Ai(Worker<ServiceCommand>);

impl Service for Ai {
    fn command(&self, command: ServiceCommand) {
        self.0.post(command);
    }
}

pub(crate) fn start(sink: Sink) -> Ai {
    Ai(Worker::spawn("mochi-ai", move |inbox| {
        let sessions = std::env::var_os("CODEX_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::home_dir().map(|p| p.join(".codex")))
            .map(|p| p.join("sessions"));
        let dir = store::state_dir().ok();
        let claude_path = dir.as_ref().map(|dir| dir.join(CLAUDE));
        let mut codex = connections::Connection::codex(dir.as_deref());
        let mut claude = connections::Connection::claude(dir.as_deref());
        let mut status_line = status_line::configure(None);
        let mut cache = HashMap::new();
        let mut last = None;
        let mut scan = Instant::now();
        let mut local_codex = Subscription::default();
        let mut local_claude = None;
        loop {
            let signing_in = claude.state == AiConnection::SigningIn;
            let changed = codex.poll() | claude.poll();
            if signing_in && !matches!(claude.state, AiConnection::SigningIn | AiConnection::LoginFailed) {
                status_line = status_line::configure(Some(true));
                // Never carry an old Claude account's snapshot across a successful login.
                local_claude = None;
                if let Some(path) = &claude_path
                    && path.is_file()
                {
                    let _ = store::write_atomically(path, b"{}");
                }
            }
            if changed || Instant::now() >= scan {
                let local = mochi_windows::locale::now();
                let now = local.epoch_seconds() - i64::from(local.utc_offset_minutes) * 60;
                if Instant::now() >= scan {
                    if !codex.online() {
                        local_codex =
                            sessions.as_deref().and_then(|root| latest(root, local, &mut cache)).unwrap_or_default();
                    }
                    local_claude = claude_path.as_deref().and_then(|path| {
                        let modified = path.metadata().ok()?.modified().ok()?;
                        Some((modified, read_claude(path)?))
                    });
                    scan = Instant::now() + Duration::from_secs(30);
                }
                let codex_usage = current(codex.usage().unwrap_or(local_codex), now);
                let latest_claude = match local_claude {
                    Some((modified, usage)) if claude.newer_local(modified) => usage,
                    _ => claude.usage().unwrap_or_default(),
                };
                let claude_usage = current(latest_claude, now);
                let state = AiUsage {
                    codex: codex_usage,
                    claude: claude_usage,
                    codex_connection: codex.state,
                    claude_connection: claude.state,
                    claude_status_line: status_line,
                    codex_online: codex.online(),
                    claude_online: claude.online(),
                    now: if codex_usage == Subscription::default() && claude_usage == Subscription::default() {
                        0
                    } else {
                        now
                    },
                };
                if last != Some(state) && !sink.send(Event::Ai(state)) {
                    return;
                }
                last = Some(state);
            }
            match inbox.wait_until(codex.wake_at(claude.wake_at(scan))) {
                Wake::Stop => return,
                Wake::Message(command) => {
                    match command {
                        ServiceCommand::ClaudeStatusLine(enable) => {
                            status_line = status_line::configure(Some(enable));
                            if enable && !claude.online() {
                                claude.refresh();
                            }
                        }
                        ServiceCommand::CodexLogin => codex.sign_in(provider::Login::codex),
                        ServiceCommand::CodexConnect => codex.refresh(),
                        ServiceCommand::CodexDisconnect => codex.disconnect(),
                        ServiceCommand::ClaudeLogin => claude.sign_in(provider::Login::claude),
                        ServiceCommand::ClaudeConnect => claude.refresh(),
                        ServiceCommand::ClaudeDisconnect => claude.disconnect(),
                        ServiceCommand::Refresh => status_line = status_line::configure(None),
                        _ => {}
                    }
                    scan = Instant::now();
                }
                Wake::Timeout => {}
            }
        }
    }))
}

fn current(mut sub: Subscription, now: i64) -> Subscription {
    sub.five_hour = sub.five_hour.filter(|w| w.resets_at > now);
    sub.weekly = sub.weekly.filter(|w| w.resets_at > now);
    sub
}

fn number<T: std::str::FromStr>(value: &Json, key: &str) -> Option<T> {
    let Json::Number(text) = value.get(key)? else { return None };
    text.parse().ok()
}

fn window(value: &Json, key: &str, reset: &str) -> Option<UsageWindow> {
    let percent: f64 = number(value, key)?;
    let resets_at = number(value, reset)?;
    if !(0.0..=100.0).contains(&percent) || resets_at <= 0 {
        return None;
    }
    Some(UsageWindow { percent: percent.round() as u8, resets_at })
}

const CLAUDE: &str = "claude-usage.json";

fn claude_limits(limits: &Json) -> Subscription {
    let read = |key| window(limits.get(key)?, "used_percentage", "resets_at");
    Subscription { five_hour: read("five_hour"), weekly: read("seven_day") }
}

fn read_claude(path: &Path) -> Option<Subscription> {
    let mut text = String::new();
    File::open(path).ok()?.take(1024).read_to_string(&mut text).ok()?;
    Some(claude_limits(&json::parse(&text)?))
}

/// Claude invokes this separately from the shell. Never persist the input (it includes workspace and session data).
pub fn claude_status(mut input: impl Read, mut output: impl Write, passthrough: bool) -> io::Result<()> {
    const LIMIT: u64 = 1024 * 1024;
    let mut bytes = Vec::new();
    input.by_ref().take(LIMIT + 1).read_to_end(&mut bytes)?;
    if passthrough {
        // Even malformed input or a failed snapshot write must not break the user's own display.
        let result = output.write_all(&bytes);
        if bytes.len() as u64 > LIMIT {
            result?;
            io::copy(&mut input, &mut output)?;
            return Ok(());
        }
        let _ = record_claude(&bytes);
        return result;
    }
    let sub = record_claude(&bytes)?;
    if sub == Subscription::default() {
        return writeln!(output, "Claude Code · waiting for usage");
    }
    let used = |w: Option<UsageWindow>| w.map_or_else(|| "—".into(), |w| format!("{}%", w.percent));
    writeln!(output, "Claude Code · 5h {} · week {} used", used(sub.five_hour), used(sub.weekly))
}

fn record_claude(bytes: &[u8]) -> io::Result<Subscription> {
    let text = std::str::from_utf8(bytes).map_err(|_| io::ErrorKind::InvalidData)?;
    let data = json::parse(text).ok_or(io::ErrorKind::InvalidData)?;
    let sub = data.get("rate_limits").map(claude_limits).unwrap_or_default();
    if sub == Subscription::default() {
        return Ok(sub);
    }
    let encode = |w: Option<UsageWindow>| match w {
        Some(w) => format!(r#"{{"used_percentage":{},"resets_at":{}}}"#, w.percent, w.resets_at),
        None => "null".into(),
    };
    let path = store::state_dir()?.join(CLAUDE);
    if read_claude(&path) != Some(sub) {
        let snapshot = format!(r#"{{"five_hour":{},"seven_day":{}}}"#, encode(sub.five_hour), encode(sub.weekly));
        store::write_atomically(&path, snapshot.as_bytes())?;
    }
    Ok(sub)
}

fn codex_record(line: &str) -> Option<(i64, Subscription)> {
    if !line.contains("\"token_count\"") || !line.contains("\"rate_limits\"") {
        return None;
    }
    let event = json::parse(line)?;
    let payload = event.get("payload")?;
    if event.get("type")?.as_str()? != "event_msg" || payload.get("type")?.as_str()? != "token_count" {
        return None;
    }
    let limits = payload.get("rate_limits")?;
    if limits.get("limit_id").and_then(Json::as_str).is_some_and(|id| id != "codex") {
        return None;
    }
    let mut sub = Subscription::default();
    for key in ["primary", "secondary"] {
        let Some(value) = limits.get(key) else { continue };
        match number::<u32>(value, "window_minutes") {
            Some(300) => sub.five_hour = window(value, "used_percent", "resets_at"),
            Some(10080) => sub.weekly = window(value, "used_percent", "resets_at"),
            _ => {}
        }
    }
    let stamp = event.get("timestamp")?.as_str()?.strip_suffix('Z')?;
    let time = LocalTime::from_iso(stamp.split('.').next()?)?.epoch_seconds();
    (sub != Subscription::default()).then_some((time, sub))
}

fn rollout(path: &Path) -> Option<(i64, Subscription)> {
    let mut file = File::open(path).ok()?;
    let len = file.metadata().ok()?.len();
    let start = len.saturating_sub(512 * 1024);
    file.seek(SeekFrom::Start(start)).ok()?;
    let mut tail = Vec::with_capacity((len - start) as usize);
    file.take(len - start).read_to_end(&mut tail).ok()?;
    tail.rsplit(|&b| b == b'\n').find_map(|line| codex_record(std::str::from_utf8(line).ok()?))
}

struct Cached {
    modified: SystemTime,
    len: u64,
    record: Option<(i64, Subscription)>,
}

// A resumed session can have an old start date. Compare event times, not filenames or the last unrelated write.
fn latest(root: &Path, local: LocalTime, cache: &mut HashMap<PathBuf, Cached>) -> Option<Subscription> {
    let mut files = Vec::new();
    for days in 0..=7 {
        let d = local.plus_seconds(-days * 86400);
        let dir = root.join(format!("{:04}/{:02}/{:02}", d.year, d.month, d.day));
        let Ok(entries) = fs::read_dir(dir) else { continue };
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some(name) = name.to_str() else { continue };
            if !name.starts_with("rollout-") || !name.ends_with(".jsonl") {
                continue;
            }
            let Ok(meta) = entry.metadata() else { continue };
            if !meta.is_file() || meta.is_symlink() {
                continue;
            }
            let Ok(modified) = meta.modified() else { continue };
            files.push((modified, entry.path(), meta.len()));
        }
    }
    files.sort_unstable_by_key(|file| std::cmp::Reverse(file.0));
    files.truncate(16);
    cache.retain(|path, _| files.iter().any(|(_, p, _)| p == path));
    files
        .into_iter()
        .filter_map(|(modified, path, len)| {
            if let Some(c) = cache.get(&path)
                && c.modified == modified
                && c.len == len
            {
                return c.record;
            }
            let record = rollout(&path);
            cache.insert(path, Cached { modified, len, record });
            record
        })
        .max_by_key(|(stamp, _)| *stamp)
        .map(|(_, sub)| sub)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn passthrough_preserves_non_usage_input_including_oversize_or_invalid_bytes() {
        for input in [b"{\"model\":\"test\"}\r\n".to_vec(), vec![0xff, 0, 10], vec![b'x'; 1024 * 1024 + 17]] {
            let mut output = Vec::new();
            claude_status(input.as_slice(), &mut output, true).unwrap();
            assert_eq!(output, input);
        }
    }

    #[test]
    fn codex_uses_window_duration_and_ignores_other_buckets() {
        let line = r#"{"timestamp":"2026-01-02T03:04:05.321Z","type":"event_msg","payload":{"type":"token_count","rate_limits":{"limit_id":"codex","primary":{"used_percent":12.6,"window_minutes":10080,"resets_at":2000000000},"secondary":{"used_percent":0,"window_minutes":300,"resets_at":1900000000}}}}"#;
        let (_, sub) = codex_record(line).unwrap();
        assert_eq!(sub.weekly.unwrap().percent, 13);
        assert_eq!(sub.five_hour.unwrap().percent, 0);
        assert_eq!(current(sub, 1900000000).five_hour, None);
        assert_eq!(current(sub, 2000000000), Subscription::default());
        assert!(codex_record(&line.replace("codex", "codex_other")).is_none());
    }

    #[test]
    fn resumed_codex_rollout_updates_across_midnight_and_ignores_partial_lines() {
        let root = std::env::temp_dir().join(format!("mochi-ai-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let dir = root.join("2026/01/01");
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("rollout-resumed.jsonl");
        let today = LocalTime::on_date(2026, 1, 2, 0, 5).unwrap();
        let mut cache = HashMap::new();
        let record = r#"{"type":"event_msg","timestamp":"2026-01-02T00:01:00Z","payload":{"type":"token_count","rate_limits":{"primary":{"used_percent":23,"window_minutes":300,"resets_at":1767322800}}}}"#;
        fs::write(&path, record).unwrap();
        let before = latest(&root, today, &mut cache).unwrap();
        fs::write(&path, format!("{record}\n{}\n{{", record.replace(":23,", ":67,"))).unwrap();
        let after = latest(&root, today, &mut cache).unwrap();
        fs::remove_dir_all(root).unwrap();
        assert_eq!(before.five_hour.unwrap().percent, 23);
        assert_eq!(after.five_hour.unwrap().percent, 67);
    }

    #[test]
    fn claude_keeps_partial_limits_but_not_invalid_percentages() {
        let limits = json::parse(
            r#"{"five_hour":{"used_percentage":101,"resets_at":80},"seven_day":{"used_percentage":48,"resets_at":90}}"#,
        )
        .unwrap();
        let sub = claude_limits(&limits);
        assert_eq!(sub.five_hour, None);
        assert_eq!(sub.weekly, Some(UsageWindow { percent: 48, resets_at: 90 }));
    }
}
