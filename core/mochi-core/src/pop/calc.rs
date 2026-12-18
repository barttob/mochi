//! Pop's calculator: arithmetic typed as text (`2 * (3 + 4)`, `sqrt(2)`, `15% of 80`, `255 in hex`), worked out as
//! `f64`.

use super::Answer;
use std::f64::consts::{E, PI, TAU};

/// The answer to an expression: None when the text is not one, is only a number (`42`), or has no finite result
/// (division by zero). A lone constant (`pi`) counts as a number; `0xff` and `255 in hex` are answered.
pub fn evaluate(text: &str) -> Option<Answer> {
    let typed = text.trim();
    let (expression, base) = split_base(typed);
    let (value, worked) = run(expression)?;
    if !worked && base.is_none() {
        return None;
    }
    let result = match base {
        Some(base) => in_base(value, base)?,
        None => format_number(value),
    };
    Some(Answer { title: format!("= {result}"), subtitle: typed.to_string(), copy: result })
}

/// The value of an expression, a lone number included; None when it is not one or the result is not finite. Unit
/// conversions use it for their amounts.
pub fn value(text: &str) -> Option<f64> {
    run(text.trim()).map(|(value, _)| value)
}

/// A number as Pop shows it: up to 10 significant digits without trailing zeros, whole numbers below 10^15 exactly,
/// and an exponent (`1.5e20`) only outside 10^-6..10^15. `-0` is `0`.
pub fn format_number(value: f64) -> String {
    if value == 0.0 || !value.is_finite() {
        return if value.is_finite() { "0".to_string() } else { value.to_string() };
    }
    let size = value.abs();
    if value.fract() == 0.0 && size < 1e15 {
        return format!("{}", value as i64);
    }
    if !(1e-6..1e15).contains(&size) {
        let text = format!("{value:.9e}");
        let (mantissa, exponent) = text.split_once('e').unwrap_or((&text, "0"));
        return format!("{}e{exponent}", trim_zeros(mantissa));
    }
    let digits = size.log10().floor() as i32 + 1;
    let decimals = (10 - digits).clamp(0, 20) as usize;
    let text = format!("{value:.decimals$}");
    let text = trim_zeros(&text);
    if text == "-0" { "0".to_string() } else { text.to_string() }
}

fn trim_zeros(text: &str) -> &str {
    if text.contains('.') { text.trim_end_matches('0').trim_end_matches('.') } else { text }
}

/// A number base a result can be shown in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Base {
    Binary,
    Octal,
    Decimal,
    Hex,
}

/// Splits a trailing `in hex`, `to bin`, `as dec` … from the expression.
fn split_base(text: &str) -> (&str, Option<Base>) {
    let mut words = text.rsplitn(3, char::is_whitespace);
    let (Some(name), Some(joiner), Some(rest)) = (words.next(), words.next(), words.next()) else {
        return (text, None);
    };
    if !["in", "to", "as"].iter().any(|j| joiner.eq_ignore_ascii_case(j)) {
        return (text, None);
    }
    let base = match name.to_ascii_lowercase().as_str() {
        "hex" | "hexadecimal" => Base::Hex,
        "bin" | "binary" => Base::Binary,
        "oct" | "octal" => Base::Octal,
        "dec" | "decimal" => Base::Decimal,
        _ => return (text, None),
    };
    (rest.trim_end(), Some(base))
}

/// A whole number in a base, e.g. `0xff`, `-0b101`; None for fractions and numbers too large.
fn in_base(value: f64, base: Base) -> Option<String> {
    if value.fract() != 0.0 || value.abs() >= 9.007_199_254_740_992e15 {
        return None;
    }
    let whole = value as i64;
    let (sign, size) = (if whole < 0 { "-" } else { "" }, whole.unsigned_abs());
    Some(match base {
        Base::Hex => format!("{sign}0x{size:x}"),
        Base::Binary => format!("{sign}0b{size:b}"),
        Base::Octal => format!("{sign}0o{size:o}"),
        Base::Decimal => format!("{sign}{size}"),
    })
}

/// Parses and works out `text`: the value and whether anything was worked out (an operator, a function, `of`, or a
/// hex, octal or binary literal) rather than one plain number.
fn run(text: &str) -> Option<(f64, bool)> {
    if text.is_empty() || looks_like_date(text) {
        return None;
    }
    let tokens = tokens(text)?;
    let mut parser = Parser { tokens: &tokens, at: 0, worked: false };
    let value = parser.expression(0)?;
    (parser.at == tokens.len() && value.is_finite()).then_some((value, parser.worked))
}

/// `2026-12-18` is a date, not a subtraction.
fn looks_like_date(text: &str) -> bool {
    let parts: Vec<&str> = text.split('-').collect();
    parts.len() == 3
        && parts.iter().all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
        && parts[0].len() == 4
}

#[derive(Clone, Debug, PartialEq)]
enum Token {
    /// A number and whether it was written in another base (`0xff`).
    Number(f64, bool),
    Name(String),
    Op(char),
    Open,
    Close,
    Comma,
}

