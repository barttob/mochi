//! Reading `todo.*` commands into what the Todos service does.

use crate::events::ServiceCommand;

/// The service command `name` stands for, or what is wrong with its argument; None for other commands.
pub fn service_command(name: &str, arg: Option<&str>) -> Option<Result<ServiceCommand, String>> {
    let arg = arg.map(str::trim).filter(|arg| !arg.is_empty());
    let id = |make: fn(u64) -> ServiceCommand| {
        arg.and_then(|id| id.parse().ok()).map(make).ok_or_else(|| "needs a to-do's id".to_string())
    };
    Some(match name {
        "todo.add" => arg.map(|text| ServiceCommand::TodoAdd(text.into())).ok_or_else(|| "needs text".to_string()),
        "todo.done" => id(|id| ServiceCommand::TodoDone(id, true)),
        "todo.undo" => id(|id| ServiceCommand::TodoDone(id, false)),
        "todo.remove" => id(ServiceCommand::TodoRemove),
        "todo.clear" => Ok(ServiceCommand::TodoClear),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_commands() {
        let read = |name, arg| service_command(name, arg).unwrap();
        assert_eq!(read("todo.add", Some(" buy milk ")), Ok(ServiceCommand::TodoAdd("buy milk".into())));
        assert_eq!(read("todo.done", Some("3")), Ok(ServiceCommand::TodoDone(3, true)));
        assert_eq!(read("todo.undo", Some("3")), Ok(ServiceCommand::TodoDone(3, false)));
        assert_eq!(read("todo.clear", None), Ok(ServiceCommand::TodoClear));
        assert!(read("todo.add", Some("  ")).is_err());
        assert!(read("todo.remove", Some("milk")).is_err());
        assert_eq!(service_command("reminders.add", None), None);
    }
}
