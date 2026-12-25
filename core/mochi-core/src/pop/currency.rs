//! Pop's currency conversions: `100 eur in pln`, `$20 to zł`, `usd in gbp`, and `50 usd` into the user's own money, with
//! the European Central Bank's daily reference rates.

use super::Answer;
use super::calc::{format_number, value};
use super::units::joiner;

/// Every currency the bank gives a rate for, and the euro: its code, then the other ways to type it, in lower case.
const CURRENCIES: &[(&str, &[&str])] = &[
    ("EUR", &["€", "euro", "euros"]),
    ("USD", &["$", "us$", "dollar", "dollars", "us dollar", "us dollars"]),
    ("GBP", &["£", "pound", "pounds", "quid", "sterling"]),
    ("PLN", &["zł", "zl", "zloty", "zlotys", "zloties", "złoty", "złote", "złotych"]),
    ("CHF", &["franc", "francs", "swiss franc", "swiss francs"]),
    ("JPY", &["¥", "yen"]),
    ("CZK", &["kč", "czech koruna", "czech crowns"]),
    ("SEK", &["swedish krona", "swedish crowns"]),
    ("NOK", &["norwegian krone", "norwegian crowns"]),
    ("DKK", &["danish krone", "danish crowns"]),
    ("ISK", &["icelandic krona"]),
    ("HUF", &["ft", "forint", "forints"]),
    ("RON", &["lei", "leu"]),
    ("TRY", &["₺", "lira", "liras"]),
    ("AUD", &["a$", "australian dollar", "australian dollars"]),
    ("NZD", &["nz$", "new zealand dollar", "new zealand dollars"]),
    ("CAD", &["c$", "canadian dollar", "canadian dollars"]),
    ("HKD", &["hk$", "hong kong dollar", "hong kong dollars"]),
    ("SGD", &["s$", "singapore dollar", "singapore dollars"]),
    ("BRL", &["r$", "real", "reais", "reals"]),
    ("MXN", &["mexican peso", "mexican pesos"]),
    ("PHP", &["₱", "philippine peso", "philippine pesos"]),
    ("CNY", &["yuan", "rmb", "renminbi"]),
    ("KRW", &["₩", "won"]),
    ("INR", &["₹", "rupee", "rupees"]),
    ("IDR", &["rupiah"]),
    ("ILS", &["₪", "shekel", "shekels"]),
    ("MYR", &["ringgit"]),
    ("THB", &["฿", "baht"]),
    ("ZAR", &["rand"]),
];

/// What one euro is worth on a day.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Rates {
    /// `2026-12-24`.
    date: String,
    of: Vec<(String, f64)>,
}

impl Rates {
    /// Reads the bank's `eurofxref-daily.xml`; None when it is something else.
    pub fn read(xml: &str) -> Option<Self> {
        let date = attribute(xml, "time")?.to_string();
        let of: Vec<(String, f64)> = xml
            .split("<Cube ")
            .filter_map(|cube| {
                let rate =
                    attribute(cube, "rate")?.parse().ok().filter(|rate: &f64| rate.is_finite() && *rate > 0.0)?;
                Some((attribute(cube, "currency")?.to_string(), rate))
            })
            .collect();
        (!of.is_empty()).then_some(Self { date, of })
    }

    fn per_euro(&self, code: &str) -> Option<f64> {
        if code == "EUR" { Some(1.0) } else { self.of.iter().find(|(c, _)| c == code).map(|(_, rate)| *rate) }
    }

    /// `24 Dec`, or the date as it came.
    fn day(&self) -> String {
        const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
        let mut parts = self.date.split('-').skip(1).map(|part| part.parse::<usize>().ok());
        match (parts.next().flatten().and_then(|month| MONTHS.get(month.wrapping_sub(1))), parts.next().flatten()) {
            (Some(month), Some(day)) => format!("{day} {month}"),
            _ => self.date.clone(),
        }
    }
}

/// `name='value'` or `name="value"` in some XML.
fn attribute<'a>(xml: &'a str, name: &str) -> Option<&'a str> {
    let at = xml.match_indices(name).find(|(i, _)| {
        xml[i + name.len()..].starts_with('=') && xml[..*i].chars().next_back().is_none_or(char::is_whitespace)
    })?;
    let rest = &xml[at.0 + name.len() + 1..];
    let quote = rest.chars().next().filter(|c| matches!(c, '\'' | '"'))?;
    rest[1..].split(quote).next()
}

