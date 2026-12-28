//! Changing one value in mochi.toml's text while keeping everything else, comments and order included.
//!
//! Tune writes settings through these functions rather than serialising a `Config`, which would drop the user's
//! comments and every option left at its default. Values are given as TOML literals (`"notch"`, `true`,
//! `["clock", "power"]`); keys are bare keys or quoted ones such as `"blob.open"`.

/// `text` with `key = value` in `[table]`: replaces the key's line when the table has it, else adds the line below
/// the commented-out one (`# key = …`) or at the end of the table. A table there only commented out (`# [table]`) is
/// switched on; one not there at all is added at the end of the file. A value that spans lines (an array written over
/// several lines) is replaced whole. A replaced line keeps its indentation and its trailing comment, and the file
/// keeps its line endings.
pub fn set(text: &str, table: &str, key: &str, value: &str) -> String {
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    if table_range(&lines, table).is_none()
        && let Some(at) = lines.iter().position(|line| commented_header(line).is_some_and(|n| same_table(n, table)))
    {
        lines[at] = commented(&lines[at]).unwrap_or_default().to_string();
    }
    match table_range(&lines, table) {
        Some((start, end)) => match find_key(&lines, start, end, key) {
            Some((first, last)) => {
                let indent = indentation(&lines[first]);
                let line = format!("{indent}{key} = {value}{}", comment_tail(&lines[last]));
                lines.splice(first..=last, [line]);
            }
            None => {
                let end = own_end(&lines, start, end);
                // Else after the table's last non-blank line, so blank lines between tables stay where they are.
                let at = commented_key(&lines[start + 1..end], key)
                    .map(|i| start + 1 + i)
                    .or_else(|| (start + 1..end).rev().find(|&i| !lines[i].trim().is_empty()));
                let at = at.map_or(start + 1, |i| i + 1);
                lines.insert(at, format!("{key} = {value}"));
            }
        },
        None => {
            if lines.last().is_some_and(|l| !l.trim().is_empty()) {
                lines.push(String::new());
            }
            lines.push(format!("[{table}]"));
            lines.push(format!("{key} = {value}"));
        }
    }
    join(&lines, eol(text))
}

/// `text` with `key` in `[table]` set to the array of strings `values`. Like `set` with `strings(values)`, except
/// that an array already written over several lines with at most one string per line keeps that layout: its first
/// and closing lines stay, items still listed keep their line and comment, new items get a line of their own, the
/// lines of items no longer listed go, and the items follow the order of `values`. Comment lines inside the array
/// stay before the item that followed them (or before the `]`).
pub fn set_strings<S: AsRef<str>>(text: &str, table: &str, key: &str, values: &[S]) -> String {
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    let Some((first, last)) =
        table_range(&lines, table).and_then(|(start, end)| find_key(&lines, start, end, key)).filter(|(f, l)| f < l)
    else {
        return set(text, table, key, &strings(values));
    };
    let opens = strip_comment(&lines[first]).split_once('=').is_some_and(|(_, v)| v.trim() == "[");
    if !opens || strip_comment(&lines[last]).trim() != "]" {
        return set(text, table, key, &strings(values));
    }
    // Each item with the comment lines before it; comment lines after the last item stay before the `]`.
    let mut items: Vec<(String, Vec<String>, Option<String>)> = Vec::new();
    let mut pending: Vec<String> = Vec::new();
    for line in &lines[first + 1..last] {
        let code = strip_comment(line).trim();
        if code.is_empty() {
            pending.push(line.clone());
            continue;
        }
        let literal = code.strip_suffix(',').unwrap_or(code).trim_end();
        let Some(item) = string_literal(literal) else { return set(text, table, key, &strings(values)) };
        let indent = indentation(line);
        let line = format!("{indent}{literal},{}", comment_tail(line));
        items.push((item, std::mem::take(&mut pending), Some(line)));
    }
    let indent = items.iter().find_map(|(_, _, line)| line.as_deref().map(indentation)).unwrap_or("    ").to_string();
    let mut body = Vec::new();
    // Comments of items that go move on to the next item (in file order) that stays, or to before the `]`.
    let mut carried: Vec<String> = Vec::new();
    let mut used = vec![false; items.len()];
    let mut chosen: Vec<Option<usize>> = Vec::with_capacity(values.len());
    for value in values {
        let at = (0..items.len()).find(|&i| !used[i] && items[i].0 == value.as_ref());
        if let Some(i) = at {
            used[i] = true;
        }
        chosen.push(at);
    }
    // Comments belong to the item that followed them in the file, wherever that item now goes.
    for (i, item) in items.iter_mut().enumerate() {
        if used[i] {
            let mut comments = std::mem::take(&mut carried);
            comments.append(&mut item.1);
            item.1 = comments;
        } else {
            carried.append(&mut item.1);
        }
    }
    pending.splice(0..0, carried);
    for (value, at) in values.iter().zip(&chosen) {
        match at {
            Some(i) => {
                let (_, comments, line) = &mut items[*i];
                body.append(comments);
                body.extend(line.take());
            }
            None => body.push(format!("{indent}{},", string(value.as_ref()))),
        }
    }
    body.append(&mut pending);
    lines.splice(first + 1..last, body);
    join(&lines, eol(text))
}

