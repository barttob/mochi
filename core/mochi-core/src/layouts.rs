//! The keyboard layouts to type with: which there are and which the window in front uses.

/// A language with a keyboard layout, as Windows switches between them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Layout {
    /// Windows' handle for it; `keyboard.use` takes it as eight hex digits.
    pub id: u32,
    /// `ENG`, or `ENG US` beside an `ENG GB`.
    pub code: String,
    /// `English (United States)`.
    pub language: String,
    /// `US`, `Polish (Programmers)`.
    pub keyboard: String,
}

impl Layout {
    /// The argument of `keyboard.use` for this one.
    pub fn arg(&self) -> String {
        format!("{:08x}", self.id)
    }
}

pub fn parse_id(arg: &str) -> Option<u32> {
    u32::from_str_radix(arg.trim(), 16).ok()
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Layouts {
    pub list: Vec<Layout>,
    /// The one in use, by id.
    pub current: u32,
}

impl Layouts {
    /// The one in use. A handle Windows does not list still tells its language.
    pub fn current(&self) -> Option<&Layout> {
        let language = |layout: &&Layout| layout.id & 0xFFFF == self.current & 0xFFFF;
        self.list.iter().find(|layout| layout.id == self.current).or_else(|| self.list.iter().find(language))
    }

    /// The one after the one in use, or before it, going round; None when there is no other.
    pub fn neighbour(&self, back: bool) -> Option<&Layout> {
        let count = self.list.len();
        if count < 2 {
            return None;
        }
        let current = self.current();
        let at = self.list.iter().position(|layout| Some(layout) == current)?;
        self.list.get((at + if back { count - 1 } else { 1 }) % count)
    }
}

/// Short names from (language, country) codes: the language, with the country only where the language alone would name
/// two of them.
pub fn codes(of: &[(String, String)]) -> Vec<String> {
    let several = |language: &str, country: &str| of.iter().any(|(l, c)| l == language && c != country);
    of.iter()
        .map(|(language, country)| match several(language, country) && !country.is_empty() {
            true => format!("{language} {country}"),
            false => language.clone(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layouts(ids: &[u32], current: u32) -> Layouts {
        Layouts { list: ids.iter().map(|&id| Layout { id, ..Layout::default() }).collect(), current }
    }

    #[test]
    fn neighbours_go_round() {
        let three = layouts(&[1, 2, 3], 3);
        assert_eq!(three.neighbour(false).unwrap().id, 1);
        assert_eq!(three.neighbour(true).unwrap().id, 2);
        assert_eq!(layouts(&[1], 1).neighbour(false), None);
        assert_eq!(layouts(&[1, 2], 9).neighbour(false), None, "no telling what comes after an unknown one");
    }

    #[test]
    fn an_unlisted_handle_is_known_by_its_language() {
        let state = layouts(&[0x0415_0415, 0x0409_0409], 0xF0A3_0409);
        assert_eq!(state.current().unwrap().id, 0x0409_0409);
    }

    #[test]
    fn countries_show_only_to_tell_languages_apart() {
        let of = [("ENG", "US"), ("POL", "PL"), ("ENG", "GB"), ("POL", "PL")];
        let of = of.map(|(l, c)| (l.to_string(), c.to_string()));
        assert_eq!(codes(&of), ["ENG US", "POL", "ENG GB", "POL"]);
    }

    #[test]
    fn ids_are_written_and_read_as_hex() {
        let layout = Layout { id: 0x0415_0415, ..Layout::default() };
        assert_eq!(layout.arg(), "04150415");
        assert_eq!(parse_id(&layout.arg()), Some(layout.id));
        assert_eq!(parse_id("polish"), None);
    }
}