/// An amount of money to be shown in another currency.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Question {
    pub amount: f64,
    pub from: &'static str,
    /// None for the user's own.
    pub to: Option<&'static str>,
}

/// Reads `<amount> <currency> (to|in|as|=) <currency>`, the amount and the currency either way round and the amount 1
/// when left out, or an amount of one currency alone. None for anything else.
pub fn question(text: &str) -> Option<Question> {
    let text = text.trim().to_lowercase();
    // Longer than any of these; names are tried at each place.
    if text.chars().count() > 80 {
        return None;
    }
    if let Some((start, end)) = joiner(&text) {
        let to = find(&text[end..])?;
        let (amount, from) = money(&text[..start])?;
        return (from != to).then_some(Question { amount: amount.unwrap_or(1.0), from, to: Some(to) });
    }
    let (amount, from) = money(&text)?;
    Some(Question { amount: amount?, from, to: None })
}

/// The answer to a question; `home` is the code of the user's own currency.
pub fn convert(question: &Question, rates: &Rates, home: &str) -> Option<Answer> {
    let Question { amount, from, to } = *question;
    let own = || [home, "EUR", "USD"].into_iter().find(|code| *code != from && rates.per_euro(code).is_some());
    let to = to.or_else(own)?;
    let rate = rates.per_euro(to)? / rates.per_euro(from)?;
    let result = amount * rate;
    if !result.is_finite() {
        return None;
    }
    let shown = money_text(result);
    Some(Answer {
        title: format!("{shown} {to}"),
        subtitle: format!(
            "{} {from} · 1 {from} = {} {to} · European Central Bank, {}",
            format_number(amount),
            // Four digits that say something, as the bank writes most.
            significant(rate, 5),
            rates.day()
        ),
        copy: shown,
    })
}

/// Two decimals, or as many as a small sum needs to say something.
fn money_text(value: f64) -> String {
    if value == 0.0 || value.abs() >= 1.0 { format!("{value:.2}") } else { significant(value, 3) }
}

fn significant(value: f64, digits: i32) -> String {
    let whole = value.abs().log10().floor() as i32 + 1;
    let decimals = (digits - whole).clamp(0, 12) as usize;
    format_number(format!("{value:.decimals$}").parse().unwrap_or(value))
}

/// An amount and its currency, in either order, or a currency alone.
fn money(text: &str) -> Option<(Option<f64>, &'static str)> {
    let text = text.trim();
    if let Some(code) = find(text) {
        return Some((None, code));
    }
    text.char_indices().skip(1).find_map(|(i, _)| {
        let (left, right) = text.split_at(i);
        let after = || Some((Some(amount(left)?), find(right)?));
        let before = || Some((Some(amount(right)?), find(left)?));
        after().or_else(before)
    })
}

/// A sum, or an expression.
fn amount(text: &str) -> Option<f64> {
    let text = text.trim();
    sum(text).or_else(|| value(text))
}

/// A sum as any country writes it: `12,50`, `1,250.50`, `1 250,50`, `1.250,50`, `1'250`. None for a plain number and
/// for expressions.
fn sum(text: &str) -> Option<f64> {
    const MARKS: [char; 6] = ['.', ',', ' ', '\u{A0}', '\u{202F}', '\''];
    let (rest, last) = text.rsplit_once(MARKS)?;
    let mark = text[rest.len()..].chars().next()?;
    // One or two digits at the end are cents; three belong to the whole, unless a lone point makes it a plain number.
    let cents = matches!(mark, '.' | ',') && matches!(last.len(), 1 | 2);
    if !cents && mark == '.' && !rest.contains(MARKS) {
        return None;
    }
    let whole = if cents { rest } else { text };
    let mut groups = whole.split(MARKS);
    let first = groups.next().filter(|first| !first.is_empty())?;
    let grouped = first.len() <= 3 || !whole.contains(MARKS);
    let right = grouped && groups.all(|group| group.len() == 3);
    let mut digits: String = whole.chars().filter(|c| !MARKS.contains(c)).collect();
    if cents {
        digits = format!("{digits}.{last}");
    }
    let only_digits = digits.bytes().all(|b| b.is_ascii_digit() || b == b'.');
    if right && only_digits { digits.parse().ok() } else { None }
}

