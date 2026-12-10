//! The command inside the shell Codex runs it through, for showing only: what is approved, hashed
//! and run is always the whole line.

/// Each shell Codex wraps a command in, with the words it puts before the command.
const WRAPPERS: [(&str, &[&str]); 5] = [
    ("bash", &["-lc", "-c"]),
    ("zsh", &["-lc", "-c"]),
    ("sh", &["-lc", "-c"]),
    ("powershell", &["-NoProfile -Command", "-Command"]),
    ("pwsh", &["-NoProfile -Command", "-Command"]),
];

/// `/usr/bin/bash -lc 'echo hi'` as the person would type it: `echo hi`. A line that is not exactly
/// a shell, its words and one command is returned as it is, so nothing it would run is ever hidden.
pub(crate) fn typed(line: &str) -> String {
    unwrapped(line).unwrap_or_else(|| line.to_owned())
}

fn unwrapped(line: &str) -> Option<String> {
    let (program, rest) = match line.strip_prefix('"') {
        Some(quoted) => quoted.split_once("\" ")?,
        None => line.split_once(' ')?,
    };
    let name = program.rsplit(['/', '\\']).next()?.to_ascii_lowercase();
    let name = name.strip_suffix(".exe").unwrap_or(&name);
    let (_, words) = WRAPPERS.iter().find(|(shell, _)| *shell == name)?;
    let command = words.iter().find_map(|words| rest.strip_prefix(words)?.strip_prefix(' '))?;
    one_word(command)
}

/// The text of a command line that is a single word in shell quoting, `None` when it is more.
fn one_word(text: &str) -> Option<String> {
    let mut out = String::new();
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        match c {
            '\'' => loop {
                match chars.next()? {
                    '\'' => break,
                    c => out.push(c),
                }
            },
            '"' => loop {
                match chars.next()? {
                    '"' => break,
                    '\\' => match chars.next()? {
                        c @ ('"' | '\\' | '$' | '`') => out.push(c),
                        c => out.extend(['\\', c]),
                    },
                    c => out.push(c),
                }
            },
            '\\' => out.push(chars.next()?),
            c if c.is_whitespace() => return None,
            c => out.push(c),
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::typed;

    #[test]
    fn a_command_is_shown_as_it_would_be_typed() {
        for (line, shown) in [
            ("/usr/bin/bash -lc 'echo hi'", "echo hi"),
            ("/bin/zsh -lc ls", "ls"),
            (r#"bash -lc "git commit -m \"it's done\"""#, r#"git commit -m "it's done""#),
            (r#"bash -lc 'echo '"'"'quoted'"'"''"#, "echo 'quoted'"),
            (r#""C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe" -Command 'Get-Date'"#, "Get-Date"),
        ] {
            assert_eq!(typed(line), shown, "{line}");
        }
    }

    #[test]
    fn a_line_that_is_more_than_one_wrapped_command_is_shown_whole() {
        for line in ["bash -lc 'echo hi' extra", "bash script.sh", "echo hi", "bash -lc 'unclosed", "python -c 'x'"] {
            assert_eq!(typed(line), line);
        }
    }
}
