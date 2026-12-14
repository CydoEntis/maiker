//! The settings both apps share: read off the loaded config, and changed in config.toml.
//!
//! The terminal app writes the same file through `config::edit_config`; this is the daemon's
//! typed route to it for the desktop app (`Command::SetSetting`). The value is checked before
//! the file is opened, so a refused change leaves it untouched.

use crate::config::{
    Config, HELPERS_AT_ONCE, HELPERS_MAY, NEW_AGENTS, bypass_agents, edit_config_at,
    validate_spinner,
};
use crate::settings_view::{
    HelpersMay, SETTING_TEXT_MAX_BYTES, SettingKey, SettingValue, SharedSettings,
};
use anyhow::{Context, Result};
use maitty_shared::sounds;
use std::path::Path;

/// The longest theme name; the built-in ones are well under it.
const THEME_NAME_MAX_BYTES: usize = 64;

/// The shared settings as the loaded config has them.
pub fn read(cfg: &Config) -> SharedSettings {
    SharedSettings {
        config_problem: cfg.problem.clone().unwrap_or_default(),
        default_agent: cfg.sessions.agent.clone(),
        new_session_view: cfg.ui.new_session_view,
        sidebar_side: if cfg.ui.sidebar_position == "right" {
            crate::settings_view::SidebarSide::Right
        } else {
            crate::settings_view::SidebarSide::Left
        },
        theme_dark: cfg.theme_dark.clone(),
        theme_light: cfg.theme_light.clone(),
        appearance: if cfg.appearance == "light" {
            crate::settings_view::Appearance::Light
        } else {
            crate::settings_view::Appearance::Dark
        },
        spinner: cfg.ui.spinner.clone(),
        start_dir: cfg.ui.start_dir.clone(),
        reduce_motion: !cfg.ui.motion,
        window_style: cfg.ui.window_style,
        bypass_off: bypass_agents()
            .filter(|agent| !cfg.permissions.bypasses(agent))
            .map(|agent| agent.to_string())
            .collect(),
        update_machines: cfg.updates.machines,
        helpers: match cfg.sessions.helpers.as_str() {
            "always" => HelpersMay::Always,
            "never" => HelpersMay::Never,
            _ => HelpersMay::Ask,
        },
        helpers_at_once: u8::try_from(cfg.helpers_at_once()).unwrap_or(u8::MAX),
        sound_needs: sound_word(cfg.notify.sound && cfg.notify.sound_on_needs, &cfg.notify.sound_needs),
        sound_done: sound_word(cfg.notify.sound && cfg.notify.sound_on_done, &cfg.notify.sound_done),
        sound_volume: cfg.notify.volume.clone(),
        worktree_per_agent: cfg.worktree.per_agent,
        worktree_from_default: cfg.worktree.base_on_default,
    }
}

/// What a sound setting reads as: `off` while that sound is not wanted, else the sound the config names.
fn sound_word(wanted: bool, named: &str) -> String {
    if wanted { named.to_string() } else { sounds::OFF.to_string() }
}

/// `word` when it is one of `offered`. An error names the setting and what it takes.
fn one_of<'a>(setting: &str, word: &'a str, offered: &[&str]) -> Result<&'a str> {
    anyhow::ensure!(
        offered.contains(&word),
        "{setting} is \"{word}\"; use one of: {}",
        offered.join(", ")
    );
    Ok(word)
}

/// Where one setting lives in config.toml, and what to write there.
struct Edit {
    path: Vec<&'static str>,
    value: toml_edit::Value,
    /// Other spellings of the key that are read, and would clash with the one written.
    aliases: &'static [&'static str],
}

fn edit(path: &'static [&'static str], value: impl Into<toml_edit::Value>) -> Edit {
    Edit {
        path: path.to_vec(),
        value: value.into(),
        aliases: &[],
    }
}

fn theme_name(name: &str) -> Result<&str> {
    anyhow::ensure!(
        !name.is_empty()
            && name.len() <= THEME_NAME_MAX_BYTES
            && name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')),
        "a theme name is 1 to {THEME_NAME_MAX_BYTES} letters, digits, dashes, dots or underscores"
    );
    Ok(name)
}