/// `text` without `key` in `[table]`, so it takes its default again; unchanged when it is not there.
pub fn remove(text: &str, table: &str, key: &str) -> String {
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    let Some((start, end)) = table_range(&lines, table) else { return text.to_string() };
    let Some((first, last)) = find_key(&lines, start, end, key) else { return text.to_string() };
    lines.drain(first..=last);
    join(&lines, eol(text))
}

/// `text` without `[table]` and the tables inside it (`[table.<sub>]`); unchanged when there are none. Comment lines
/// right above a header are taken to be about that table: they go with a removed one and stay with one that stays.
pub fn remove_table(text: &str, table: &str) -> String {
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    let inside = |line: &str| header(line).is_some_and(|name| within(name, table));
    let mut changed = false;
    let mut i = lines.len();
    while i > 0 {
        i -= 1;
        if !inside(&lines[i]) {
            continue;
        }
        let next = (i + 1..lines.len()).find(|&j| header(&lines[j]).is_some()).unwrap_or(lines.len());
        // Commented-out tables below stay, unless settings of this table follow them.
        let own = own_end(&lines, i, next);
        let only_comments = |line: &String| line.trim().is_empty() || line.trim_start().starts_with('#');
        let next = if lines[own..next].iter().all(only_comments) { own } else { next };
        let mut end = next;
        if next < lines.len() && !inside(&lines[next]) {
            while end > i + 1 && lines[end - 1].trim_start().starts_with('#') {
                end -= 1;
            }
        }
        // Comment lines right above the header are about this table and go with it; commented-out settings are not.
        while i > 0
            && lines[i - 1].trim_start().starts_with('#')
            && commented_header(&lines[i - 1]).is_none()
            && commented_name(&lines[i - 1]).is_none()
        {
            i -= 1;
        }
        lines.drain(i..end);
        changed = true;
        // Collapse the blank lines that now meet, and drop them at the start and the end of the file.
        while i < lines.len() && lines[i].trim().is_empty() && (i == 0 || lines[i - 1].trim().is_empty()) {
            lines.remove(i);
        }
        while i == lines.len() && i > 0 && lines[i - 1].trim().is_empty() {
            lines.pop();
            i -= 1;
        }
    }
    if !changed {
        return text.to_string();
    }
    join(&lines, eol(text))
}

