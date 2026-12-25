//! Pop's unit conversions: `5 km in mi`, `72 f to c`, `2 * 1.5 cups in ml`.

use super::Answer;
use super::calc::{format_number, value};

/// What a unit measures; units convert only within one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Category {
    Length,
    Mass,
    Volume,
    Temperature,
    Time,
    Data,
    Speed,
    Area,
    Energy,
    Pressure,
    Angle,
}

/// A unit: the symbol shown, the names it is typed as (lower case, plurals found by dropping `s`), and how it maps
/// to its category's base unit: `base = value * scale + offset`.
struct Unit {
    symbol: &'static str,
    names: &'static [&'static str],
    category: Category,
    scale: f64,
    offset: f64,
}

const fn unit(symbol: &'static str, names: &'static [&'static str], category: Category, scale: f64) -> Unit {
    Unit { symbol, names, category, scale, offset: 0.0 }
}

const DAY: f64 = 86_400.0;

/// Base units: metre, gram, millilitre, kelvin, second, byte, metre per second, square metre, joule, pascal, radian.
const UNITS: &[Unit] = &[
    unit("mm", &["mm", "millimetre", "millimeter"], Category::Length, 0.001),
    unit("cm", &["cm", "centimetre", "centimeter"], Category::Length, 0.01),
    unit("m", &["m", "metre", "meter"], Category::Length, 1.0),
    unit("km", &["km", "kilometre", "kilometer", "kms"], Category::Length, 1000.0),
    unit("in", &["in", "inch", "\""], Category::Length, 0.0254),
    unit("ft", &["ft", "foot", "feet", "'"], Category::Length, 0.3048),
    unit("yd", &["yd", "yard"], Category::Length, 0.9144),
    unit("mi", &["mi", "mile"], Category::Length, 1609.344),
    unit("nmi", &["nmi", "nautical mile"], Category::Length, 1852.0),
    unit("mg", &["mg", "milligram", "milligramme"], Category::Mass, 0.001),
    unit("g", &["g", "gram", "gramme", "gr"], Category::Mass, 1.0),
    unit("kg", &["kg", "kilogram", "kilogramme", "kilo"], Category::Mass, 1000.0),
    unit("t", &["t", "tonne", "metric ton"], Category::Mass, 1_000_000.0),
    unit("oz", &["oz", "ounce"], Category::Mass, 28.349_523_125),
    unit("lb", &["lb", "pound", "lbs"], Category::Mass, 453.592_37),
    unit("st", &["st", "stone"], Category::Mass, 6_350.293_18),
    unit("ml", &["ml", "millilitre", "milliliter"], Category::Volume, 1.0),
    unit("cl", &["cl", "centilitre", "centiliter"], Category::Volume, 10.0),
    unit("dl", &["dl", "decilitre", "deciliter"], Category::Volume, 100.0),
    unit("l", &["l", "litre", "liter", "ltr"], Category::Volume, 1000.0),
    unit("m³", &["m3", "cubic metre", "cubic meter"], Category::Volume, 1_000_000.0),
    unit("tsp", &["tsp", "teaspoon"], Category::Volume, 4.928_921_593_75),
    unit("tbsp", &["tbsp", "tablespoon"], Category::Volume, 14.786_764_781_25),
    unit("cup", &["cup"], Category::Volume, 236.588_236_5),
    unit("fl oz", &["floz", "fl oz", "fluid ounce"], Category::Volume, 29.573_529_562_5),
    unit("pt", &["pt", "pint"], Category::Volume, 473.176_473),
    unit("qt", &["qt", "quart"], Category::Volume, 946.352_946),
    unit("gal", &["gal", "gallon"], Category::Volume, 3_785.411_784),
    Unit {
        symbol: "°C",
        names: &["c", "celsius", "centigrade"],
        category: Category::Temperature,
        scale: 1.0,
        offset: 273.15,
    },
    Unit {
        symbol: "°F",
        names: &["f", "fahrenheit"],
        category: Category::Temperature,
        scale: 5.0 / 9.0,
        offset: 273.15 - 32.0 * 5.0 / 9.0,
    },
    unit("K", &["k", "kelvin"], Category::Temperature, 1.0),
    unit("ms", &["ms", "millisecond", "msec"], Category::Time, 0.001),
    unit("s", &["s", "sec", "second"], Category::Time, 1.0),
    unit("min", &["min", "minute"], Category::Time, 60.0),
    unit("h", &["h", "hr", "hour"], Category::Time, 3600.0),
    unit("d", &["d", "day"], Category::Time, DAY),
    unit("wk", &["wk", "week", "w"], Category::Time, 7.0 * DAY),
    unit("mo", &["mo", "month"], Category::Time, 30.436_875 * DAY),
    unit("yr", &["yr", "year", "y"], Category::Time, 365.2425 * DAY),
    unit("bit", &["bit"], Category::Data, 0.125),
    unit("kbit", &["kbit", "kilobit"], Category::Data, 125.0),
    unit("Mbit", &["mbit", "megabit"], Category::Data, 125_000.0),
    unit("Gbit", &["gbit", "gigabit"], Category::Data, 125_000_000.0),
    unit("B", &["byte", "b"], Category::Data, 1.0),
    unit("kB", &["kilobyte"], Category::Data, 1e3),
    unit("MB", &["megabyte"], Category::Data, 1e6),
    unit("GB", &["gigabyte"], Category::Data, 1e9),
    unit("TB", &["terabyte"], Category::Data, 1e12),
    unit("KiB", &["kib", "kibibyte"], Category::Data, 1024.0),
    unit("MiB", &["mib", "mebibyte"], Category::Data, 1_048_576.0),
    unit("GiB", &["gib", "gibibyte"], Category::Data, 1_073_741_824.0),
    unit("TiB", &["tib", "tebibyte"], Category::Data, 1_099_511_627_776.0),
    unit("m/s", &["m/s", "mps", "metre per second", "meter per second"], Category::Speed, 1.0),
    unit("km/h", &["km/h", "kmh", "kph", "kmph", "km/hr"], Category::Speed, 1.0 / 3.6),
    unit("mph", &["mph", "mi/h"], Category::Speed, 0.447_04),
    unit("kn", &["kn", "knot", "kt"], Category::Speed, 1852.0 / 3600.0),
    unit("mm²", &["mm2", "sq mm"], Category::Area, 1e-6),
    unit("cm²", &["cm2", "sq cm"], Category::Area, 1e-4),
    unit("m²", &["m2", "sq m", "sqm", "square metre", "square meter"], Category::Area, 1.0),
    unit("km²", &["km2", "sq km", "square kilometre", "square kilometer"], Category::Area, 1e6),
    unit("ha", &["ha", "hectare"], Category::Area, 1e4),
    unit("acre", &["acre", "ac"], Category::Area, 4_046.856_422_4),
    unit("ft²", &["ft2", "sq ft", "sqft", "square foot", "square feet"], Category::Area, 0.092_903_04),
    unit("in²", &["in2", "sq in", "square inch"], Category::Area, 0.000_645_16),
    unit("J", &["j", "joule"], Category::Energy, 1.0),
    unit("kJ", &["kj", "kilojoule"], Category::Energy, 1000.0),
    unit("cal", &["cal", "calorie"], Category::Energy, 4.184),
    unit("kcal", &["kcal", "kilocalorie"], Category::Energy, 4184.0),
    unit("Wh", &["wh", "watt hour"], Category::Energy, 3600.0),
    unit("kWh", &["kwh", "kilowatt hour"], Category::Energy, 3_600_000.0),
    unit("Pa", &["pa", "pascal"], Category::Pressure, 1.0),
    unit("kPa", &["kpa", "kilopascal"], Category::Pressure, 1000.0),
    unit("bar", &["bar"], Category::Pressure, 100_000.0),
    unit("psi", &["psi"], Category::Pressure, 6_894.757_293_168),
    unit("atm", &["atm", "atmosphere"], Category::Pressure, 101_325.0),
    unit("°", &["deg", "degree", "°"], Category::Angle, std::f64::consts::PI / 180.0),
    unit("rad", &["rad", "radian"], Category::Angle, 1.0),
];

/// Data units whose short names are written in capitals by habit (`MB`, `GB`); lower-case `mb` means the same.
const BYTES: &[(&str, &str)] = &[("kb", "kB"), ("mb", "MB"), ("gb", "GB"), ("tb", "TB")];

/// Converts `<amount> <unit> (to|in|as|=) <unit>`, the amount a number or an expression; None when the text is not
/// one or the units measure different things.
pub fn convert(text: &str) -> Option<Answer> {
    let text = text.trim();
    let lower = text.to_lowercase();
    // The joiner may also be a unit (`5 in in cm`): try each, last first.
    let mut at = lower.len();
    while let Some(found) = joiner(&lower[..at]) {
        let (start, end) = found;
        if let Some(answer) = attempt(&lower[..start], &lower[end..]) {
            return Some(answer);
        }
        at = start;
    }
    None
}

/// The last ` to `, ` in `, ` as ` or `=` in `text`: its byte range.
pub(super) fn joiner(text: &str) -> Option<(usize, usize)> {
    let words = [" to ", " in ", " as ", " into "].iter().filter_map(|j| text.rfind(j).map(|i| (i, i + j.len())));
    let equals = text.rfind('=').map(|i| (i, i + 1));
    words.chain(equals).max_by_key(|(start, _)| *start)
}

fn attempt(left: &str, right: &str) -> Option<Answer> {
    let to = find(right.trim())?;
    let left = left.trim();
    // The longest unit at the end of the left side, the rest its amount.
    let (amount, from) = left
        .char_indices()
        .skip(1)
        .filter_map(|(i, _)| Some((left[..i].trim(), find(left[i..].trim())?)))
        .find(|(amount, _)| !amount.is_empty())?;
    if from.category != to.category {
        return None;
    }
    let amount = value(amount)?;
    let result = (amount * from.scale + from.offset - to.offset) / to.scale;
    if !result.is_finite() {
        return None;
    }
    let shown = format_number(result);
    Some(Answer {
        title: format!("{shown} {}", to.symbol),
        subtitle: format!("{} {} in {}", format_number(amount), from.symbol, to.symbol),
        copy: shown,
    })
}

/// A unit by name, symbol or plural, in lower case.
fn find(name: &str) -> Option<&'static Unit> {
    let name = name.strip_prefix('°').filter(|rest| !rest.is_empty()).unwrap_or(name).trim();
    let squared = name.replace('²', "2").replace('³', "3");
    let lookup = |name: &str| {
        let name = BYTES.iter().find(|(short, _)| *short == name).map_or(name, |(_, symbol)| *symbol);
        UNITS.iter().find(|u| u.names.contains(&name) || u.symbol == name)
    };
    lookup(&squared)
        .or_else(|| squared.strip_suffix('s').filter(|s| s.len() > 1).and_then(lookup))
        .or_else(|| squared.strip_suffix("es").filter(|s| s.len() > 1).and_then(lookup))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn copy(text: &str) -> Option<String> {
        convert(text).map(|answer| answer.copy)
    }

    #[test]
    fn converts_within_a_category() {
        assert_eq!(copy("5 km in mi").as_deref(), Some("3.106855961"));
        assert_eq!(copy("1 mile to km").as_deref(), Some("1.609344"));
        assert_eq!(copy("12 inches in cm").as_deref(), Some("30.48"));
        assert_eq!(copy("6 feet in m").as_deref(), Some("1.8288"));
        assert_eq!(copy("2 lbs in kg").as_deref(), Some("0.90718474"));
        assert_eq!(copy("1 gallon to litres").as_deref(), Some("3.785411784"));
        assert_eq!(copy("3 fl oz in ml").as_deref(), Some("88.72058869"));
        assert_eq!(copy("1 GiB in MB").as_deref(), Some("1073.741824"));
        assert_eq!(copy("8 bits in bytes").as_deref(), Some("1"));
        assert_eq!(copy("100 km/h in mph").as_deref(), Some("62.13711922"));
        assert_eq!(copy("1 ha in m²").as_deref(), Some("10000"));
        assert_eq!(copy("1 kwh in kj").as_deref(), Some("3600"));
        assert_eq!(copy("1 atm in psi").as_deref(), Some("14.69594878"));
        assert_eq!(copy("180 deg in rad").as_deref(), Some("3.141592654"));
        assert_eq!(copy("90 min in hours").as_deref(), Some("1.5"));
    }

    #[test]
    fn temperatures_have_offsets() {
        assert_eq!(copy("100 c to f").as_deref(), Some("212"));
        assert_eq!(copy("32°F in °C").as_deref(), Some("0"));
        assert_eq!(copy("0 kelvin in celsius").as_deref(), Some("-273.15"));
    }

    #[test]
    fn amounts_may_be_expressions_and_joiners_units() {
        assert_eq!(copy("2 * 1.5 cups in ml").as_deref(), Some("709.7647095"));
        assert_eq!(copy("5 in in cm").as_deref(), Some("12.7"));
        assert_eq!(copy("5km=m").as_deref(), Some("5000"));
    }

    #[test]
    fn answers_name_the_units() {
        let answer = convert("5 Kilometres in miles").unwrap();
        assert_eq!(answer.title, "3.106855961 mi");
        assert_eq!(answer.subtitle, "5 km in mi");
    }

    #[test]
    fn other_text_gives_none() {
        for text in ["5 km in kg", "km in mi", "how to cook", "notes in onenote", "5 parsecs in km", "5 km in"] {
            assert_eq!(convert(text), None, "{text}");
        }
    }
}