/// Check `value` for `key` and say what to write: one key, or for the bypass switches one per agent.
fn plan(key: SettingKey, value: SettingValue) -> Result<Vec<Edit>> {
    if let (SettingKey::SoundNeeds | SettingKey::SoundDone, SettingValue::Text(word)) = (key, &value) {
        return plan_sound(key == SettingKey::SoundNeeds, word);
    }
    let (SettingKey::BypassOff, SettingValue::List(off)) = (key, &value) else {
        return plan_one(key, value).map(|edit| vec![edit]);
    };
    if let Some(unknown) = off
        .iter()
        .find(|agent| !bypass_agents().any(|known| known == agent.as_str()))
    {
        anyhow::bail!(
            "bypass permissions has no switch for \"{unknown}\"; use one of: {}",
            bypass_agents().collect::<Vec<_>>().join(", ")
        );
    }
    Ok(bypass_agents()
        .map(|agent| Edit {
            path: vec!["permissions", "bypass", agent],
            value: (!off.iter().any(|name| name == agent)).into(),
            aliases: &[],
        })
        .collect())
}

/// A sound choice: `off` switches that sound off and leaves the name it had; a sound's name picks it, switches it on, and
/// turns sounds on as a whole, since choosing a sound means wanting to hear it.
fn plan_sound(needs: bool, word: &str) -> Result<Vec<Edit>> {
    let (switch, name) = if needs { ("sound_on_needs", "sound_needs") } else { ("sound_on_done", "sound_done") };
    anyhow::ensure!(
        sounds::CHOICES.contains(&word),
        "the sound is \"{word}\"; use one of: {}",
        sounds::CHOICES.join(", ")
    );
    let under_notify = |key: &'static str, value: toml_edit::Value| Edit { path: vec!["notify", key], value, aliases: &[] };
    if word == sounds::OFF {
        return Ok(vec![under_notify(switch, false.into())]);
    }
    Ok(vec![
        under_notify("sound", true.into()),
        under_notify(switch, true.into()),
        under_notify(name, word.into()),
    ])
}

/// Check `value` for a key kept in one place. Errors name the setting and what it takes.
fn plan_one(key: SettingKey, value: SettingValue) -> Result<Edit> {
    use SettingValue as V;
    Ok(match (key, value) {
        (SettingKey::DefaultAgent, V::Text(agent)) => {
            anyhow::ensure!(
                NEW_AGENTS.contains(&agent.as_str()),
                "default agent is \"{agent}\"; use one of: {}",
                NEW_AGENTS.join(", ")
            );
            edit(&["sessions", "agent"], agent)
        }
        (SettingKey::NewSessionView, V::NewSessionView(view)) => {
            edit(&["ui", "new_session_view"], view.as_str())
        }
        (SettingKey::SidebarSide, V::SidebarSide(side)) => Edit {
            aliases: &["sidebar_side"],
            ..edit(&["ui", "sidebar_position"], side.as_str())
        },
        (SettingKey::ThemeDark, V::Text(name)) => edit(&["theme_dark"], theme_name(&name)?),
        (SettingKey::ThemeLight, V::Text(name)) => edit(&["theme_light"], theme_name(&name)?),
        (SettingKey::Appearance, V::Appearance(mode)) => edit(&["appearance"], mode.as_str()),
        (SettingKey::Spinner, V::List(frames)) => {
            validate_spinner(&frames)?;
            edit(
                &["ui", "spinner"],
                frames
                    .iter()
                    .map(String::as_str)
                    .collect::<toml_edit::Array>(),
            )
        }
        (SettingKey::StartDir, V::Text(dir)) => {
            anyhow::ensure!(
                dir.len() <= SETTING_TEXT_MAX_BYTES && !dir.chars().any(char::is_control),
                "the start folder is at most {SETTING_TEXT_MAX_BYTES} bytes with no control characters"
            );
            edit(&["ui", "start_dir"], dir)
        }
        (SettingKey::UpdateMachines, V::Bool(on)) => edit(&["updates", "machines"], on),
        (SettingKey::Helpers, V::Text(may)) => edit(
            &["sessions", "helpers"],
            one_of("when an agent wants helpers", &may, HELPERS_MAY)?,
        ),
        (SettingKey::HelpersAtOnce, V::Text(limit)) => edit(
            &["sessions", "helpers_at_once"],
            one_of("helpers working at once", &limit, HELPERS_AT_ONCE)?,
        ),
        (SettingKey::SoundVolume, V::Text(word)) => edit(
            &["notify", "volume"],
            one_of("the sound volume", &word, maitty_settings::config::VOLUMES)?,
        ),
        (SettingKey::WorktreePerAgent, V::Bool(on)) => edit(&["worktree", "per_agent"], on),
        (SettingKey::WorktreeFromDefault, V::Bool(on)) => {
            edit(&["worktree", "base_on_default"], on)
        }
        (SettingKey::ReduceMotion, V::Bool(reduce)) => Edit {
            aliases: &["reduce_motion"],
            ..edit(&["ui", "motion"], !reduce)
        },
        (SettingKey::WindowStyle, V::WindowStyle(style)) => {
            edit(&["ui", "window_style"], style.as_str())
        }
        (key, value) => anyhow::bail!("{key:?} does not take {value:?}"),
    })
}

