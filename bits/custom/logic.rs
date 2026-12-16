//! Turning a custom Bit's output into text: templates, fields from JSON or `key=value` lines, and a small JSON reader.

/// A JSON value. Numbers keep the text they were written with.
#[derive(Clone, Debug, PartialEq)]
pub enum Json {
    Null,
    Bool(bool),
    Number(String),
    String(String),
    Array(Vec<Json>),
    Object(Vec<(String, Json)>),
}

/// Reads one JSON value filling the whole text (surrounding white space allowed).
pub fn parse_json(text: &str) -> Option<Json> {
    let mut reader = Reader { bytes: text.as_bytes(), at: 0 };
    let value = reader.value(0)?;
    reader.space();
    (reader.at == reader.bytes.len()).then_some(value)
}

/// Deepest nesting accepted, so hostile output cannot exhaust the stack.
const MAX_DEPTH: usize = 64;

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    fn space(&mut self) {
        while self.bytes.get(self.at).is_some_and(|b| b.is_ascii_whitespace()) {
            self.at += 1;
        }
    }

    fn eat(&mut self, byte: u8) -> bool {
        self.space();
        let found = self.bytes.get(self.at) == Some(&byte);
        if found {
            self.at += 1;
        }
        found
    }

    fn word(&mut self, word: &str, value: Json) -> Option<Json> {
        self.bytes[self.at..].starts_with(word.as_bytes()).then(|| {
            self.at += word.len();
            value
        })
    }

    fn value(&mut self, depth: usize) -> Option<Json> {
        if depth > MAX_DEPTH {
            return None;
        }
        self.space();
        match *self.bytes.get(self.at)? {
            b'n' => self.word("null", Json::Null),
            b't' => self.word("true", Json::Bool(true)),
            b'f' => self.word("false", Json::Bool(false)),
            b'"' => self.string().map(Json::String),
            b'[' => {
                self.at += 1;
                let mut items = Vec::new();
                if self.eat(b']') {
                    return Some(Json::Array(items));
                }
                loop {
                    items.push(self.value(depth + 1)?);
                    if self.eat(b']') {
                        return Some(Json::Array(items));
                    }
                    if !self.eat(b',') {
                        return None;
                    }
                }
            }
            b'{' => {
                self.at += 1;
                let mut fields = Vec::new();
                if self.eat(b'}') {
                    return Some(Json::Object(fields));
                }
                loop {
                    self.space();
                    let key = self.string()?;
                    if !self.eat(b':') {
                        return None;
                    }
                    fields.push((key, self.value(depth + 1)?));
                    if self.eat(b'}') {
                        return Some(Json::Object(fields));
                    }
                    if !self.eat(b',') {
                        return None;
                    }
                }
            }
            b'-' | b'0'..=b'9' => self.number(),
            _ => None,
        }
    }

    fn number(&mut self) -> Option<Json> {
        let start = self.at;
        let digits = |r: &mut Self| {
            let from = r.at;
            while r.bytes.get(r.at).is_some_and(u8::is_ascii_digit) {
                r.at += 1;
            }
            r.at > from
        };
        if self.bytes[self.at] == b'-' {
            self.at += 1;
        }
        if self.bytes.get(self.at) == Some(&b'0') {
            self.at += 1;
        } else if !digits(self) {
            return None;
        }
        if self.bytes.get(self.at) == Some(&b'.') {
            self.at += 1;
            if !digits(self) {
                return None;
            }
        }
        if matches!(self.bytes.get(self.at), Some(b'e' | b'E')) {
            self.at += 1;
            if matches!(self.bytes.get(self.at), Some(b'+' | b'-')) {
                self.at += 1;
            }
            if !digits(self) {
                return None;
            }
        }
        let text = std::str::from_utf8(&self.bytes[start..self.at]).ok()?;
        Some(Json::Number(text.to_string()))
    }

    fn hex4(&mut self) -> Option<u32> {
        let text = std::str::from_utf8(self.bytes.get(self.at..self.at + 4)?).ok()?;
        self.at += 4;
        u32::from_str_radix(text, 16).ok()
    }

    /// A string starting at the opening quote.
    fn string(&mut self) -> Option<String> {
        if self.bytes.get(self.at) != Some(&b'"') {
            return None;
        }
        self.at += 1;
        let mut out = Vec::new();
        loop {
            let byte = *self.bytes.get(self.at)?;
            self.at += 1;
            match byte {
                b'"' => return String::from_utf8(out).ok(),
                b'\\' => {
                    let escape = *self.bytes.get(self.at)?;
                    self.at += 1;
                    let c = match escape {
                        b'"' => '"',
                        b'\\' => '\\',
                        b'/' => '/',
                        b'b' => '\u{8}',
                        b'f' => '\u{c}',
                        b'n' => '\n',
                        b'r' => '\r',
                        b't' => '\t',
                        b'u' => {
                            let high = self.hex4()?;
                            let code = if (0xD800..0xDC00).contains(&high) {
                                if !self.bytes[self.at..].starts_with(b"\\u") {
                                    return None;
                                }
                                self.at += 2;
                                let low = self.hex4()?;
                                if !(0xDC00..0xE000).contains(&low) {
                                    return None;
                                }
                                0x10000 + ((high - 0xD800) << 10) + (low - 0xDC00)
                            } else {
                                high
                            };
                            char::from_u32(code)?
                        }
                        _ => return None,
                    };
                    out.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes());
                }
                0..=0x1F => return None,
                _ => out.push(byte),
            }
        }
    }
}

/// Named values a template can use: a JSON object's fields flattened with dots (`a.b`, `list.0`), or else
/// `key=value` and `key: value` lines.
pub fn fields(output: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    if let Some(json @ Json::Object(_)) = parse_json(output) {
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
    fn parses_json() {
        assert_eq!(parse_json(" null "), Some(Json::Null));
        assert_eq!(
            parse_json("[true, false, -1.5e3, 0]"),
            Some(Json::Array(vec![
                Json::Bool(true),
                Json::Bool(false),
                Json::Number("-1.5e3".into()),
                Json::Number("0".into()),
            ]))
        );
        assert_eq!(parse_json(r#""a\"b\\c\n\u00e9\ud83d\ude00""#), Some(Json::String("a\"b\\c\né😀".into())));
        assert_eq!(
            parse_json(r#"{"a": {}, "b": []}"#),
            Some(Json::Object(vec![("a".into(), Json::Object(vec![])), ("b".into(), Json::Array(vec![])),]))
        );
        for bad in ["", "{", "[1,]", "{\"a\" 1}", "01", "1.", "tru", "\"\\x\"", "\"\\ud800\"", "[1] 2", "\"a\nb\""] {
            assert_eq!(parse_json(bad), None, "{bad}");
        }
        assert_eq!(parse_json(&"[".repeat(1000)), None);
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
