//! What is dragged into or out of Mochi, and what a drop did: plain data shared by surfaces, Bits and services.

use crate::command::Invocation;

/// One thing dragged in or out (or pasted).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Carried {
    /// A file or folder on disk, by its full path.
    File(String),
    /// A file that exists only as data, such as a picture dragged from a browser or a mail attachment. `name` is
    /// what its source calls it (`photo.png`); it may be empty or unsafe as a file name.
    Data {
        name: String,
        bytes: Vec<u8>,
    },
    Text(String),
    /// A web address.
    Link(String),
}

/// What a drop did with what was dragged out.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Effect {
    /// Nothing, or a move the drop target finished itself (Explorer reports moves this way too).
    None,
    Copy,
    Move,
    /// A shortcut was made.
    Link,
}

impl Effect {
    pub fn name(self) -> &'static str {
        match self {
            Effect::None => "none",
            Effect::Copy => "copy",
            Effect::Move => "move",
            Effect::Link => "link",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        Some(match text {
            "none" => Effect::None,
            "copy" => Effect::Copy,
            "move" => Effect::Move,
            "link" => Effect::Link,
            _ => return None,
        })
    }
}

/// What dragging a control out of an open look carries.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Drag {
    /// Files (`Carried::File`) only, or one text or link.
    pub items: Vec<Carried>,
    /// Files are offered to be moved, not copied.
    pub moves: bool,
    /// Run after the drag ends, with the drop's effect added to its argument: `pocket.dragged 3` becomes
    /// `pocket.dragged 3 move`.
    pub after: Option<Invocation>,
}

impl Drag {
    /// The command to run once the drag ended with `effect`.
    pub fn after_drop(&self, effect: Effect) -> Option<Invocation> {
        let after = self.after.as_ref()?;
        let arg = match &after.arg {
            Some(arg) => format!("{arg} {}", effect.name()),
            None => effect.name().to_string(),
        };
        Some(Invocation::with_arg(after.name.clone(), arg))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn effects_round_trip() {
        for effect in [Effect::None, Effect::Copy, Effect::Move, Effect::Link] {
            assert_eq!(Effect::parse(effect.name()), Some(effect));
        }
        assert_eq!(Effect::parse("delete"), None);
    }

    #[test]
    fn after_a_drop_adds_the_effect() {
        let mut drag = Drag {
            items: vec![Carried::File("C:\\a.txt".into())],
            moves: true,
            after: Some(Invocation::with_arg("pocket.dragged", "3")),
        };
        assert_eq!(drag.after_drop(Effect::Move), Some(Invocation::with_arg("pocket.dragged", "3 move")));
        drag.after = Some(Invocation::new("x.done"));
        assert_eq!(drag.after_drop(Effect::None), Some(Invocation::with_arg("x.done", "none")));
        drag.after = None;
        assert_eq!(drag.after_drop(Effect::Copy), None);
    }
}
