//! The workspaces of Mochi Tiles, the tiling window manager beside Mochi, as its pipe describes them for `state`.

use crate::events::IconRef;
use crate::json::Json;
use crate::poke::Fields;

/// What Mochi Tiles has, in its own order: workspaces with a number first. `Event::Tiles` carries None without it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tiles {
    /// It leaves every window alone for now.
    pub paused: bool,
    pub workspaces: Vec<Workspace>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Workspace {
    /// One word, such as `2` or `mail`.
    pub name: String,
    /// The number of the screen it belongs to, 1 is the first.
    pub screen: u32,
    /// Its screen shows it.
    pub shown: bool,
    /// It is the one shown on the screen in use.
    pub in_use: bool,
    /// One of its windows asks for attention.
    pub urgent: bool,
    /// How it places its windows, such as `dwindle`.
    pub layout: String,
    /// The program of each window, e.g. `Code.exe`.
    pub programs: Vec<String>,
    /// The windows themselves, the one used last first.
    pub windows: Vec<isize>,
    /// The icon of the first that has one. Tiles does not send it: Mochi's service looks it up.
    pub icon: Option<IconRef>,
}

impl Tiles {
    /// Reads the answer to `state`. What a newer Mochi Tiles adds is ignored; a workspace without a name is left out.
    pub fn read(answer: &Fields) -> Self {
        let field = |key: &str| answer.iter().find(|(name, _)| name == key).map(|(_, value)| value);
        let list = field("workspaces").map(Json::items).unwrap_or_default();
        Self { paused: field("paused") == Some(&TRUE), workspaces: list.iter().filter_map(Workspace::read).collect() }
    }

    pub fn in_use(&self) -> Option<&Workspace> {
        self.workspaces.iter().find(|workspace| workspace.in_use)
    }
}

const TRUE: Json = Json::Bool(true);

impl Workspace {
    fn read(json: &Json) -> Option<Self> {
        let is = |key: &str| json.get(key) == Some(&TRUE);
        let text = |of: &Json, key: &str| of.get(key).and_then(Json::as_str).unwrap_or_default().to_string();
        let windows = json.get("windows").map(Json::items).unwrap_or_default();
        Some(Self {
            name: json.get("name")?.as_str()?.to_string(),
            screen: json.get("screen").and_then(Json::as_f64).unwrap_or(1.0) as u32,
            shown: is("shown"),
            in_use: is("in_use"),
            urgent: is("urgent"),
            layout: text(json, "layout"),
            programs: windows.iter().map(|window| text(window, "program")).collect(),
            windows: windows.iter().filter_map(|window| Some(window.get("id")?.as_f64()? as isize)).collect(),
            icon: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::poke;

    #[test]
    fn reads_what_tiles_answers() {
        let answer = r#"ok {"paused":true,"mode":null,"focused":7,"workspaces":[
            {"name":"1","screen":1,"shown":true,"in_use":true,"scratchpad":false,"urgent":false,"layout":"master",
             "windows":[{"id":7,"program":"Code.exe","new":[1]},{"id":8}]},
            {"screen":1},
            {"name":"mail","screen":2,"shown":false,"in_use":false,"urgent":true,"layout":"dwindle","windows":[]}]}"#;
        let tiles = Tiles::read(&poke::read_reply(&answer.replace('\n', "")).unwrap());
        assert!(tiles.paused);
        assert_eq!(tiles.workspaces.len(), 2, "the nameless one is left out");
        let first = tiles.in_use().unwrap();
        assert_eq!((first.name.as_str(), first.shown, first.urgent), ("1", true, false));
        assert_eq!(
            (first.programs.clone(), first.windows.clone()),
            (vec!["Code.exe".into(), String::new()], vec![7, 8])
        );
        let mail = &tiles.workspaces[1];
        assert_eq!((mail.screen, mail.shown, mail.urgent), (2, false, true));
        assert_eq!(Tiles::read(&Vec::new()), Tiles::default());
    }
}