fn find(name: &str) -> Option<&'static str> {
    let name = name.trim();
    let is_it = |(code, names): &&(&str, &[&str])| code.eq_ignore_ascii_case(name) || names.contains(&name);
    CURRENCIES.iter().find(is_it).map(|(code, _)| *code)
}

#[cfg(test)]
mod tests {
    use super::*;

    const XML: &str = "<?xml version=\"1.0\"?><gesmes:Envelope><gesmes:subject>Reference rates</gesmes:subject><Cube>\
        <Cube time='2026-12-24'><Cube currency='USD' rate='1.2'/><Cube currency='JPY' rate='173.21'/>\
        <Cube currency='GBP' rate='0.8'/><Cube currency='PLN' rate='4.4243'/></Cube></Cube></gesmes:Envelope>";

    fn ask(text: &str) -> Option<Answer> {
        convert(&question(text)?, &Rates::read(XML).unwrap(), "PLN")
    }

    fn title(text: &str) -> String {
        ask(text).unwrap_or_else(|| panic!("{text} should be answered")).title
    }

    #[test]
    fn converts_through_the_euro() {
        let answer = ask("100 eur in pln").unwrap();
        assert_eq!((answer.title.as_str(), answer.copy.as_str()), ("442.43 PLN", "442.43"));
        assert_eq!(answer.subtitle, "100 EUR · 1 EUR = 4.4243 PLN · European Central Bank, 24 Dec");
        assert_eq!(title("12 usd to gbp"), "8.00 GBP");
        assert_eq!(title("1 jpy in gbp"), "0.00462 GBP", "small sums keep digits that say something");
    }

    #[test]
    fn money_is_typed_many_ways() {
        for text in ["€100 in zł", "100€ to pln", "eur 100 = pln", "100 Euros in Złoty", "2 * 50 eur as pln"] {
            assert_eq!(title(text), "442.43 PLN", "{text}");
        }
        assert_eq!(title("12,50 eur in pln"), title("12.5 eur in pln"));
        for text in ["1,250.50 eur in usd", "€1 250,50 to usd", "1.250,50 eur in usd", "1'250.5 eur = $"] {
            assert_eq!(title(text), "1500.60 USD", "{text}");
        }
        for text in ["1,250,000 eur in usd", "1 250 000 € in usd", "1250000 eur in usd"] {
            assert_eq!(title(text), "1500000.00 USD", "{text}");
        }
        assert_eq!(title("1.234 eur in usd"), "1.48 USD", "a point alone is a decimal one, as in the calculator");
        assert_eq!(question("1,25,00 eur in usd").map(|q| q.amount), None);
        assert_eq!(title("usd in pln"), "3.69 PLN");
        assert_eq!(title("us$ 10 in £"), "6.67 GBP");
    }

    #[test]
    fn an_amount_alone_becomes_the_users_own_money() {
        assert_eq!(title("10 eur"), "44.24 PLN");
        assert_eq!(title("10 zł"), "2.26 EUR", "their own becomes euros");
        let rates = Rates::read(XML).unwrap();
        assert_eq!(convert(&question("10 eur").unwrap(), &rates, "XYZ").unwrap().title, "12.00 USD");
    }

    #[test]
    fn other_text_is_no_question() {
        for text in ["eur", "10", "10 km in mi", "10 pounds in kg", "pln in pln", "100 eur in", "euro 2024 results", ""]
        {
            assert_eq!(question(text), None, "{text}");
        }
        assert_eq!(ask("1 chf in pln"), None, "a currency missing that day");
    }

    #[test]
    fn reads_only_rates() {
        assert_eq!(Rates::read("<html>Sorry</html>"), None);
        assert_eq!(Rates::read("<Cube time='2026-12-24'><Cube currency='USD' rate='0'/></Cube>"), None);
        for (i, (code, names)) in CURRENCIES.iter().enumerate() {
            assert!(code.len() == 3 && names.iter().all(|name| *name == name.to_lowercase()), "{code}");
            let others = CURRENCIES[..i].iter().flat_map(|(_, names)| *names);
            assert!(others.into_iter().all(|name| !names.contains(name)), "{code} shares a name");
        }
    }
}