/// Change one shared setting in `file`, keeping its comments and every other key. A missing
/// file is created.
pub fn apply_to(file: &Path, key: SettingKey, value: SettingValue) -> Result<()> {
    let changes = plan(key, value)?;
    edit_config_at(file, |doc| {
        for change in changes {
            let (leaf, tables) = change.path.split_last().context("empty setting path")?;
            let mut table = doc.as_table_mut();
            for part in tables {
                if !table.contains_key(part) {
                    let mut new = toml_edit::Table::new();
                    new.set_implicit(true);
                    table.insert(part, toml_edit::Item::Table(new));
                }
                table = table[*part]
                    .as_table_mut()
                    .with_context(|| format!("`{part}` in config.toml is not a table"))?;
            }
            for alias in change.aliases {
                table.remove(alias);
            }
            let mut value = change.value;
            if let Some(old) = table.get_mut(leaf).and_then(toml_edit::Item::as_value_mut) {
                // Replacing the whole entry discards comments attached to its key and value.
                *value.decor_mut() = old.decor().clone();
                *old = value;
            } else {
                table.insert(leaf, toml_edit::value(value));
            }
        }
        Ok(())
    })
}

/// [`apply_to`] on the user's config.toml.
pub fn apply(key: SettingKey, value: SettingValue) -> Result<()> {
    apply_to(&crate::config::config_path(), key, value)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings_view::{Appearance, NewSessionView, SidebarSide, WindowStyle};

    const FIXTURE: &str = "# my config\ntheme = \"night\"\n\n[ui]\n# where the sidebar sits\nsidebar_position = \"left\" # keep\nsplash = true\nmotion = true\n\n[notify]\ndesktop = true\n";

    fn dir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            concat!(env!("APP_COMMAND"), "-shared-settings-{}-{}"),
            name,
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn load(file: &Path) -> Config {
        Config::load_at(file, false).unwrap()
    }

    #[test]
    fn a_config_from_before_the_new_keys_reads_their_defaults() {
        let dir = dir("old");
        let file = dir.join("config.toml");
        std::fs::write(&file, FIXTURE).unwrap();
        let settings = read(&load(&file));
        assert_eq!(settings.new_session_view, NewSessionView::Chat);
        assert_eq!(settings.window_style, WindowStyle::Glass);
        assert_eq!(settings.sidebar_side, SidebarSide::Left);
        assert!(!settings.reduce_motion);
        assert_eq!(settings.appearance, Appearance::Dark);
        assert_eq!(read(&Config::default()).default_agent, "last used");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn choosing_a_sound_switches_it_on_and_off_switches_only_that_sound_off() {
        let dir = dir("sound");
        let file = dir.join("config.toml");
        std::fs::write(&file, "[notify]\nsound = false\nsound_on_done = false\n").unwrap();
        assert_eq!((read(&load(&file)).sound_needs, read(&load(&file)).sound_done), ("off".into(), "off".into()), "sounds off reads as off");
        apply_to(&file, SettingKey::SoundNeeds, SettingValue::Text("bell".into())).unwrap();
        let after = read(&load(&file));
        assert_eq!(after.sound_needs, "bell", "choosing a sound turns sounds on");
        assert_eq!(after.sound_done, "off", "the finished sound stays off");
        apply_to(&file, SettingKey::SoundDone, SettingValue::Text("ping".into())).unwrap();
        apply_to(&file, SettingKey::SoundNeeds, SettingValue::Text("off".into())).unwrap();
        let after = read(&load(&file));
        assert_eq!((after.sound_needs.as_str(), after.sound_done.as_str()), ("off", "ping"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_sound_or_volume_the_app_does_not_offer_is_refused_and_leaves_the_file_alone() {
        let dir = dir("sound-bad");
        let file = dir.join("config.toml");
        std::fs::write(&file, FIXTURE).unwrap();
        assert!(apply_to(&file, SettingKey::SoundNeeds, SettingValue::Text("airhorn".into())).is_err());
        assert!(apply_to(&file, SettingKey::SoundVolume, SettingValue::Text("deafening".into())).is_err());
        assert!(apply_to(&file, SettingKey::SoundDone, SettingValue::Bool(true)).is_err());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), FIXTURE);
        apply_to(&file, SettingKey::SoundVolume, SettingValue::Text("quiet".into())).unwrap();
        assert_eq!(read(&load(&file)).sound_volume, "quiet");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_spec_names_are_read_as_aliases() {
        let dir = dir("alias");
        let file = dir.join("config.toml");
        std::fs::write(
            &file,
            "[ui]\nsidebar_side = \"right\"\nreduce_motion = true\nnew_session_view = \"terminal\"\nwindow_style = \"glass\"\n",
        )
        .unwrap();
        let settings = read(&load(&file));
        assert_eq!(settings.sidebar_side, SidebarSide::Right);
        assert!(settings.reduce_motion);
        assert_eq!(settings.new_session_view, NewSessionView::Terminal);
        assert_eq!(settings.window_style, WindowStyle::Glass);
        // The canonical name wins over the inverse spelling when a file has both.
        std::fs::write(&file, "[ui]\nmotion = true\nreduce_motion = true\n").unwrap();
        assert!(!read(&load(&file)).reduce_motion);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn setting_one_key_changes_only_that_line() {
        let dir = dir("one");
        let file = dir.join("config.toml");
        std::fs::write(&file, FIXTURE).unwrap();
        apply_to(
            &file,
            SettingKey::SidebarSide,
            SettingValue::SidebarSide(SidebarSide::Right),
        )
        .unwrap();
        let text = std::fs::read_to_string(&file).unwrap();
        assert_eq!(
            text,
            FIXTURE.replace(
                "sidebar_position = \"left\"",
                "sidebar_position = \"right\""
            )
        );
        assert_eq!(read(&load(&file)).sidebar_side, SidebarSide::Right);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_bypass_switches_are_written_one_per_agent_and_read_back() {
        let dir = dir("bypass");
        let file = dir.join("config.toml");
        std::fs::write(&file, FIXTURE).unwrap();
        assert_eq!(read(&load(&file)).bypass_off, ["claude", "codex", "gemini"], "all off by default");
        apply_to(
            &file,
            SettingKey::BypassOff,
            SettingValue::List(vec!["codex".into()]),
        )
        .unwrap();
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(text.starts_with(FIXTURE), "the rest of the file is kept: {text}");
        assert!(text.contains("[permissions.bypass]\nclaude = true\ncodex = false\ngemini = true\n"), "{text}");
        assert_eq!(read(&load(&file)).bypass_off, ["codex"]);
        apply_to(&file, SettingKey::BypassOff, SettingValue::List(vec![])).unwrap();
        assert!(read(&load(&file)).bypass_off.is_empty());
        let refused = apply_to(
            &file,
            SettingKey::BypassOff,
            SettingValue::List(vec!["aider".into()]),
        );
        assert!(refused.unwrap_err().to_string().contains("no switch for \"aider\""));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_helper_settings_are_written_as_their_words_and_read_back() {
        let dir = dir("helpers");
        let file = dir.join("config.toml");
        std::fs::write(&file, FIXTURE).unwrap();
        let unset = read(&load(&file));
        assert_eq!((unset.helpers, unset.helpers_at_once), (HelpersMay::Ask, 4));
        apply_to(&file, SettingKey::Helpers, SettingValue::Text("never".into())).unwrap();
        apply_to(&file, SettingKey::HelpersAtOnce, SettingValue::Text("8".into())).unwrap();
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(text.starts_with(FIXTURE), "the rest of the file is kept: {text}");
        let set = read(&load(&file));
        assert_eq!((set.helpers, set.helpers_at_once), (HelpersMay::Never, 8));
        // A limit saved before the choices changed reads as the one that replaced it.
        std::fs::write(&file, "[sessions]\nhelpers_at_once = \"3\"\n").unwrap();
        assert_eq!(read(&load(&file)).helpers_at_once, 4);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_new_key_is_added_and_a_missing_file_is_created() {
        let dir = dir("new");
        let file = dir.join("nested").join("config.toml");
        apply_to(
            &file,
            SettingKey::WindowStyle,
            SettingValue::WindowStyle(WindowStyle::Glass),
        )
        .unwrap();
        apply_to(&file, SettingKey::ReduceMotion, SettingValue::Bool(true)).unwrap();
        let settings = read(&load(&file));
        assert_eq!(settings.window_style, WindowStyle::Glass);
        assert!(settings.reduce_motion);
        assert!(
            std::fs::read_to_string(&file)
                .unwrap()
                .contains("motion = false")
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn writing_a_canonical_key_drops_its_alias_so_the_file_still_loads() {
        let dir = dir("drop");
        let file = dir.join("config.toml");
        std::fs::write(
            &file,
            "[ui]\nsidebar_side = \"right\"\nreduce_motion = true\n",
        )
        .unwrap();
        apply_to(
            &file,
            SettingKey::SidebarSide,
            SettingValue::SidebarSide(SidebarSide::Left),
        )
        .unwrap();
        apply_to(&file, SettingKey::ReduceMotion, SettingValue::Bool(false)).unwrap();
        let settings = read(&load(&file));
        assert_eq!(settings.sidebar_side, SidebarSide::Left);
        assert!(!settings.reduce_motion);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_crlf_file_is_edited_without_losing_a_line() {
        let dir = dir("crlf");
        let file = dir.join("config.toml");
        let crlf = FIXTURE.replace('\n', "\r\n");
        std::fs::write(&file, &crlf).unwrap();
        apply_to(
            &file,
            SettingKey::StartDir,
            SettingValue::Text("C:\\code".into()),
        )
        .unwrap();
        let text = std::fs::read_to_string(&file).unwrap();
        // toml_edit writes LF (as the terminal app's own edits already do); no line is lost
        // and the new one is the only addition.
        assert_eq!(
            text.replace("start_dir = 'C:\\code'\n", ""),
            FIXTURE,
            "{text:?}"
        );
        assert_eq!(read(&load(&file)).start_dir, "C:\\code");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_refused_value_leaves_the_file_untouched() {
        let dir = dir("bad");
        let file = dir.join("config.toml");
        std::fs::write(&file, FIXTURE).unwrap();
        let too_many = vec!["a".to_string(); 65];
        let refused = [
            (
                SettingKey::DefaultAgent,
                SettingValue::Text("rm -rf".into()),
            ),
            (SettingKey::ThemeDark, SettingValue::Text("../evil".into())),
            (SettingKey::ThemeLight, SettingValue::Text(String::new())),
            (SettingKey::Spinner, SettingValue::List(too_many)),
            (
                SettingKey::Spinner,
                SettingValue::List(vec!["\u{1b}".into()]),
            ),
            (SettingKey::StartDir, SettingValue::Text("a\nb".into())),
            (SettingKey::StartDir, SettingValue::Text("x".repeat(5000))),
            (SettingKey::Helpers, SettingValue::Text("sometimes".into())),
            (SettingKey::Helpers, SettingValue::Text("ask; rm -rf".into())),
            // A limit Settings does not offer, the one it used to among them.
            (SettingKey::HelpersAtOnce, SettingValue::Text("3".into())),
            (SettingKey::HelpersAtOnce, SettingValue::Text("64".into())),
            (SettingKey::HelpersAtOnce, SettingValue::Bool(true)),
            // The wrong kind of value for the key.
            (SettingKey::ReduceMotion, SettingValue::Text("yes".into())),
            (
                SettingKey::WindowStyle,
                SettingValue::SidebarSide(SidebarSide::Left),
            ),
        ];
        for (key, value) in refused {
            assert!(
                apply_to(&file, key, value.clone()).is_err(),
                "{key:?} {value:?}"
            );
            assert_eq!(std::fs::read_to_string(&file).unwrap(), FIXTURE);
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_config_with_a_syntax_error_is_left_alone() {
        let dir = dir("broken");
        let file = dir.join("config.toml");
        std::fs::write(&file, "[ui\n").unwrap();
        assert!(
            apply_to(
                &file,
                SettingKey::Appearance,
                SettingValue::Appearance(Appearance::Light)
            )
            .is_err()
        );
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "[ui\n");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