/// `text` with `key = value` among the keys before the first table (such as `flavour`): replaces the key's line
/// when there is one, keeping its comment, else adds the line below the commented-out one or after the file's opening
/// comments.
pub fn set_root(text: &str, key: &str, value: &str) -> String {
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    let end = lines
        .iter()
        .position(|line| header(line).is_some() || line.trim_start().starts_with("[["))
        .unwrap_or(lines.len());
    match root_key(&lines, end, key) {
        Some(at) => {
            let line = format!("{}{key} = {value}{}", indentation(&lines[at]), comment_tail(&lines[at]));
            lines[at] = line;
        }
        None if let Some(at) = commented_key(
            &lines[..lines[..end].iter().position(|line| commented_header(line).is_some()).unwrap_or(end)],
            key,
        ) =>
        {
            lines.insert(at + 1, format!("{key} = {value}"));
        }
        None => {
            // After the comments that open the file and a blank line, so they stay a heading.
            let opening = lines[..end].iter().take_while(|l| l.trim_start().starts_with('#')).count();
            let mut at = opening;
            if opening > 0 && lines.get(at).is_some_and(|l| l.trim().is_empty()) {
                at += 1;
            }
            lines.insert(at, format!("{key} = {value}"));
            if at == opening && opening > 0 {
                lines.insert(at, String::new());
                at += 1;
            }
            if lines.get(at + 1).is_some_and(|l| header(l).is_some()) {
                lines.insert(at + 1, String::new());
            }
        }
    }
    join(&lines, eol(text))
}

/// `text` without the root key `key`; unchanged when it is not there.
pub fn remove_root(text: &str, key: &str) -> String {
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    let end = lines
        .iter()
        .position(|line| header(line).is_some() || line.trim_start().starts_with("[["))
        .unwrap_or(lines.len());
    let Some(at) = root_key(&lines, end, key) else { return text.to_string() };
    lines.remove(at);
    let blank = |i: usize| lines.get(i).is_some_and(|l: &String| l.trim().is_empty());
    if blank(at) && (at == 0 || blank(at - 1)) {
        lines.remove(at);
    }
    join(&lines, eol(text))
}

/// The line of root key `key` (one line values only, as root keys in mochi.toml are), before line `end`.
fn root_key(lines: &[String], end: usize, key: &str) -> Option<usize> {
    lines[..end].iter().position(|line| {
        let code = strip_comment(line);
        code.split_once('=').is_some_and(|(name, _)| name.trim().trim_matches('"') == key)
    })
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
            '\r' => out.push_str("\\r"),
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
    let start = lines.iter().position(|line| header(line).is_some_and(|name| same_table(name, table)))?;
    let end = (start + 1..lines.len()).find(|&i| header(&lines[i]).is_some()).unwrap_or(lines.len());
    Some((start, end))
}

/// Where the lines that are about the table at `start` end: before a commented-out table and the comments on top of
/// it, headings with blank lines around them too, or at `end`.
fn own_end(lines: &[String], start: usize, end: usize) -> usize {
    let mut own = (start + 1..end).find(|&i| commented_header(&lines[i]).is_some()).unwrap_or(end);
    // Up over one block of comments after another, as long as it has only words in it.
    let mut below = own;
    loop {
        let top = (start + 1..below).rev().find(|&i| !lines[i].trim_start().starts_with('#'));
        let Some(blank) = top.filter(|&i| lines[i].trim().is_empty()) else { return own };
        if lines[blank + 1..below].iter().any(|line| commented_name(line).is_some()) {
            return own;
        }
        own = blank + 1;
        below = blank;
    }
}

/// What a comment line holds after its `#`.
fn commented(line: &str) -> Option<&str> {
    line.trim_start().strip_prefix('#').map(str::trim_start)
}

/// The table a commented-out header (`# [table]`) names.
fn commented_header(line: &str) -> Option<&str> {
    commented(line).and_then(header)
}

/// The key a commented-out setting (`# key = value`) is for; None for prose and for a value that goes on below.
fn commented_name(line: &str) -> Option<&str> {
    let (name, value) = commented(line)?.split_once('=')?;
    let name = name.trim();
    (!name.contains(char::is_whitespace) && brackets(strip_comment(value)) == 0).then(|| name.trim_matches('"'))
}

fn commented_key(lines: &[String], key: &str) -> Option<usize> {
    lines.iter().position(|line| commented_name(line) == Some(key.trim_matches('"')))
}

/// Whether table `found` is `table` or one inside it.
fn within(found: &str, table: &str) -> bool {
    let mut parts = table_parts(found);
    table_parts(table).all(|key| parts.next() == Some(key))
}

