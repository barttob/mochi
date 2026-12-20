//! Install Claude usage tracking alone or as an input filter for the user's existing command.

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use mochi_core::events::ClaudeStatusLine::{self, Custom, Enabled, Failed, Shared, Unset, Unsupported};
use mochi_core::json::{self, Json};

use crate::store;

fn settings() -> io::Result<PathBuf> {
    let dir = std::env::var_os("CLAUDE_CONFIG_DIR")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::home_dir().map(|home| home.join(".claude")))
        .ok_or(io::ErrorKind::NotFound)?;
    if !dir.is_absolute() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    Ok(dir.join("settings.json"))
}

/// None inspects the current setting without creating any files.
pub(super) fn configure(enable: Option<bool>) -> ClaudeStatusLine {
    let result = settings().and_then(|path| update(&path, &std::env::current_exe()?, enable));
    result.unwrap_or(Failed)
}

/// Uninstall must leave custom commands and settings pointing at a different copy of Mochi alone.
pub fn remove_claude_status_line(exe: &Path) {
    if let Err(error) = settings().and_then(|path| update(&path, exe, Some(false))) {
        eprintln!("mochi: could not check Claude Code's status line: {error}");
    }
}

fn command(exe: &Path) -> io::Result<String> {
    let path = exe.to_str().ok_or(io::ErrorKind::InvalidInput)?;
    let path = path.strip_prefix(r"\\?\").unwrap_or(path);
    if path.contains('"') || path.chars().any(char::is_control) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    // Claude Code invokes the command through a shell. Keep Git Bash from expanding the path.
    let path = path.replace('\\', "/").replace('$', "\\$").replace('`', "\\`");
    Ok(format!(r#""{path}" claude-status"#))
}

fn escaped(text: &str) -> String {
    text.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', "\\n")
}

/// Keep the original command in the same shell, including compound commands and trailing comments.
/// If the executable moves before removal, cat still supplies the original stdin.
fn prefix(cmd: &str) -> String {
    format!("({cmd} --passthrough 2>/dev/null || cat) | (\n")
}

const SUFFIX: &str = "\n)";

fn unique<'a>(fields: &'a [(String, Json)], name: &str) -> Option<&'a str> {
    let mut values = fields.iter().filter(|(k, _)| k == name);
    let value = values.next()?.1.as_str()?;
    values.next().is_none().then_some(value)
}

fn update(path: &Path, exe: &Path, enable: Option<bool>) -> io::Result<ClaudeStatusLine> {
    let text = match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_file() && meta.len() <= 4 * 1024 * 1024 => Some(fs::read_to_string(path)?),
        Ok(_) => return Err(io::ErrorKind::InvalidData.into()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(error) => return Err(error),
    };
    let original = text.as_deref().unwrap_or("{\n}\n");
    let body = original.strip_prefix('\u{feff}').unwrap_or(original);
    let Some(Json::Object(fields)) = json::parse(body) else { return Err(io::ErrorKind::InvalidData.into()) };
    let mut matches = fields.iter().filter(|(key, _)| key == "statusLine");
    let cmd = command(exe)?;
    let mut edited;
    let status = match matches.next() {
        Some((_, Json::Object(line))) if matches.next().is_none() && unique(line, "type") == Some("command") => {
            let Some(existing) = unique(line, "command").filter(|s| !s.trim().is_empty()) else {
                return Ok(Unsupported);
            };
            let member = json::member(body, "statusLine").ok_or(io::ErrorKind::InvalidData)?;
            let offset = original.len() - body.len();
            if existing == cmd && line.len() == 2 {
                if enable != Some(false) {
                    return Ok(Enabled);
                }
                edited = original.to_owned();
                edited.replace_range(offset + member.field.start..offset + member.field.end, "");
                Unset
            } else {
                let start = prefix(&cmd);
                let shared = existing.starts_with(&start) && existing.ends_with(SUFFIX);
                if !shared
                    && (existing.split_whitespace().any(|arg| arg == "claude-status")
                        || line.iter().any(|(key, _)| key == "shell"))
                {
                    return Ok(Unsupported);
                }
                if enable.is_none_or(|wanted| wanted == shared) {
                    return Ok(if shared { Shared } else { Custom });
                }
                let object = &body[member.value.clone()];
                let value = json::member(object, "command").ok_or(io::ErrorKind::InvalidData)?.value;
                let base = offset + member.value.start;
                let range = base + value.start + 1..base + value.end - 1;
                // Edit the encoded string, leaving even noncanonical JSON escapes in the user's script alone.
                let raw = &original[range.clone()];
                let start = escaped(&start);
                let end = escaped(SUFFIX);
                edited = original.to_owned();
                if shared {
                    let Some(inner) = raw.strip_prefix(&start).and_then(|s| s.strip_suffix(&end)) else {
                        return Ok(Unsupported);
                    };
                    edited.replace_range(range, inner);
                    Custom
                } else {
                    edited.insert_str(range.end, &end);
                    edited.insert_str(range.start, &start);
                    Shared
                }
            }
        }
        Some(_) => return Ok(Unsupported),
        None if enable != Some(true) => return Ok(Unset),
        None => {
            let start = original.len() - body.trim_start().len() + 1;
            let newline = if original.contains("\r\n") { "\r\n" } else { "\n" };
            let comma = if fields.is_empty() { "" } else { "," };
            let escaped = escaped(&cmd);
            edited = original.to_owned();
            edited.insert_str(
                start,
                &format!(r#"{newline}  "statusLine": {{"type": "command", "command": "{escaped}"}}{comma}"#),
            );
            Enabled
        }
    };
    if json::parse(edited.trim_start_matches('\u{feff}')).is_none() {
        return Err(io::ErrorKind::InvalidData.into());
    }
    if let Some(before) = text {
        // Keep the original under a free name. Never restore an old backup over edits made since setup.
        if matches!(status, Enabled | Shared) {
            backup(path)?;
        }
        if fs::read_to_string(path)? != before {
            return Err(io::ErrorKind::WouldBlock.into());
        }
        store::write_atomically(path, edited.as_bytes())?;
    } else {
        fs::create_dir_all(path.parent().ok_or(io::ErrorKind::InvalidInput)?)?;
        File::create_new(path)?.write_all(edited.as_bytes())?;
    }
    Ok(status)
}

fn backup(path: &Path) -> io::Result<()> {
    for index in 0..1000 {
        let backup = path.with_file_name(format!("settings.json.mochi-{index}.bak"));
        match fs::hard_link(path, backup) {
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            result => return result,
        }
    }
    Err(io::ErrorKind::AlreadyExists.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXE: &str = r"C:\My Apps\Mochi Shell\mochi.exe";

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("mochi-status-{name}-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        dir.join("settings.json")
    }

    #[test]
    fn creates_missing_settings_only_on_request_and_quotes_shell_paths() {
        let path = temp("new");
        let exe = Path::new(r"\\?\C:\My Apps\$data`test\mochi.exe");
        assert_eq!(update(&path, exe, None).unwrap(), Unset);
        assert!(!path.exists());
        assert_eq!(update(&path, exe, Some(true)).unwrap(), Enabled);
        let data = json::parse(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(
            data.get("statusLine").unwrap().get("command").unwrap().as_str(),
            Some(r#""C:/My Apps/\$data\`test/mochi.exe" claude-status"#)
        );
        assert_eq!(update(&path, exe, Some(false)).unwrap(), Unset);
        assert_eq!(fs::read_to_string(&path).unwrap(), "{\n}\n");
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn setup_and_removal_preserve_settings_and_existing_backups() {
        let path = temp("existing");
        let exe = Path::new(EXE);
        let original = "\u{feff}{\r\n  \"env\": {\"statusLine\":\"not a hook\"}, \"n\":1.00\r\n}\r\n";
        fs::write(&path, original).unwrap();
        let backup = |i| path.with_file_name(format!("settings.json.mochi-{i}.bak"));
        fs::write(backup(0), "keep").unwrap();
        assert_eq!(update(&path, exe, Some(true)).unwrap(), Enabled);
        assert_eq!(update(&path, exe, Some(true)).unwrap(), Enabled);
        assert_eq!(fs::read_to_string(backup(0)).unwrap(), "keep");
        assert_eq!(fs::read_to_string(backup(1)).unwrap(), original);
        assert!(!backup(2).exists());
        assert_eq!(update(&path, Path::new(r"D:\other\mochi.exe"), Some(false)).unwrap(), Unsupported);
        let changed = fs::read_to_string(&path).unwrap().replace("1.00", "2.00");
        fs::write(&path, changed).unwrap();
        assert_eq!(update(&path, exe, Some(false)).unwrap(), Unset);
        assert_eq!(fs::read_to_string(&path).unwrap(), original.replace("1.00", "2.00"));
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn custom_line_round_trips_with_extra_fields_and_later_edits() {
        let path = temp("shared");
        let exe = Path::new(EXE);
        let original = r#"{"command":"unrelated","statusLine":{"padding":2,"command":"first && echo \"\u2605\"\nsecond # comment","type":"command","refreshInterval":3},"other":42}"#;
        fs::write(&path, original).unwrap();
        assert_eq!(update(&path, exe, None).unwrap(), Custom);
        assert_eq!(update(&path, exe, Some(true)).unwrap(), Shared);
        assert_eq!(update(&path, exe, Some(true)).unwrap(), Shared);
        let shared = fs::read_to_string(&path).unwrap();
        assert_eq!(shared.matches("--passthrough").count(), 1);
        let settings = json::parse(&shared).unwrap();
        let line = settings.get("statusLine").unwrap();
        assert_eq!(line.get("padding"), Some(&Json::Number("2".into())));
        assert_eq!(
            line.get("command").unwrap().as_str(),
            Some(
                "(\"C:/My Apps/Mochi Shell/mochi.exe\" claude-status --passthrough 2>/dev/null || cat) | (\nfirst && echo \"★\"\nsecond # comment\n)"
            )
        );
        assert_eq!(update(&path, Path::new(r"D:\other\mochi.exe"), Some(true)).unwrap(), Unsupported);
        let change = |s: &str| s.replace("second", "edited").replace("42", "73");
        fs::write(&path, change(&shared)).unwrap();
        assert_eq!(update(&path, exe, Some(false)).unwrap(), Custom);
        assert_eq!(fs::read_to_string(&path).unwrap(), change(original));
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn status_line_script_name_is_not_a_mochi_integration() {
        let path = temp("script");
        let original = r#"{"statusLine":{"type":"command","command":"bash ~/.claude/claude-statusline.sh"}}"#;
        fs::write(&path, original).unwrap();
        assert_eq!(update(&path, Path::new(EXE), Some(true)).unwrap(), Shared);
        assert_eq!(update(&path, Path::new(EXE), Some(false)).unwrap(), Custom);
        assert_eq!(fs::read_to_string(&path).unwrap(), original);
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn refuses_duplicate_or_invalid_settings() {
        let path = temp("custom");
        for original in [
            r#"{"statusLine":{"command":"custom"}}"#,
            r#"{"statusLine":{"type":"command","command":"foo","command":"bar"}}"#,
            r#"{"statusLine":{"type":"command","command":"foo","shell":"powershell"}}"#,
            r#"{"statusLine":null,"statusLine":{}}"#,
            "{",
            "[]",
        ] {
            fs::write(&path, original).unwrap();
            for enable in [true, false] {
                let state = update(&path, Path::new(EXE), Some(enable));
                assert!(matches!(state, Ok(Unsupported) | Err(_)));
                assert_eq!(fs::read_to_string(&path).unwrap(), original);
            }
        }
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }
}
