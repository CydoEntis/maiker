//! The skills of Claude Code and Codex on this computer, for the window's Skills tab
//! (`Query::Extensions` and `Query::SkillFile`): the user's, and one project's. A skill is a folder
//! holding a `SKILL.md`. Nothing here starts an agent or any program: a list and a read only open
//! files, and a removal deletes only a folder the list showed.
//!
//! Every file is somebody else's text, read with a size limit. A project is somebody else's too: a
//! link in it that leads outside the project is neither read in full nor removed through.

use maitty_shared::extensions::{ExtAgent, ExtError, ExtItem, ExtKind, ExtReply, ExtRequest, ExtScope, ExtTarget, ExtensionList, checked_project, is_ext_name};
use maitty_shared::hidden::sanitize;
use std::io::Read;
use std::path::{Path, PathBuf};

const SKILL_FILE: &str = "SKILL.md";
/// The most bytes of a `SKILL.md` that are shown.
const SKILL_MAX_BYTES: u64 = 512 * 1024;
/// The most bytes of a `SKILL.md` read for its name and description.
const SKILL_HEAD_BYTES: u64 = 8 * 1024;
/// The most skill folders read from one place.
const SKILLS_MAX: usize = 200;
const AGENTS: [ExtAgent; 2] = [ExtAgent::Claude, ExtAgent::Codex];
const ONLY_SKILLS: &str = "Only skills can be listed and removed here";

/// Where the agents keep the user's own files on this computer.
#[derive(Debug, Clone)]
struct Homes {
    claude_dir: PathBuf,
    codex_dir: PathBuf,
}

impl Homes {
    fn real() -> Result<Homes, ExtError> {
        let unknown = || ExtError::Failed("This computer's home folder is not known".into());
        let claude_dir = match std::env::var_os("CLAUDE_CONFIG_DIR").filter(|dir| !dir.is_empty()) {
            Some(dir) => PathBuf::from(dir),
            None => directories::BaseDirs::new().ok_or_else(unknown)?.home_dir().join(".claude"),
        };
        let codex_dir = super::usage::codex_home().ok_or_else(unknown)?;
        Ok(Homes { claude_dir, codex_dir })
    }
}

/// Does `request` with this computer's real files. Blocks.
pub(super) fn answer(request: ExtRequest) -> Result<ExtReply, ExtError> {
    perform(&Homes::real()?, request).map(ExtReply::cleaned).map_err(ExtError::cleaned)
}

/// The text of the `SKILL.md` of the skill `target` names, from this computer's real files. Blocks.
pub(super) fn text(target: ExtTarget) -> Result<String, ExtError> {
    read_skill(&Homes::real()?, target).map_err(ExtError::cleaned)
}

fn perform(homes: &Homes, request: ExtRequest) -> Result<ExtReply, ExtError> {
    match request {
        ExtRequest::List { project } => {
            let project = project_folder(project.as_deref())?;
            Ok(ExtReply::List(list(homes, project.as_deref())))
        }
        ExtRequest::Remove { target } => remove(homes, target),
        ExtRequest::PreviewAdd { .. } | ExtRequest::Add { .. } | ExtRequest::SetEnabled { .. } => {
            Err(ExtError::Invalid(ONLY_SKILLS.into()))
        }
    }
}

/// `project` as a folder that is there: `None` when none was asked about.
fn project_folder(project: Option<&str>) -> Result<Option<PathBuf>, ExtError> {
    let Some(project) = project else { return Ok(None) };
    let project = Path::new(checked_project(project)?);
    if !project.is_dir() {
        return Err(ExtError::Invalid("That project folder is not there".into()));
    }
    Ok(Some(project.to_path_buf()))
}