/// The line ending `text` uses: `\r\n` when it has any, `\n` otherwise.
fn eol(text: &str) -> &'static str {
    if text.contains("\r\n") { "\r\n" } else { "\n" }
}

/// The lines joined with `eol`, ending with one; empty for no lines.
fn join(lines: &[String], eol: &str) -> String {
    if lines.is_empty() {
        return String::new();
    }
    let mut out = lines.join(eol);
    out.push_str(eol);
    out
}

/// The whitespace a line starts with.
fn indentation(line: &str) -> &str {
    &line[..line.len() - line.trim_start().len()]
}

/// A line's trailing comment with the whitespace before it, empty when it has none.
fn comment_tail(line: &str) -> &str {
    let code = strip_comment(line);
    if code.len() == line.len() { "" } else { &line[code.trim_end().len()..] }
}

/// The string a lone TOML string literal stands for; None for anything else.
fn string_literal(literal: &str) -> Option<String> {
    if !literal.starts_with(['"', '\'']) {
        return None;
    }
    let mut table: toml::Table = toml::from_str(&format!("v = {literal}")).ok()?;
    match table.remove("v")? {
        toml::Value::String(value) => Some(value),
        _ => None,
    }
}

/// Keep the original quoting: `[glaze.bit."a.b"]` and `[glaze.bit.a.b]` are different paths.
fn header(line: &str) -> Option<&str> {
    let inner = strip_comment(line).trim().strip_prefix('[')?.strip_suffix(']')?;
    (!inner.starts_with('[')).then_some(inner.trim())
}

fn table_parts(path: &str) -> impl Iterator<Item = std::borrow::Cow<'_, str>> {
    use std::borrow::Cow;
    path.split(unquoted('.')).map(|part| {
        let key = part.trim();
        if key.starts_with('"') && key.contains('\\') {
            return string_literal(key).map_or(Cow::Borrowed(key), Cow::Owned);
        }
        let plain = key
            .strip_prefix('"')
            .and_then(|s| s.strip_suffix('"'))
            .or_else(|| key.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')));
        Cow::Borrowed(plain.unwrap_or(key))
    })
}

fn same_table(found: &str, wanted: &str) -> bool {
    found == wanted || table_parts(found).eq(table_parts(wanted))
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
    line.split_once(unquoted('#')).map_or(line, |(code, _)| code)
}

