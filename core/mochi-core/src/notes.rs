//! Notes: what a note is called, and reading `notes.*` commands into what the Notes service does.

use crate::events::ServiceCommand;

/// Longest title, in characters.
const TITLE: usize = 60;

/// What a new note with this text is called: the start of its first line that has any words, without the marks
/// Markdown puts before a heading or a list item. None when the text is blank.
pub fn title(text: &str) -> Option<String> {
    let line =
        text.lines().map(|line| line.trim().trim_start_matches(['#', '-', '*', '>', ' '])).find(|l| !l.is_empty())?;
    if line.chars().count() <= TITLE {
        return Some(line.trim_end().to_string());
    }
    let start: String = line.chars().take(TITLE).collect();
    // Not in the middle of a word, unless it is all one word.
    let whole = start.rsplit_once(' ').map_or(start.as_str(), |(words, _)| words);
    Some(whole.trim_end().to_string())
}

/// The service command `name` stands for, or what is wrong with its argument; None for other commands.
pub fn service_command(name: &str, arg: Option<&str>) -> Option<Result<ServiceCommand, String>> {
    let arg = arg.map(str::trim).filter(|arg| !arg.is_empty());
    let id = || arg.and_then(|id| id.parse::<u64>().ok()).ok_or_else(|| "needs a note's id".to_string());
    let text = || arg.map(str::to_string).ok_or_else(|| "needs text".to_string());
    Some(match name {
        "notes.new" => text().map(ServiceCommand::NoteNew),
        "notes.append" => text().map(ServiceCommand::NoteAppend),
        "notes.show" => arg.map(|_| id()).transpose().map(ServiceCommand::NoteShow),
        "notes.edit" => id().map(ServiceCommand::NoteEdit),
        "notes.remove" => id().map(ServiceCommand::NoteRemove),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_come_from_the_first_words() {
        assert_eq!(title("\n  # Trip to Gdansk \nbook the train").as_deref(), Some("Trip to Gdansk"));
        assert_eq!(title("- milk\n- eggs").as_deref(), Some("milk"));
        assert_eq!(title(" \n --- \n"), None);
        let long = title(&"word ".repeat(40)).unwrap();
        assert!(long.chars().count() <= TITLE && long.ends_with("word"), "{long}");
        assert_eq!(title(&"ż".repeat(90)).unwrap().chars().count(), TITLE);
    }

    #[test]
    fn reads_commands() {
        let read = |name, arg| service_command(name, arg).unwrap();
        assert_eq!(read("notes.new", Some(" call Ana ")), Ok(ServiceCommand::NoteNew("call Ana".into())));
        assert_eq!(read("notes.append", Some("and Tom")), Ok(ServiceCommand::NoteAppend("and Tom".into())));
        assert_eq!(read("notes.show", Some("3")), Ok(ServiceCommand::NoteShow(Some(3))));
        assert_eq!(read("notes.show", None), Ok(ServiceCommand::NoteShow(None)));
        assert_eq!(read("notes.edit", Some("3")), Ok(ServiceCommand::NoteEdit(3)));
        assert_eq!(read("notes.remove", Some("3")), Ok(ServiceCommand::NoteRemove(3)));
        for (name, arg) in [("notes.new", Some("  ")), ("notes.show", Some("x")), ("notes.remove", None)] {
            assert!(read(name, arg).is_err(), "{name} {arg:?}");
        }
        assert_eq!(service_command("todo.add", None), None);
    }
}
