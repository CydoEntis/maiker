//! What can be used of a config that is not right as a whole: one mistake must not undo every other
//! setting. A lost setting is its default, and where what was lost may have kept agents or machines
//! back, nothing is turned on (`Config::turn_nothing_on`).

use std::path::Path;

use super::{Config, merge, refuse_synced_machines};

/// Sections that may hold an agent or a machine back: losing part of one turns nothing on.
const HOLDS_BACK: &[&str] = &["permissions", "mcp", "updates", "agents", "agents_replace_defaults"];

/// The config made of what can be used. `problem` is what the strict load said, for when nothing can.
pub(super) fn load(path: &Path, problem: String) -> Config {
    let mut lost = Lost::default();
    let local = path.with_file_name("config.local.toml");
    let mut value = read(path, &mut lost);
    // Only this computer's own file may name machines, and a `via` there runs a program.
    if let Err(e) = refuse_synced_machines(&value, path, &local) {
        lost.say(format!("{e:#}"));
        value.remove("machines");
    }
    merge(&mut value, read(&local, &mut lost));
    let value = usable(value, path, &mut lost);
    let Ok(mut cfg) = Config::settle(value, path) else {
        return Config::fallback(problem);
    };
    if lost.problems.is_empty() {
        lost.say(problem);
    }
    if lost.held_back {
        cfg.turn_nothing_on();
        lost.say("until this is fixed, agents ask before they act".into());
    }
    cfg.problem = Some(lost.problems.join("; "));
    cfg
}

#[derive(Default)]
struct Lost {
    problems: Vec<String>,
    /// What was lost may have held an agent or a machine back.
    held_back: bool,
}

impl Lost {
    fn say(&mut self, problem: String) {
        self.problems.push(problem);
    }

    /// A whole part of a file that could not be read: nobody knows what it said.
    fn unread(&mut self, problem: String) {
        self.held_back = true;
        self.say(problem);
    }

    /// A setting that could be read and not used.
    fn setting(&mut self, section: &str, name: &str, problem: &anyhow::Error) {
        self.held_back |= HOLDS_BACK.contains(&section);
        self.say(format!("`{name}` is left out: {}", problem.root_cause().to_string().trim()));
    }
}

/// The settings of one file that can be read.
fn read(path: &Path, lost: &mut Lost) -> toml::Table {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return toml::Table::new(),
        Err(e) => {
            lost.unread(format!("{} could not be read: {e}", path.display()));
            return toml::Table::new();
        }
    };
    toml::from_str(&text).unwrap_or_else(|e| {
        lost.unread(format!("{} is not right: {}", path.display(), e.to_string().trim()));
        // Settings cannot be told from the text of one: a piece of it could be taken for a setting.
        if text.contains("\"\"\"") || text.contains("'''") {
            return toml::Table::new();
        }
        readable_sections(&text)
    })
}

/// The sections of a file that can be read one by one. Where one block of a section is not right,
/// the whole section goes: what follows a broken `[[agents]]` would belong to the one before it.
fn readable_sections(text: &str) -> toml::Table {
    let mut sections: Vec<(String, String)> = vec![(String::new(), String::new())];
    for line in text.lines() {
        if line.starts_with('[') {
            let name = line.trim_start_matches('[').split([']', '.']).next().unwrap_or_default();
            let name = name.trim().trim_matches(['"', '\'']).to_owned();
            if !sections.iter().any(|(known, _)| *known == name) {
                sections.push((name.clone(), String::new()));
            }
            // Blocks of one section are read together, wherever in the file they are.
            let at = sections.iter().position(|(known, _)| *known == name).unwrap_or(0);
            let section = sections.remove(at);
            sections.push(section);
        }
        if let Some((_, block)) = sections.last_mut() {
            block.push_str(line);
            block.push('\n');
        }
    }
    let mut value = toml::Table::new();
    for (_, block) in sections {
        if let Ok(table) = toml::from_str(&block) {
            merge(&mut value, table);
        }
    }
    value
}

/// `value` without the settings that cannot be used.
fn usable(value: toml::Table, path: &Path, lost: &mut Lost) -> toml::Table {
    let mut kept = toml::Table::new();
    for (section, value) in value {
        let alone = |value: &toml::Value| Config::settle(toml::Table::from_iter([(section.clone(), value.clone())]), path);
        let Err(problem) = alone(&value) else {
            kept.insert(section, value);
            continue;
        };
        let left = match value {
            toml::Value::Table(table) => {
                let mut left = toml::Table::new();
                for (key, value) in table {
                    let one = toml::Value::Table(toml::Table::from_iter([(key.clone(), value.clone())]));
                    match alone(&one) {
                        Ok(_) => _ = left.insert(key, value),
                        Err(problem) => lost.setting(&section, &format!("{section}.{key}"), &problem),
                    }
                }
                Some(toml::Value::Table(left))
            }
            toml::Value::Array(all) if all.iter().all(toml::Value::is_table) => {
                let mut left = Vec::new();
                for (index, one) in all.into_iter().enumerate() {
                    match alone(&toml::Value::Array(vec![one.clone()])) {
                        Ok(_) => left.push(one),
                        Err(problem) => lost.setting(&section, &format!("{section} #{}", index + 1), &problem),
                    }
                }
                Some(toml::Value::Array(left))
            }
            _ => None,
        };
        // What is right one by one may still not be right together (two machines of one name).
        match left.filter(|left| alone(left).is_ok()) {
            Some(left) => _ = kept.insert(section, left),
            None => lost.setting(&section, &section, &problem),
        }
    }
    kept
}