/// A separator only counts outside literal and basic TOML strings.
fn unquoted(separator: char) -> impl FnMut(char) -> bool {
    let mut quote = None;
    let mut escaped = false;
    move |c| {
        match quote {
            Some(_) if escaped => escaped = false,
            Some('"') if c == '\\' => escaped = true,
            Some(q) if c == q => quote = None,
            None if matches!(c, '"' | '\'') => quote = Some(c),
            None => return c == separator,
            _ => {}
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;

    const FILE: &str = "# my settings\n[bar.main]\nright = [\"clock\"]   # just the clock\n\n[blob]\n# the island\nstyle = \"pill\"\nbits = [\n  \"media\",\n  \"timers\", # later\n]\n\n[keys]\n\"blob.open\" = \"Win+Alt+O\"\n";

    #[test]
    fn root_keys_go_before_every_table() {
        let out = set_root(FILE, "flavour", &string("kuro"));
        assert!(out.starts_with("# my settings\n\nflavour = \"kuro\"\n\n[bar.main]\n"), "{out}");
        let again = set_root(&out, "flavour", &string("mochi"));
        assert_eq!(again, out.replace("kuro", "mochi"), "replaced in place");
        assert_eq!(remove_root(&out, "flavour"), "# my settings\n\n".to_string() + &FILE[14..]);
        assert_eq!(set_root("", "flavour", "\"a\""), "flavour = \"a\"\n");
        assert_eq!(set_root("[glaze]\n", "flavour", "\"a\""), "flavour = \"a\"\n\n[glaze]\n");
        assert_eq!(set_root("# c\n\n[glaze]\n", "flavour", "\"a\""), "# c\n\nflavour = \"a\"\n\n[glaze]\n");
        let commented = "flavour = \"kuro\" # dark\r\n[glaze]\r\nflavour = 1\r\n";
        assert_eq!(
            set_root(commented, "flavour", "\"yuzu\""),
            "flavour = \"yuzu\" # dark\r\n[glaze]\r\nflavour = 1\r\n"
        );
        assert_eq!(remove_root("[glaze]\nflavour = 1\n", "flavour"), "[glaze]\nflavour = 1\n", "only root keys");
    }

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
    fn quoted_effect_ids_keep_their_own_spaces_dots_and_escapes() {
        let text = "[glaze.bit.\"a . b\"]\nblur = 4\n[glaze.bit.'a.b'] # two\nblur = 8\n[glaze.bit.\"a\\u0023b\"]\nblur = 12\n";
        let out = set(text, "glaze.bit.\"a.b\"", "blur", "20");
        assert_eq!(out, text.replace("blur = 8", "blur = 20"));
        assert_eq!(remove(&out, "glaze.bit.'a#b'", "blur"), out.replace("blur = 12\n", ""));
        assert_eq!(remove_table(&out, "glaze.bit.a"), out);
        assert_eq!(remove_table(&out, "glaze.bit.\"a.b\""), out.replace("[glaze.bit.'a.b'] # two\nblur = 20\n", ""));
    }

    #[test]
    fn comments_and_strings_do_not_confuse_it() {
        let text = "[blob]\n# style = \"hidden\"\nwidth = 160 # [not an array\nrest = \"a # b\"\n";
        let out = set(text, "blob", "style", &string("notch"));
        assert!(out.starts_with("[blob]\n# style = \"hidden\"\nstyle = \"notch\"\nwidth"), "{out}");
        let out = set(text, "blob", "width", "200");
        assert!(out.contains("width = 200 # [not an array\nrest"), "{out}");
        assert_eq!(remove(text, "puff", "stay"), text, "no such table: unchanged");
        assert_eq!(remove(text, "blob", "peek"), text, "no such key: unchanged");
    }

    #[test]
    fn settings_go_beside_their_line_in_the_template() {
        use crate::config::TEMPLATE;
        for (table, key, value) in [
            ("bar.main", "thickness", "40"),
            ("blob", "style", "\"notch\""),
            ("puff", "show", "[]"),
            ("pop", "enabled", "false"),
            ("snap", "gap", "4"),
            ("snap.screens", "2", "\"thirds\""),
            ("glaze", "motion", "false"),
            ("glaze.blob", "blur", "4"),
            ("keys", "\"pop.open\"", "\"Win+Space\""),
            ("keys", "\"tune.open\"", "\"Win+Alt+T\""),
            ("bit.status", "tiles", "[\"wifi\"]"),
        ] {
            let out = set(TEMPLATE, table, key, value);
            assert_eq!(Config::parse(&out).unwrap(), Config::parse(&set("", table, key, value)).unwrap(), "{table}");
            assert_ne!(Config::parse(&out).unwrap(), Config::default(), "{table}");
            let kept = |line: &&str| out.contains(line.trim_start_matches("# "));
            assert!(TEMPLATE.lines().all(|line| kept(&line)), "{table}: every comment stays");
            assert_eq!(remove(&out, table, key), TEMPLATE.replacen(&format!("# [{table}]"), &format!("[{table}]"), 1));
        }
        let out = set(TEMPLATE, "glaze", "blur", "30");
        assert!(out.contains("backdrop\nblur = 30\n# tint_opacity"), "{out}");
        let out = set(TEMPLATE, "keys", "\"tune.open\"", "\"Win+Alt+T\"");
        assert!(out.contains("for no shortcut\n\"tune.open\" = \"Win+Alt+T\"\n\n# ---"), "{out}");
        let out = remove_table(&out, "keys");
        assert!(out.contains("\n# A profile changes") && out.contains("\n# [bit.ai]"), "{out}");
        assert_eq!(Config::parse(&out).unwrap(), Config::default());
        let out = set_root(TEMPLATE, "flavour", "\"kuro\"");
        assert!(out.contains("goes over it\nflavour = \"kuro\"\n\n"), "{out}");
        assert_eq!(remove_root(&out, "flavour"), TEMPLATE);
    }

    #[test]
    fn headings_stay_with_what_is_below_them() {
        let text = "[a]\nx = 1\n# y = 2\n\n# ---\n# Second part\n# ---\n\n# About it.\n[b]\nz = 3\n";
        let below = "\n# ---\n# Second part\n# ---\n\n# About it.\n[b]\nz = 3\n";
        assert_eq!(set(text, "a", "w", "4"), format!("[a]\nx = 1\n# y = 2\nw = 4\n{below}"));
        assert_eq!(remove_table(text, "a"), below.trim_start());
        let off = text.replace("[b]\nz", "# [b]\n# z");
        assert!(set(&off, "a", "w", "4").starts_with("[a]\nx = 1\n# y = 2\nw = 4\n\n# ---"));
        // A commented-out setting further down is still the table's own.
        let text = "[a]\nx = 1\n\n# Or this:\n# y = 2\n\n[b]\nz = 3\n";
        assert_eq!(set(text, "a", "w", "4"), "[a]\nx = 1\n\n# Or this:\n# y = 2\nw = 4\n\n[b]\nz = 3\n");
    }

    #[test]
    fn a_table_goes_with_settings_below_a_commented_out_one() {
        let text = "[a]\nx = 1\n\n[glaze]\nblur = 2\n# [old]\nmotion = false\n\n[b]\ny = 1\n";
        assert_eq!(remove_table(text, "glaze"), "[a]\nx = 1\n\n[b]\ny = 1\n");
    }

    #[test]
    fn keeps_trailing_comments_and_indentation() {
        let text = "[glaze]\n  colour = \"dark\" # easy\nmotion = true\n";
        let out = set(text, "glaze", "colour", &string("accent"));
        assert_eq!(out, "[glaze]\n  colour = \"accent\" # easy\nmotion = true\n");
        assert_eq!(Config::parse(&out).unwrap().glaze.colour.get_ref(), "accent");
        let out = set(FILE, "bar.main", "right", &strings(&["power"]));
        assert!(out.contains("right = [\"power\"]   # just the clock\n"), "{out}");
        let out = set(FILE, "blob", "bits", "[]");
        assert!(out.contains("bits = []\n\n[keys]"), "{out}");
    }

    #[test]
    fn keeps_crlf_line_endings() {
        let text = FILE.replace('\n', "\r\n");
        let out = set(&text, "blob", "style", &string("notch"));
        assert_eq!(out, set(FILE, "blob", "style", &string("notch")).replace('\n', "\r\n"));
        let out = set(&out, "glaze", "motion", "false");
        assert!(out.ends_with("\r\n\r\n[glaze]\r\nmotion = false\r\n") && !out.replace("\r\n", "").contains('\n'));
        assert!(!Config::parse(&out).unwrap().glaze.motion);
        let out = remove(&text, "keys", "\"blob.open\"");
        assert!(out.ends_with("]\r\n\r\n[keys]\r\n") && !out.replace("\r\n", "").contains('\n'), "{out:?}");
        let out = set_strings(&text, "blob", "bits", &["timers", "clipboard"]);
        assert!(out.contains("bits = [\r\n  \"timers\", # later\r\n  \"clipboard\",\r\n]\r\n"), "{out:?}");
        let out = remove_table(&text, "blob");
        assert_eq!(
            out,
            "# my settings\r\n[bar.main]\r\nright = [\"clock\"]   # just the clock\r\n\r\n[keys]\r\n\"blob.open\" = \"Win+Alt+O\"\r\n"
        );
    }

    fn bits(text: &str) -> Vec<String> {
        Config::parse(text).unwrap().blob.bits.iter().map(|b| b.get_ref().clone()).collect()
    }

    #[test]
    fn set_strings_keeps_a_multi_line_layout() {
        let text = "[blob]\nbits = [ # what shows\n  # music first\n  \"media\"\n  \"timers\", # later\n  # cut\n  'clipboard',\n  # end\n] # done\n";
        // Adding: a new line with the same indentation; every item gets a comma.
        let out = set_strings(text, "blob", "bits", &["media", "timers", "clipboard", "power"]);
        assert_eq!(
            out,
            "[blob]\nbits = [ # what shows\n  # music first\n  \"media\",\n  \"timers\", # later\n  # cut\n  'clipboard',\n  \"power\",\n  # end\n] # done\n"
        );
        assert_eq!(bits(&out), ["media", "timers", "clipboard", "power"]);
        // Removing: the line goes, its comment moves on to the next item that stays.
        let out = set_strings(text, "blob", "bits", &["media", "clipboard"]);
        assert_eq!(
            out,
            "[blob]\nbits = [ # what shows\n  # music first\n  \"media\",\n  # cut\n  'clipboard',\n  # end\n] # done\n"
        );
        assert_eq!(bits(&out), ["media", "clipboard"]);
        // Reordering: each item takes its comments along.
        let out = set_strings(text, "blob", "bits", &["clipboard", "timers", "media"]);
        assert_eq!(
            out,
            "[blob]\nbits = [ # what shows\n  # cut\n  'clipboard',\n  \"timers\", # later\n  # music first\n  \"media\",\n  # end\n] # done\n"
        );
        assert_eq!(bits(&out), ["clipboard", "timers", "media"]);
        // Emptying keeps the frame and the closing comments.
        let out = set_strings(text, "blob", "bits", &[] as &[&str]);
        assert_eq!(out, "[blob]\nbits = [ # what shows\n  # music first\n  # cut\n  # end\n] # done\n");
        assert!(out.parse::<toml::Table>().unwrap()["blob"]["bits"].as_array().unwrap().is_empty());
        // No items before: four spaces.
        let out = set_strings("[blob]\nbits = [\n]\n", "blob", "bits", &["media"]);
        assert_eq!(out, "[blob]\nbits = [\n    \"media\",\n]\n");
    }

    #[test]
    fn set_strings_falls_back_to_one_line() {
        let out = set_strings(FILE, "bar.main", "right", &["clock", "power"]);
        assert!(out.contains("right = [\"clock\", \"power\"]   # just the clock\n"), "{out}");
        let text = "[blob]\nbits = [\n  \"media\", \"timers\",\n]\n";
        assert_eq!(set_strings(text, "blob", "bits", &["power"]), "[blob]\nbits = [\"power\"]\n");
        assert_eq!(set_strings("", "blob", "bits", &["power"]), "[blob]\nbits = [\"power\"]\n");
    }

    #[test]
    fn removes_a_table_and_the_tables_inside_it() {
        let text = "[keys]\n\"blob.open\" = \"Win+Alt+O\"\n\n[profile.work]\nscreens = 2\n\n[profile.work.glaze]\nmotion = false\n\n[profile.workshop]\nscreens = 1\n\n# the bar at work\n[profile.work.bar.main]\nedge = \"bottom\"\n\n# looks\n[glaze]\nmotion = true\n";
        let out = remove_table(text, "profile.work");
        assert_eq!(
            out,
            "[keys]\n\"blob.open\" = \"Win+Alt+O\"\n\n[profile.workshop]\nscreens = 1\n\n# looks\n[glaze]\nmotion = true\n"
        );
        assert_eq!(remove_table(text, "profile.home"), text);
        assert_eq!(remove_table("[glaze]\nmotion = true\n", "glaze"), "");
        assert_eq!(remove_table("[a]\nx = 1\n\n[glaze]\nmotion = true\n", "glaze"), "[a]\nx = 1\n");
    }

    #[test]
    fn strings_are_escaped() {
        assert_eq!(string("a \"b\" \\ c\n"), "\"a \\\"b\\\" \\\\ c\\n\"");
        assert_eq!(strings(&["x", "y"]), "[\"x\", \"y\"]");
        assert_eq!(strings::<&str>(&[]), "[]");
    }
}
