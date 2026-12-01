//! What Windows takes to start a program, made of a `Command`: a command line and an environment.

use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::io::{Error, ErrorKind, Result};
use std::process::Command;

/// The program and its arguments as one line. A quote in one is refused: nothing started this way
/// has one, and how it is read is the program's own choice.
pub(crate) fn command_line(command: &Command) -> Result<OsString> {
    let mut line = OsString::new();
    for part in std::iter::once(command.get_program()).chain(command.get_args()) {
        let bytes = part.as_encoded_bytes();
        // A backslash before the closing quote would be read as part of it.
        if bytes.contains(&b'"') || bytes.ends_with(b"\\") {
            return Err(Error::new(ErrorKind::InvalidInput, "a program or argument with a quote or a last backslash"));
        }
        if !line.is_empty() {
            line.push(" ");
        }
        line.push("\"");
        line.push(part);
        line.push("\"");
    }
    Ok(line)
}

/// The `NAME=value` entries of `inherited` with the command's own changes over them, in the order
/// Windows wants. A name is the same in any case there.
pub(crate) fn environment_block<'a>(
    inherited: impl Iterator<Item = (OsString, OsString)>,
    changes: impl Iterator<Item = (&'a OsStr, Option<&'a OsStr>)>,
) -> Vec<OsString> {
    let mut block: BTreeMap<OsString, OsString> = BTreeMap::new();
    let mut put = |name: &OsStr, value: Option<&OsStr>| {
        let key = name.to_ascii_uppercase();
        let Some(value) = value else {
            block.remove(&key);
            return;
        };
        let mut entry = name.to_owned();
        entry.push("=");
        entry.push(value);
        block.insert(key, entry);
    };
    for (name, value) in inherited {
        put(&name, Some(&value));
    }
    for (name, value) in changes {
        put(name, value);
    }
    block.into_values().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_command_line_quotes_every_part_and_refuses_what_a_quote_would_change() {
        let mut command = Command::new(r"C:\Program Files\Maiker\maiker.exe");
        command.arg("daemon");
        assert_eq!(command_line(&command).unwrap(), r#""C:\Program Files\Maiker\maiker.exe" "daemon""#);
        for bad in [r#"a" b"#, r"C:\ends\"] {
            assert!(command_line(Command::new("maiker").arg(bad)).is_err());
        }
    }

    #[test]
    fn an_environment_has_the_commands_changes_over_what_it_inherits_whatever_the_case() {
        let inherited = [("Path", "old"), ("USERNAME", "me"), ("OLD_NAME", "4")]
            .map(|(name, value)| (OsString::from(name), OsString::from(value)));
        let mut command = Command::new("maiker");
        command.env("PATH", "new").env_remove("old_name").env("A", "1");
        let block = environment_block(inherited.into_iter(), command.get_envs());
        assert_eq!(block, ["A=1", "PATH=new", "USERNAME=me"]);
    }
}
