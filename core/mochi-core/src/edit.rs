//! Changing one value in mochi.toml's text while keeping everything else, comments and order included.
//!
//! Tune writes settings through these functions rather than serialising a `Config`, which would drop the user's
//! comments and every option left at its default. Values are given as TOML literals (`"notch"`, `true`,
//! `["clock", "power"]`); keys are bare keys or quoted ones such as `"blob.open"`.

/// `text` with `key = value` in `[table]`: replaces the key's line when the table has it, adds the line at the end
/// of the table otherwise, and adds the table at the end of the file when there is none. A value that spans lines
/// (an array written over several lines) is replaced whole.
pub fn set(text: &str, table: &str, key: &str, value: &str) -> String {
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    let line = format!("{key} = {value}");
    match table_range(&lines, table) {
        Some((start, end)) => match find_key(&lines, start, end, key) {
            Some((first, last)) => {
                lines.splice(first..=last, [line]);
            }
            None => {
                // After the table's last non-blank line, so blank lines between tables stay where they are.
                let at = (start + 1..end).rev().find(|&i| !lines[i].trim().is_empty()).map_or(start + 1, |i| i + 1);
                lines.insert(at, line);
            }
        },
        None => {
            if lines.last().is_some_and(|l| !l.trim().is_empty()) {
                lines.push(String::new());
            }
            lines.push(format!("[{table}]"));
            lines.push(line);
        }
    }
    let mut out = lines.join("\n");
    out.push('\n');
    out
}

/// `text` without `key` in `[table]`, so it takes its default again; unchanged when it is not there.
pub fn remove(text: &str, table: &str, key: &str) -> String {
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    let Some((start, end)) = table_range(&lines, table) else { return text.to_string() };
    let Some((first, last)) = find_key(&lines, start, end, key) else { return text.to_string() };
    lines.drain(first..=last);
    let mut out = lines.join("\n");
    out.push('\n');
    out
}