fn tokens(text: &str) -> Option<Vec<Token>> {
    let bytes: Vec<char> = text.chars().collect();
    let mut tokens = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let c = bytes[i];
        match c {
            ' ' | '\t' => i += 1,
            '0'..='9' | '.' => {
                let (number, based, used) = number(&bytes[i..])?;
                tokens.push(Token::Number(number, based));
                i += used;
            }
            'a'..='z' | 'A'..='Z' | 'π' => {
                let start = i;
                while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == 'π') {
                    i += 1;
                }
                let name: String = bytes[start..i].iter().collect::<String>().to_ascii_lowercase();
                tokens.push(Token::Name(if name == "π" { "pi".to_string() } else { name }));
            }
            '*' if bytes.get(i + 1) == Some(&'*') => {
                tokens.push(Token::Op('^'));
                i += 2;
            }
            '+' | '-' | '*' | '/' | '%' | '^' => {
                tokens.push(Token::Op(c));
                i += 1;
            }
            '×' | '·' => {
                tokens.push(Token::Op('*'));
                i += 1;
            }
            '÷' => {
                tokens.push(Token::Op('/'));
                i += 1;
            }
            '−' => {
                tokens.push(Token::Op('-'));
                i += 1;
            }
            '(' => {
                tokens.push(Token::Open);
                i += 1;
            }
            ')' => {
                tokens.push(Token::Close);
                i += 1;
            }
            ',' => {
                tokens.push(Token::Comma);
                i += 1;
            }
            _ => return None,
        }
    }
    Some(tokens)
}

/// A number at the start of `chars`: its value, whether it was in another base, and how many characters it took.
fn number(chars: &[char]) -> Option<(f64, bool, usize)> {
    let radix = match chars {
        ['0', 'x' | 'X', ..] => Some(16),
        ['0', 'b' | 'B', ..] => Some(2),
        ['0', 'o' | 'O', ..] => Some(8),
        _ => None,
    };
    if let Some(radix) = radix {
        let digits = chars[2..].iter().take_while(|c| c.is_digit(radix)).count();
        let text: String = chars[2..2 + digits].iter().collect();
        let value = u64::from_str_radix(&text, radix).ok()?;
        return Some((value as f64, true, 2 + digits));
    }
    let mut end = chars.iter().take_while(|c| c.is_ascii_digit() || **c == '.').count();
    if let Some('e' | 'E') = chars.get(end) {
        let sign = usize::from(matches!(chars.get(end + 1), Some('+' | '-')));
        let digits = chars[end + 1 + sign..].iter().take_while(|c| c.is_ascii_digit()).count();
        if digits > 0 {
            end += 1 + sign + digits;
        }
    }
    if chars.get(end).is_some_and(|c| c.is_ascii_alphanumeric()) {
        return None;
    }
    let text: String = chars[..end].iter().collect();
    Some((text.parse().ok()?, false, end))
}

struct Parser<'a> {
    tokens: &'a [Token],
    at: usize,
    worked: bool,
}

/// Binding power of a binary operator: left and right.
fn power(op: char) -> Option<(u8, u8)> {
    match op {
        '+' | '-' => Some((1, 2)),
        '*' | '/' | '%' => Some((3, 4)),
        '^' => Some((8, 7)),
        _ => None,
    }
}

/// Binding power unary minus gives its operand: below `^`, so `-2^2` is -4.
const UNARY: u8 = 6;