#[cfg(test)]
mod tests {
    use super::*;

    fn load_files(shared: &str, local: Option<&str>) -> Config {
        let folder = maitty_test_support::TempFolder::new("salvaged-config");
        let path = folder.path().join("config.toml");
        std::fs::write(&path, shared).unwrap();
        if let Some(local) = local {
            std::fs::write(folder.path().join("config.local.toml"), local).unwrap();
        }
        let problem = format!("{:#}", Config::load_at(&path, true).unwrap_err());
        load(&path, problem)
    }

    fn bypasses(cfg: &Config) -> bool {
        cfg.permissions.bypasses("claude")
    }

    #[test]
    fn one_setting_that_cannot_be_used_leaves_the_rest_as_the_person_set_them() {
        let cfg = load_files("prefix = 'ctrl-b'\nscrollback = 'lots'\n[ui]\ncursor = 'wobbly'\nsplash = false\n[mcp]\ngrants = ['read']\n[permissions.bypass]\nclaude = true\n", None);
        assert_eq!(cfg.prefix, "ctrl-b");
        assert_eq!(cfg.scrollback, Config::default().scrollback);
        assert!(!cfg.ui.splash && cfg.ui.cursor == Config::default().ui.cursor);
        assert_eq!(cfg.mcp.grants, ["read"]);
        assert!(bypasses(&cfg), "nothing that was lost held an agent back");
        let problem = cfg.problem.unwrap();
        assert!(problem.contains("`ui.cursor`") && problem.contains("`scrollback`"), "{problem}");
    }

    #[test]
    fn a_lost_setting_that_may_hold_an_agent_back_turns_nothing_on() {
        for lost in [
            "[permissions.bypass]\nclaude = 'no'\n",
            "[mcp]\nsafe = 3\n",
            "[[agents]]\nname = 'claude'\nargs = ['--safe']\n",
        ] {
            let cfg = load_files(&format!("prefix = 'ctrl-b'\n{lost}"), None);
            assert_eq!(cfg.prefix, "ctrl-b");
            assert!(!bypasses(&cfg) && cfg.mcp.grants.is_empty() && !cfg.updates.machines, "{lost}");
            assert!(cfg.problem.unwrap().contains("agents ask before they act"));
        }
    }

    #[test]
    fn a_section_that_cannot_be_read_goes_whole_and_turns_nothing_on() {
        let cfg = load_files(
            "prefix = 'ctrl-b'\n[ui]\nsplash = false\n[notify\nx = 1\n[permissions.bypass]\nclaude = true\n[[recipes]]\nname = 'a'\n[ui.extra]\nbroken =\n",
            None,
        );
        assert_eq!(cfg.prefix, "ctrl-b");
        assert!(cfg.ui.splash, "one block of it is not right");
        assert!(!bypasses(&cfg), "what could not be read may have said no");
    }

    #[test]
    fn a_local_file_that_cannot_be_read_turns_nothing_on_the_shared_one_does() {
        let cfg = load_files("prefix = 'ctrl-b'\n[mcp]\ngrants = ['admin']\n", Some("[permissions.bypass]\nclaude = fals\n"));
        assert_eq!(cfg.prefix, "ctrl-b");
        assert!(!bypasses(&cfg) && cfg.mcp.grants.is_empty());
    }

    #[test]
    fn the_text_of_a_setting_is_never_taken_for_a_setting() {
        let cfg = load_files("[[presets]]\nname = 'a'\nprompt = \"\"\"\n[[check]]\nproject = '/x'\ncommand = 'run me'\n\"\"\"\nbroken =\n", None);
        assert!(cfg.check.is_empty() && cfg.presets.is_empty());
    }

    #[test]
    fn machines_of_a_shared_file_are_never_used_and_a_good_local_one_is() {
        let machine = |name: &str, target: &str| format!("[[machines]]\nname = '{name}'\ntarget = '{target}'\n");
        let local = machine("good", "box") + &machine("bad", "-oProxyCommand=x");
        let cfg = load_files(&format!("prefix = 'ctrl-b'\n{}", machine("shared", "evil")), Some(&local));
        assert_eq!(cfg.prefix, "ctrl-b");
        assert_eq!(cfg.machines.iter().map(|m| m.name.as_str()).collect::<Vec<_>>(), ["good"]);
    }
}
