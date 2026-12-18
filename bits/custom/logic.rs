//! Turning a custom Bit's output into text: templates and fields from JSON or `key=value` lines.

use mochi_core::json::{self, Json};

/// Named values a template can use: a JSON object's fields flattened with dots (`a.b`, `list.0`), or else
/// `key=value` and `key: value` lines.
pub fn fields(output: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    if let Some(json @ Json::Object(_)) = json::parse(output) {
        flatten(&json, String::new(), &mut out);
        return out;
    }
    for line in output.lines() {
        let Some(split) = line.find(['=', ':']) else { continue };
        let key = line[..split].trim();
        if !key.is_empty() {
            out.push((key.to_string(), line[split + 1..].trim().to_string()));
        }
    }
    out
}

fn flatten(value: &Json, prefix: String, out: &mut Vec<(String, String)>) {
    let join = |key: &str| if prefix.is_empty() { key.to_string() } else { format!("{prefix}.{key}") };
    match value {
        Json::Object(fields) => fields.iter().for_each(|(key, v)| flatten(v, join(key), out)),
        Json::Array(items) => items.iter().enumerate().for_each(|(i, v)| flatten(v, join(&i.to_string()), out)),
        Json::Null => out.push((prefix, String::new())),
        Json::Bool(b) => out.push((prefix, b.to_string())),
        Json::Number(n) => out.push((prefix, n.clone())),
        Json::String(s) => out.push((prefix, s.clone())),
    }
}

/// Fills `{output}`, `{line1}`… and field placeholders; `{{` and `}}` are braces; unknown placeholders are empty.
pub fn render(template: &str, output: &str, fields: &[(String, String)]) -> String {
    let mut out = String::new();
    let mut rest = template;
    while let Some(i) = rest.find(['{', '}']) {
        out.push_str(&rest[..i]);
        let brace = rest.as_bytes()[i];
        let after = &rest[i + 1..];
        if after.as_bytes().first() == Some(&brace) {
            out.push(brace as char);
            rest = &after[1..];
            continue;
        }
        match (brace, after.find('}')) {
            (b'{', Some(end)) if is_name(&after[..end]) => {
                out.push_str(lookup(&after[..end], output, fields));
                rest = &after[end + 1..];
            }
            _ => {
                out.push(brace as char);
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// Placeholder names are letters, digits, `.`, `_` and `-`; anything else in braces is literal text.
fn is_name(text: &str) -> bool {
    !text.is_empty() && text.chars().all(|c| c.is_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

fn lookup<'a>(name: &str, output: &'a str, fields: &'a [(String, String)]) -> &'a str {
    if name == "output" {
        return output.trim();
    }
    if let Some(n) = name.strip_prefix("line").and_then(|n| n.parse::<usize>().ok()).filter(|&n| n > 0) {
        return output.lines().nth(n - 1).map_or("", str::trim_end);
    }
    fields.iter().find(|(key, _)| key == name).map_or("", |(_, value)| value.as_str())
}

/// The first `count` non-empty lines of the output.
pub fn first_lines(output: &str, count: usize) -> Vec<&str> {
    output.lines().map(str::trim_end).filter(|l| !l.trim().is_empty()).take(count).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pairs(list: &[(&str, &str)]) -> Vec<(String, String)> {
        list.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
    }

    #[test]
    fn flattens_json_objects() {
        let output = r#"{"vpn": {"up": true, "name": "Work", "ping": 12.5}, "list": ["a", null]}"#;
        assert_eq!(
            fields(output),
            pairs(&[("vpn.up", "true"), ("vpn.name", "Work"), ("vpn.ping", "12.5"), ("list.0", "a"), ("list.1", "")])
        );
    }

    #[test]
    fn reads_key_value_lines() {
        let output = "state=up\nname: Work VPN\nno separator here\n=orphan\nurl: http://x\n";
        assert_eq!(fields(output), pairs(&[("state", "up"), ("name", "Work VPN"), ("url", "http://x")]));
        assert!(fields("[1, 2]").is_empty());
    }

    #[test]
    fn renders_templates() {
        let output = "  up\nsecond  \n";
        let f = pairs(&[("a.b", "7")]);
        assert_eq!(render("{output}", output, &f), "up\nsecond");
        assert_eq!(render("{line2}|{line3}|{line0}", output, &f), "second||");
        assert_eq!(render("v{a.b} {{x}} {missing}", output, &f), "v7 {x} ");
        assert_eq!(render("open { and } close", output, &f), "open { and } close");
        assert_eq!(first_lines("a\n\nb\nc", 2), ["a", "b"]);
    }
}