impl Parser<'_> {
    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.at)
    }

    fn next(&mut self) -> Option<&Token> {
        let token = self.tokens.get(self.at);
        self.at += 1;
        token
    }

    fn expression(&mut self, min: u8) -> Option<f64> {
        let mut left = self.operand()?;
        while let Some(Token::Op(op)) = self.peek().cloned() {
            let (left_power, right_power) = power(op)?;
            if left_power < min {
                break;
            }
            self.at += 1;
            // `15% of 80`: a percentage of what follows, as tight as multiplication.
            if op == '%' && matches!(self.peek(), Some(Token::Name(name)) if name == "of") {
                self.at += 1;
                let right = self.expression(right_power)?;
                left = left / 100.0 * right;
                self.worked = true;
                continue;
            }
            let right = self.expression(right_power)?;
            left = match op {
                '+' => left + right,
                '-' => left - right,
                '*' => left * right,
                '/' if right == 0.0 => return None,
                '/' => left / right,
                '%' if right == 0.0 => return None,
                '%' => left % right,
                _ => left.powf(right),
            };
            self.worked = true;
        }
        Some(left)
    }

    fn operand(&mut self) -> Option<f64> {
        match self.next()?.clone() {
            Token::Number(value, based) => {
                self.worked |= based;
                Some(value)
            }
            Token::Op('-') => Some(-self.expression(UNARY)?),
            Token::Op('+') => self.expression(UNARY),
            Token::Open => {
                let value = self.expression(0)?;
                (self.next()? == &Token::Close).then_some(value)
            }
            Token::Name(name) => match name.as_str() {
                "pi" => Some(PI),
                "e" => Some(E),
                "tau" => Some(TAU),
                _ => self.call(&name),
            },
            _ => None,
        }
    }

    fn call(&mut self, name: &str) -> Option<f64> {
        if self.next()? != &Token::Open {
            return None;
        }
        let mut args = Vec::new();
        if self.peek() == Some(&Token::Close) {
            self.at += 1;
        } else {
            loop {
                args.push(self.expression(0)?);
                match self.next()? {
                    Token::Comma => {}
                    Token::Close => break,
                    _ => return None,
                }
            }
        }
        let one = |f: fn(f64) -> f64| (args.len() == 1).then(|| f(args[0]));
        let value = match name {
            "sqrt" => one(f64::sqrt),
            "cbrt" => one(f64::cbrt),
            "abs" => one(f64::abs),
            "round" => one(f64::round),
            "floor" => one(f64::floor),
            "ceil" => one(f64::ceil),
            "ln" => one(f64::ln),
            "log" => one(f64::log10),
            "log2" => one(f64::log2),
            "exp" => one(f64::exp),
            "sin" => one(f64::sin),
            "cos" => one(f64::cos),
            "tan" => one(f64::tan),
            "asin" => one(f64::asin),
            "acos" => one(f64::acos),
            "atan" => one(f64::atan),
            "min" => args.iter().copied().reduce(f64::min),
            "max" => args.iter().copied().reduce(f64::max),
            _ => None,
        }?;
        self.worked = true;
        value.is_finite().then_some(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn result(text: &str) -> Option<String> {
        evaluate(text).map(|answer| answer.copy)
    }

    #[test]
    fn arithmetic_follows_precedence() {
        assert_eq!(result("2 + 3 * 4").as_deref(), Some("14"));
        assert_eq!(result("(2 + 3) * 4").as_deref(), Some("20"));
        assert_eq!(result("2 ^ 3 ^ 2").as_deref(), Some("512"));
        assert_eq!(result("2**10").as_deref(), Some("1024"));
        assert_eq!(result("-2^2").as_deref(), Some("-4"));
        assert_eq!(result("10 % 3").as_deref(), Some("1"));
        assert_eq!(result("7 / 2").as_deref(), Some("3.5"));
        assert_eq!(result("1e3 + 1").as_deref(), Some("1001"));
        assert_eq!(result("0.1 + 0.2").as_deref(), Some("0.3"));
        assert_eq!(result("6 × 7").as_deref(), Some("42"));
    }

    #[test]
    fn functions_constants_and_percentages() {
        assert_eq!(result("sqrt(16)").as_deref(), Some("4"));
        assert_eq!(result("max(1, 7, 3) - min(4, 2)").as_deref(), Some("5"));
        assert_eq!(result("log(1000)").as_deref(), Some("3"));
        assert_eq!(result("2 * pi").as_deref(), Some("6.283185307"));
        assert_eq!(result("cos(0)").as_deref(), Some("1"));
        assert_eq!(result("15% of 80").as_deref(), Some("12"));
        assert_eq!(result("15% of 80 + 1").as_deref(), Some("13"));
    }

    #[test]
    fn bases_convert_whole_numbers() {
        assert_eq!(result("0xff").as_deref(), Some("255"));
        assert_eq!(result("255 in hex").as_deref(), Some("0xff"));
        assert_eq!(result("0b101 + 1 to bin").as_deref(), Some("0b110"));
        assert_eq!(result("0x10 in dec").as_deref(), Some("16"));
        assert_eq!(result("1.5 in hex"), None);
    }

    #[test]
    fn answers_show_the_expression() {
        let answer = evaluate(" 2+2 ").unwrap();
        assert_eq!(answer, Answer { title: "= 4".into(), subtitle: "2+2".into(), copy: "4".into() });
    }

    #[test]
    fn non_expressions_give_none() {
        for text in ["42", "-5", "(42)", "pi", "1e3", "", "notepad", "2 +", "1 / 0", "5 % 0", "sqrt(-1)", "2026-12-18"]
        {
            assert_eq!(evaluate(text), None, "{text}");
        }
        assert_eq!(value("42"), Some(42.0));
        assert_eq!(value("2 * 3"), Some(6.0));
    }

    #[test]
    fn numbers_format_plainly() {
        assert_eq!(format_number(-0.0), "0");
        assert_eq!(format_number(123456789012.0), "123456789012");
        assert_eq!(format_number(1.0 / 3.0), "0.3333333333");
        assert_eq!(format_number(0.000001), "0.000001");
        assert_eq!(format_number(1.5e20), "1.5e20");
        assert_eq!(format_number(2.5e-9), "2.5e-9");
        assert_eq!(format_number(-1234.5), "-1234.5");
        assert_eq!(format_number(-0.00000000001), "-1e-11");
    }
}