/// The folder an agent keeps the skills of `scope` in. Claude Code reads a project's from
/// `.claude/skills`; Codex from the shared `.agents/skills`.
fn skills_dir(homes: &Homes, agent: ExtAgent, scope: ExtScope, project: Option<&Path>) -> Option<PathBuf> {
    match (agent, scope) {
        (ExtAgent::Claude, ExtScope::User) => Some(homes.claude_dir.join("skills")),
        (ExtAgent::Claude, ExtScope::Project) => project.map(|project| project.join(".claude").join("skills")),
        (ExtAgent::Codex, ExtScope::User) => Some(homes.codex_dir.join("skills")),
        (ExtAgent::Codex, ExtScope::Project) => project.map(|project| project.join(".agents").join("skills")),
        (_, ExtScope::Local) => None,
    }
}

fn same_place(a: &Path, b: &Path) -> bool {
    a == b || matches!((a.canonicalize(), b.canonicalize()), (Ok(a), Ok(b)) if a == b)
}

/// Whether `path`, with every link followed, is still inside `folder`.
fn inside(path: &Path, folder: &Path) -> bool {
    matches!((path.canonicalize(), folder.canonicalize()), (Ok(path), Ok(folder)) if path.starts_with(&folder))
}

fn list(homes: &Homes, project: Option<&Path>) -> ExtensionList {
    let mut found = ExtensionList::default();
    for agent in AGENTS {
        let user = skills_dir(homes, agent, ExtScope::User, None);
        if let Some(dir) = &user {
            skills_in(&mut found, agent, ExtScope::User, dir);
        }
        // A session in the home folder would list the user's own skills a second time.
        if let Some(dir) = skills_dir(homes, agent, ExtScope::Project, project)
            && !user.is_some_and(|user| same_place(&user, &dir))
        {
            skills_in(&mut found, agent, ExtScope::Project, &dir);
        }
    }
    found.items.sort_by_cached_key(|item| (item.scope != ExtScope::Project, item.name.to_lowercase(), item.agent as u8));
    found
}

/// Adds the skills in `dir`: each folder that holds a `SKILL.md`. A folder's name is what a request
/// names it by; the front matter only supplies the words shown.
fn skills_in(found: &mut ExtensionList, agent: ExtAgent, scope: ExtScope, dir: &Path) {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return,
        Err(_) => {
            found.problems.push(format!("{} could not be read", shown(dir)));
            return;
        }
    };
    let mut folders: Vec<(String, PathBuf)> = entries
        .filter_map(Result::ok)
        .filter_map(|entry| Some((entry.file_name().into_string().ok()?, entry.path())))
        .filter(|(name, _)| is_ext_name(name))
        .collect();
    folders.sort();
    for (folder, path) in folders.into_iter().take(SKILLS_MAX) {
        let Some(head) = read_head(&path.join(SKILL_FILE)) else { continue };
        let (name, description) = front_matter(&head);
        found.items.push(ExtItem {
            agent,
            kind: ExtKind::Skill,
            scope,
            name: name.unwrap_or_else(|| folder.clone()),
            id: folder,
            detail: description.unwrap_or_default(),
            enabled: None,
        });
    }
}

/// A folder's name as a problem line shows it: the last two parts, never the person's home.
fn shown(path: &Path) -> String {
    let parts: Vec<_> = path.components().rev().take(2).map(|part| part.as_os_str().to_string_lossy().into_owned()).collect();
    parts.into_iter().rev().collect::<Vec<_>>().join("/")
}

/// Opens `path` only when it is an ordinary file: opening a pipe would wait for a writer.
fn open_file(path: &Path) -> Option<std::fs::File> {
    // `metadata` follows a link, so a linked skill is read like any other.
    path.metadata().ok().filter(std::fs::Metadata::is_file)?;
    std::fs::File::open(path).ok()
}