/// TOML literal for a string.
pub fn string(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for c in value.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => out.push_str(&format!("\\u{:04X}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// TOML literal for an array of strings, on one line.
pub fn strings<S: AsRef<str>>(values: &[S]) -> String {
    let items: Vec<String> = values.iter().map(|v| string(v.as_ref())).collect();
    format!("[{}]", items.join(", "))
}

/// The header line of `[table]` and the line after its last one (the next header, or the end).
fn table_range(lines: &[String], table: &str) -> Option<(usize, usize)> {
    let start = lines.iter().position(|line| header(line).is_some_and(|name| same_table(&name, table)))?;
    let end = (start + 1..lines.len()).find(|&i| header(&lines[i]).is_some()).unwrap_or(lines.len());
    Some((start, end))
}

/// The table a header line opens (`[bar.main]` gives `bar.main`), without spaces; None for other lines and for
/// arrays of tables.
fn header(line: &str) -> Option<String> {
    let line = strip_comment(line).trim();
    let inner = line.strip_prefix('[')?.strip_suffix(']')?;
    if inner.starts_with('[') {
        return None;
    }
    Some(inner.split('.').map(|part| part.trim().trim_matches('"')).collect::<Vec<_>>().join("."))
}

fn same_table(found: &str, wanted: &str) -> bool {
    let wanted: Vec<&str> = wanted.split('.').map(|part| part.trim_matches('"')).collect();
    found.split('.').eq(wanted.iter().copied())
}

/// The first and last line of `key`'s assignment inside the table's lines.
fn find_key(lines: &[String], start: usize, end: usize, key: &str) -> Option<(usize, usize)> {
    let wanted = key.trim_matches('"');
    let first = (start + 1..end).find(|&i| {
        let line = lines[i].trim_start();
        let Some((name, _)) = line.split_once('=') else { return false };
        !line.starts_with('#') && name.trim().trim_matches('"') == wanted
    })?;
    // A value that opens more brackets than it closes goes on until they balance.
    let mut depth = 0i32;
    for (i, line) in lines.iter().enumerate().take(end).skip(first) {
        let code = if i == first { line.split_once('=').map_or("", |(_, v)| v) } else { line.as_str() };
        depth += brackets(strip_comment(code));
        if depth <= 0 {
            return Some((first, i));
        }
    }
    Some((first, end - 1))
}

/// Opening minus closing brackets outside strings.
fn brackets(code: &str) -> i32 {
    let mut depth = 0;
    let mut quote: Option<char> = None;
    let mut escaped = false;
    for c in code.chars() {
        match quote {
            Some(q) => {
                if escaped {
                    escaped = false;
                } else if c == '\\' && q == '"' {
                    escaped = true;
                } else if c == q {
                    quote = None;
                }
            }
            None => match c {
                '"' | '\'' => quote = Some(c),
                '[' => depth += 1,
                ']' => depth -= 1,
                _ => {}
            },
        }
    }
    depth
}

/// The line up to a `#` that is not inside a string.
fn strip_comment(line: &str) -> &str {
    let mut quote: Option<char> = None;
    let mut escaped = false;
    for (i, c) in line.char_indices() {
        match quote {
            Some(q) => {
                if escaped {
                    escaped = false;
                } else if c == '\\' && q == '"' {
                    escaped = true;
                } else if c == q {
                    quote = None;
                }
            }
            None => match c {
                '"' | '\'' => quote = Some(c),
                '#' => return &line[..i],
                _ => {}
            },
        }
    }
    line
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;

    const FILE: &str = "# my settings\n[bar.main]\nright = [\"clock\"]   # just the clock\n\n[blob]\n# the island\nstyle = \"pill\"\nbits = [\n  \"media\",\n  \"timers\", # later\n]\n\n[keys]\n\"blob.open\" = \"Win+Alt+O\"\n";

    #[test]
    fn replaces_a_value_and_keeps_the_rest() {
        let out = set(FILE, "blob", "style", &string("notch"));
        assert!(out.contains("style = \"notch\"") && !out.contains("\"pill\""));
        assert!(out.contains("# my settings") && out.contains("# the island") && out.contains("# just the clock"));
        assert_eq!(Config::parse(&out).unwrap().blob.style, crate::config::BlobStyle::Notch);
    }

    #[test]
    fn replaces_a_value_over_several_lines() {
        let out = set(FILE, "blob", "bits", &strings(&["clipboard"]));
        assert!(out.contains("bits = [\"clipboard\"]\n\n[keys]"), "{out}");
        assert!(!out.contains("\"timers\""));
        let config = Config::parse(&out).unwrap();
        assert_eq!(config.blob.bits.iter().map(|b| b.get_ref().as_str()).collect::<Vec<_>>(), ["clipboard"]);
    }

    #[test]
    fn adds_keys_and_tables() {
        let out = set(FILE, "bar.main", "edge", &string("bottom"));
        assert!(out.contains("right = [\"clock\"]   # just the clock\nedge = \"bottom\"\n\n[blob]"), "{out}");
        let out = set(&out, "keys", "\"tune.open\"", &string("Win+Alt+T"));
        assert!(out.ends_with("\"blob.open\" = \"Win+Alt+O\"\n\"tune.open\" = \"Win+Alt+T\"\n"), "{out}");
        let out = set(&out, "glaze", "motion", "false");
        assert!(out.ends_with("\n\n[glaze]\nmotion = false\n"), "{out}");
        assert!(!Config::parse(&out).unwrap().glaze.motion);
        assert_eq!(set("", "puff", "stay", &string("3s")), "[puff]\nstay = \"3s\"\n");
    }

    #[test]
    fn finds_quoted_keys_and_spaced_headers() {
        let text = "[ bar . \"main\" ]\nthickness = 36\n[keys]\n\"blob.open\" = \"Win+Alt+O\"\n";
        let out = set(text, "bar.main", "thickness", "40");
        assert!(out.contains("thickness = 40") && !out.contains("36"));
        let out = set(&out, "keys", "\"blob.open\"", &string("Win+Alt+B"));
        assert!(out.contains("\"blob.open\" = \"Win+Alt+B\"") && !out.contains("Win+Alt+O"));
        assert_eq!(remove(&out, "keys", "\"blob.open\""), "[ bar . \"main\" ]\nthickness = 40\n[keys]\n");
    }

    #[test]
    fn comments_and_strings_do_not_confuse_it() {
        let text = "[blob]\n# style = \"hidden\"\nwidth = 160 # [not an array\nrest = \"a # b\"\n";
        let out = set(text, "blob", "style", &string("notch"));
        assert!(out.contains("# style = \"hidden\"") && out.ends_with("rest = \"a # b\"\nstyle = \"notch\"\n"));
        let out = set(text, "blob", "width", "200");
        assert!(out.contains("width = 200\nrest"), "{out}");
        assert_eq!(remove(text, "puff", "stay"), text, "no such table: unchanged");
        assert_eq!(remove(text, "blob", "peek"), text, "no such key: unchanged");
    }

    #[test]
    fn strings_are_escaped() {
        assert_eq!(string("a \"b\" \\ c\n"), "\"a \\\"b\\\" \\\\ c\\n\"");
        assert_eq!(strings(&["x", "y"]), "[\"x\", \"y\"]");
        assert_eq!(strings::<&str>(&[]), "[]");
    }
}