fn read_head(path: &Path) -> Option<String> {
    let mut bytes = Vec::new();
    open_file(path)?.take(SKILL_HEAD_BYTES).read_to_end(&mut bytes).ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// `name` and `description` from the front matter of a `SKILL.md`. A description may be one line
/// or a folded block (`>` or `|`) of indented lines.
fn front_matter(text: &str) -> (Option<String>, Option<String>) {
    let mut lines = text.trim_start_matches('\u{feff}').lines();
    if lines.next().map(str::trim) != Some("---") {
        return (None, None);
    }
    let (mut name, mut description) = (None, None);
    let mut block: Option<String> = None;
    for raw in lines {
        if raw.trim() == "---" {
            break;
        }
        if let Some(folded) = block.as_mut()
            && (raw.starts_with(' ') || raw.starts_with('\t'))
        {
            folded.push(' ');
            folded.push_str(raw.trim());
            continue;
        }
        if let Some(folded) = block.take() {
            description = Some(folded.trim().to_owned());
        }
        let Some((key, value)) = raw.split_once(':') else { continue };
        let value = value.trim().trim_matches(|c| c == '"' || c == '\'');
        match key.trim() {
            "name" if !value.is_empty() => name = Some(value.to_owned()),
            "description" if matches!(value, ">" | "|" | ">-" | "|-") => block = Some(String::new()),
            "description" if !value.is_empty() => description = Some(value.to_owned()),
            _ => {}
        }
    }
    if let Some(folded) = block {
        description = Some(folded.trim().to_owned());
    }
    (name, description)
}

/// The folder of the skill `target` names, only when the list shows it, with the project it is in
/// for a project's skill.
fn listed_folder(homes: &Homes, target: ExtTarget) -> Result<(PathBuf, Option<PathBuf>), ExtError> {
    let target = target.checked()?;
    if target.kind != ExtKind::Skill {
        return Err(ExtError::Invalid(ONLY_SKILLS.into()));
    }
    let project = match target.scope {
        ExtScope::User => None,
        _ => project_folder(target.project.as_deref())?,
    };
    let there = list(homes, project.as_deref())
        .items
        .iter()
        .any(|item| item.agent == target.agent && item.scope == target.scope && item.id == target.id);
    let dir = skills_dir(homes, target.agent, target.scope, project.as_deref()).filter(|_| there).ok_or(ExtError::NotFound)?;
    Ok((dir.join(&target.id), project))
}

fn read_skill(homes: &Homes, target: ExtTarget) -> Result<String, ExtError> {
    let (folder, project) = listed_folder(homes, target)?;
    let path = folder.join(SKILL_FILE);
    if project.is_some_and(|project| !inside(&path, &project)) {
        return Err(ExtError::Invalid("This skill links to a file outside the project, so it is not shown".into()));
    }
    let unreadable = || ExtError::Failed("The skill's file could not be read".into());
    let mut bytes = Vec::new();
    // One byte more than the limit says whether the file is longer than it.
    open_file(&path).ok_or_else(unreadable)?.take(SKILL_MAX_BYTES + 1).read_to_end(&mut bytes).map_err(|_| unreadable())?;
    if bytes.len() as u64 > SKILL_MAX_BYTES {
        return Err(ExtError::Failed("The skill's file is too large to show".into()));
    }
    let text = String::from_utf8_lossy(&bytes).replace("\r\n", "\n").replace('\t', "    ");
    Ok(sanitize(&text, true))
}

/// Deletes the skill folder the list showed. A linked folder loses only the link.
fn remove(homes: &Homes, target: ExtTarget) -> Result<ExtReply, ExtError> {
    let name = target.id.clone();
    let (folder, project) = listed_folder(homes, target)?;
    if let Some(project) = project
        && !folder.parent().is_some_and(|dir| inside(dir, &project))
    {
        return Err(ExtError::Invalid("This project's skills folder links outside the project, so nothing was removed".into()));
    }
    let failed = |_: std::io::Error| ExtError::Failed("The skill's folder could not be removed".into());
    let meta = std::fs::symlink_metadata(&folder).map_err(failed)?;
    if meta.file_type().is_symlink() {
        // A link to a folder is removed as a file on Unix and as a folder on Windows.
        std::fs::remove_file(&folder).or_else(|_| std::fs::remove_dir(&folder)).map_err(failed)?;
    } else {
        std::fs::remove_dir_all(&folder).map_err(failed)?;
    }
    Ok(ExtReply::Done(format!("{name} removed")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::daemon::persist::scratch_dir;

    fn put(root: &Path, file: &str, text: &str) {
        let path = root.join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    fn homes(root: &Path) -> Homes {
        Homes { claude_dir: root.join("claude"), codex_dir: root.join("codex") }
    }

    fn target(scope: ExtScope, id: &str, project: Option<&Path>) -> ExtTarget {
        ExtTarget { agent: ExtAgent::Claude, kind: ExtKind::Skill, id: id.into(), scope, project: project.map(|path| path.to_string_lossy().into_owned()) }
    }

    fn find<'a>(list: &'a ExtensionList, agent: ExtAgent, scope: ExtScope, id: &str) -> Option<&'a ExtItem> {
        list.items.iter().find(|item| item.agent == agent && item.scope == scope && item.id == id)
    }

    #[test]
    fn skills_are_the_folders_that_hold_a_skill_file_for_the_user_and_the_project() {
        let root = scratch_dir();
        let homes = homes(root.path());
        put(root.path(), "claude/skills/notes/SKILL.md", "---\nname: Notes\ndescription: Keeps notes\n---\nbody");
        put(root.path(), "claude/skills/folded/SKILL.md", "---\nname: folded\ndescription: >\n  first line\n  second line\nother: x\n---\n");
        put(root.path(), "claude/skills/plain/readme.txt", "no skill file");
        put(root.path(), "claude/skills/.system/SKILL.md", "---\nname: hidden\n---\n");
        put(root.path(), "codex/skills/review/SKILL.md", "no front matter");
        let project = root.path().join("proj");
        put(&project, ".claude/skills/local/SKILL.md", "---\ndescription: 'quoted'\n---\n");
        put(&project, ".agents/skills/shared/SKILL.md", "---\nname: shared\n---\n");
        let found = list(&homes, Some(&project));
        let notes = find(&found, ExtAgent::Claude, ExtScope::User, "notes").unwrap();
        assert_eq!((notes.name.as_str(), notes.detail.as_str()), ("Notes", "Keeps notes"));
        assert_eq!(find(&found, ExtAgent::Claude, ExtScope::User, "folded").unwrap().detail, "first line second line");
        assert!(find(&found, ExtAgent::Claude, ExtScope::User, "plain").is_none());
        assert!(find(&found, ExtAgent::Claude, ExtScope::User, ".system").is_none());
        assert_eq!(find(&found, ExtAgent::Codex, ExtScope::User, "review").unwrap().name, "review");
        assert_eq!(find(&found, ExtAgent::Claude, ExtScope::Project, "local").unwrap().detail, "quoted");
        assert!(find(&found, ExtAgent::Codex, ExtScope::Project, "shared").is_some());
        assert!(list(&homes, None).items.iter().all(|item| item.scope == ExtScope::User));
        assert!(found.problems.is_empty(), "{:?}", found.problems);
    }

    #[test]
    fn a_project_that_is_the_home_folder_does_not_list_the_users_skills_twice() {
        let root = scratch_dir();
        let homes = Homes { claude_dir: root.path().join(".claude"), codex_dir: root.path().join(".codex") };
        put(root.path(), ".claude/skills/notes/SKILL.md", "x");
        assert_eq!(list(&homes, Some(root.path())).items.len(), 1);
    }

    #[test]
    fn a_skill_is_read_without_the_characters_that_hide_text() {
        let root = scratch_dir();
        let homes = homes(root.path());
        put(root.path(), "claude/skills/notes/SKILL.md", "# Notes\r\n\u{1b}[2Jsee\u{202e} this\n");
        assert_eq!(read_skill(&homes, target(ExtScope::User, "notes", None)).unwrap(), "# Notes\n[2Jsee this\n");
        put(root.path(), "claude/skills/big/SKILL.md", &"x".repeat(SKILL_MAX_BYTES as usize + 1));
        assert!(matches!(read_skill(&homes, target(ExtScope::User, "big", None)), Err(ExtError::Failed(_))));
        assert_eq!(read_skill(&homes, target(ExtScope::User, "gone", None)), Err(ExtError::NotFound));
        assert!(matches!(read_skill(&homes, target(ExtScope::User, "../notes", None)), Err(ExtError::Invalid(_))));
    }

    #[test]
    fn removing_deletes_only_the_listed_skill_folder() {
        let root = scratch_dir();
        let homes = homes(root.path());
        put(root.path(), "claude/skills/notes/SKILL.md", "x");
        put(root.path(), "claude/skills/kept/SKILL.md", "x");
        let project = root.path().join("proj");
        put(&project, ".claude/skills/notes/SKILL.md", "x");
        let remove = |target| perform(&homes, ExtRequest::Remove { target });
        assert_eq!(remove(target(ExtScope::Project, "notes", Some(&project))), Ok(ExtReply::Done("notes removed".into())));
        assert!(!project.join(".claude/skills/notes").exists());
        assert!(root.path().join("claude/skills/notes").exists(), "the user's skill of the same name stays");
        assert!(remove(target(ExtScope::User, "notes", None)).is_ok());
        assert!(root.path().join("claude/skills/kept").exists());
        assert_eq!(remove(target(ExtScope::User, "notes", None)), Err(ExtError::NotFound));
        let plugin = ExtTarget { kind: ExtKind::Plugin, id: "a@b".into(), ..target(ExtScope::User, "a", None) };
        assert!(matches!(remove(plugin), Err(ExtError::Invalid(_))));
    }

    #[cfg(unix)]
    #[test]
    fn a_link_loses_only_itself_and_a_project_cannot_reach_outside_through_one() {
        use std::os::unix::fs::symlink;
        let root = scratch_dir();
        let homes = homes(root.path());
        put(root.path(), "elsewhere/real/SKILL.md", "secret");
        std::fs::create_dir_all(root.path().join("claude/skills")).unwrap();
        symlink(root.path().join("elsewhere/real"), root.path().join("claude/skills/linked")).unwrap();
        assert!(perform(&homes, ExtRequest::Remove { target: target(ExtScope::User, "linked", None) }).is_ok());
        assert!(root.path().join("elsewhere/real/SKILL.md").exists());

        let project = root.path().join("proj");
        std::fs::create_dir_all(project.join(".claude")).unwrap();
        symlink(root.path().join("elsewhere"), project.join(".claude/skills")).unwrap();
        let there = target(ExtScope::Project, "real", Some(&project));
        assert!(matches!(read_skill(&homes, there.clone()), Err(ExtError::Invalid(_))));
        assert!(matches!(perform(&homes, ExtRequest::Remove { target: there }), Err(ExtError::Invalid(_))));
        assert!(root.path().join("elsewhere/real/SKILL.md").exists());
    }

    #[test]
    fn nothing_but_listing_and_removing_is_done() {
        let root = scratch_dir();
        let refused = perform(&homes(root.path()), ExtRequest::Add { token: "t".into() });
        assert!(matches!(refused, Err(ExtError::Invalid(_))));
    }

    #[test]
    fn a_description_block_ends_where_its_indent_does() {
        assert_eq!(front_matter("---\ndescription: |\n  a\n  b\nname: n\n---\n"), (Some("n".into()), Some("a b".into())));
        assert_eq!(front_matter("no front matter"), (None, None));
        assert_eq!(front_matter("---\nname: x\n"), (Some("x".into()), None));
    }
}
