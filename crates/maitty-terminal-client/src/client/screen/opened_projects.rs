//! The projects the sidebar lists: a folder on a machine, opened by a session in it or by you. The rules are the
//! desktop app's (`apps/gui/src/features/workspace/model/openedProjects.ts`), ported with its tests, so both apps put a
//! session under the same project. The list is saved in the TUI's own file (`OpenedFile`), never the desktop's.
//! Docs: DATABASE.md, "the TUI's opened projects"; UI.md, "the sidebar".

use crate::client::ids::ClientSession;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// A project: a folder on one machine. The same folder on two machines is two projects, because each machine has its
/// own checkout. `machine` is the configured name of another machine, `None` for this computer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpenedProject {
    #[serde(default)]
    pub machine: Option<String>,
    pub folder: String,
}

impl OpenedProject {
    #[cfg(test)]
    pub fn here(folder: impl Into<String>) -> OpenedProject {
        OpenedProject { machine: None, folder: folder.into() }
    }
}

/// A session as the projects see it: where it works now and, in git, its repository's main checkout.
#[derive(Debug, Clone, PartialEq)]
pub(in crate::client) struct Placed {
    pub id: ClientSession,
    pub machine: Option<String>,
    pub cwd: String,
    /// The main checkout of its repository (a linked worktree's too), `None` outside git.
    pub repo_root: Option<String>,
    /// Creation order: a lower number was made first.
    pub created: u64,
    /// It has ended but is still listed.
    pub ended: bool,
}

/// A project with its sessions in creation order. `loose` marks a machine's one group that is no project: its sessions
/// in this computer's start folder or another machine's home. It is never saved as a project.
#[derive(Debug, Clone, PartialEq)]
pub(in crate::client) struct ProjectSessions {
    pub project: OpenedProject,
    pub sessions: Vec<ClientSession>,
    pub loose: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub(in crate::client) struct MachineProjects {
    pub machine: Option<String>,
    pub projects: Vec<ProjectSessions>,
}

#[derive(Debug, Clone, PartialEq)]
pub(in crate::client) struct ProjectGrouping {
    /// This computer first, then the other machines by name. A machine with no project is not listed.
    pub machines: Vec<MachineProjects>,
    /// Every opened project after adding the ones a session needed, in the order they were opened.
    pub opened: Vec<OpenedProject>,
}

/// Why a project cannot close: these sessions in it have not ended.
#[derive(Debug, Clone, PartialEq)]
pub(in crate::client) struct SessionsRunning(pub Vec<ClientSession>);

const WINDOWS_SEPARATOR: char = '\\';
const POSIX_SEPARATOR: char = '/';

/// A drive (`C:\`, `c:/`) or a share (`\\server`): such a path is compared the way Windows compares it.
fn is_windows_path(folder: &str) -> bool {
    let b = folder.as_bytes();
    (b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && (b[2] == b'\\' || b[2] == b'/')) || folder.starts_with("\\\\")
}

/// A folder of macOS's own layout: its usual volumes keep a name's case and ignore it when they look one up.
fn is_macos_path(folder: &str) -> bool {
    ["/Users", "/Volumes"]
        .iter()
        .any(|top| folder.strip_prefix(top).is_some_and(|rest| rest.is_empty() || rest.starts_with('/')))
}

fn is_bare_drive(folder: &str) -> bool {
    let b = folder.as_bytes();
    b.len() == 2 && b[0].is_ascii_alphabetic() && b[1] == b':'
}

/// One spelling per folder for comparing, never for showing. macOS ignores case, read from the path itself because a
/// remote folder comes with no system. Windows takes either slash and ignores case, and git writes a main checkout as
/// `C:/dev/x` while a shell reports `C:\dev\x`.
fn folder_key(folder: &str) -> String {
    let windows = is_windows_path(folder);
    let separator = if windows { WINDOWS_SEPARATOR } else { POSIX_SEPARATOR };
    let spelled = if windows {
        folder.replace(POSIX_SEPARATOR, "\\").to_lowercase()
    } else if is_macos_path(folder) {
        folder.to_lowercase()
    } else {
        folder.to_string()
    };
    let trimmed = spelled.trim_end_matches(['\\', '/']);
    // A root keeps its separator, so `/` and `C:\` still contain what is under them.
    if trimmed.is_empty() || is_bare_drive(trimmed) {
        return format!("{trimmed}{separator}");
    }
    trimmed.to_string()
}

fn contains(outer: &str, inner: &str) -> bool {
    if outer == inner {
        return true;
    }
    let separator = if is_windows_path(outer) { WINDOWS_SEPARATOR } else { POSIX_SEPARATOR };
    if outer.ends_with(separator) {
        inner.starts_with(outer)
    } else {
        inner.starts_with(&format!("{outer}{separator}"))
    }
}

/// Machine names are compared without regard to case, as they are configured.
pub(in crate::client) fn same_machine(a: Option<&str>, b: Option<&str>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => a.eq_ignore_ascii_case(b),
        (a, b) => a.is_none() && b.is_none(),
    }
}

pub(in crate::client) fn same_project(a: &OpenedProject, b: &OpenedProject) -> bool {
    same_machine(a.machine.as_deref(), b.machine.as_deref()) && folder_key(&a.folder) == folder_key(&b.folder)
}

/// `a` and `b` name the same folder, in any spelling the machine's file system takes for it.
pub(in crate::client) fn same_path(a: &str, b: &str) -> bool {
    folder_key(a) == folder_key(b)
}

/// Where a session goes: an opened project (its index), or the folder that would be opened for it.
#[derive(Debug, Clone, PartialEq)]
enum Place {
    Open(usize),
    New(OpenedProject),
}

/// The opened project a session belongs to, or the folder that would be opened for it when none fits. A session in git
/// belongs to its repository's main checkout, so every worktree of a repository is one project. Outside git it belongs
/// to the deepest opened folder around its own, else its own folder.
fn place_of(session: &Placed, opened: &[OpenedProject]) -> Place {
    let own = OpenedProject {
        machine: session.machine.clone(),
        folder: session.repo_root.clone().unwrap_or_else(|| session.cwd.clone()),
    };
    if session.repo_root.is_some() {
        return opened.iter().position(|p| same_project(p, &own)).map_or(Place::New(own), Place::Open);
    }
    let folder = folder_key(&session.cwd);
    let mut deepest: Option<(usize, usize)> = None;
    for (at, project) in opened.iter().enumerate() {
        let key = folder_key(&project.folder);
        if !same_machine(project.machine.as_deref(), session.machine.as_deref()) || !contains(&key, &folder) {
            continue;
        }
        if deepest.is_none_or(|(_, len)| key.len() > len) {
            deepest = Some((at, key.len()));
        }
    }
    deepest.map_or(Place::New(own), |(at, _)| Place::Open(at))
}

fn place_project<'a>(place: &'a Place, opened: &'a [OpenedProject]) -> &'a OpenedProject {
    match place {
        Place::Open(at) => &opened[*at],
        Place::New(project) => project,
    }
}

/// `opened` with `project` in it, and the index of the entry that stands for it: the one already there when the folder
/// is open in any spelling.
pub(in crate::client) fn open_project(opened: &mut Vec<OpenedProject>, project: OpenedProject) -> usize {
    match opened.iter().position(|p| same_project(p, &project)) {
        Some(at) => at,
        None => {
            opened.push(project);
            opened.len() - 1
        }
    }
}

/// What another machine's service reads as its home folder: where a session there starts with no project.
pub(in crate::client) const REMOTE_HOME: &str = "~";

/// Where each machine's sessions start with no project: this computer's start folder ("" while it is not known), and
/// each other machine's home folder by its name in lower case, as far as it is known.
#[derive(Debug, Clone, Default, PartialEq)]
pub(in crate::client) struct LooseFolders {
    pub local: String,
    pub homes: Vec<(String, String)>,
}

/// Where sessions of `machine` start with no project: this computer's start folder, another machine's home once it is
/// known, else `REMOTE_HOME`, which no session's folder reads as.
pub(in crate::client) fn loose_folder_of<'a>(folders: &'a LooseFolders, machine: Option<&str>) -> &'a str {
    match machine {
        None => &folders.local,
        Some(name) => folders
            .homes
            .iter()
            .find(|(m, _)| m.eq_ignore_ascii_case(name))
            .map_or(REMOTE_HOME, |(_, home)| home.as_str()),
    }
}

/// Whether a session that fits no opened project has no project: it is in its machine's loose folder, judged by where
/// it is now, so a terminal that changes into another folder moves under that project.
fn is_loose(session: &Placed, place: &OpenedProject, loose_folder: &str) -> bool {
    !loose_folder.is_empty() && (same_path(&place.folder, loose_folder) || same_path(&session.cwd, loose_folder))
}

fn in_creation_order(sessions: &[Placed]) -> Vec<&Placed> {
    let mut ordered: Vec<&Placed> = sessions.iter().collect();
    ordered.sort_by_key(|s| (s.created, s.id));
    ordered
}

fn machine_key(machine: Option<&str>) -> Option<String> {
    machine.map(str::to_lowercase)
}

/// Every session under exactly one project of its machine, adding a project for a session that fits none. Sessions are
/// placed in creation order, so the first session in a new folder decides what is opened for it; each project's
/// sessions are in creation order too. A project with no session stays listed. A session with no project (`is_loose`)
/// is listed in its machine's one `loose` group, after that machine's projects, only while it has sessions.
pub(in crate::client) fn group_by_project(sessions: &[Placed], saved: &[OpenedProject], folders: &LooseFolders) -> ProjectGrouping {
    let mut opened = saved.to_vec();
    let mut placed: Vec<Vec<ClientSession>> = vec![Vec::new(); opened.len()];
    let mut loose: Vec<(Option<String>, Option<String>, Vec<ClientSession>)> = Vec::new();
    for session in in_creation_order(sessions) {
        let place = place_of(session, &opened);
        let at = match place {
            Place::Open(at) => at,
            Place::New(project) => {
                if is_loose(session, &project, loose_folder_of(folders, session.machine.as_deref())) {
                    let key = machine_key(session.machine.as_deref());
                    match loose.iter_mut().find(|(k, ..)| *k == key) {
                        Some((.., members)) => members.push(session.id),
                        None => loose.push((key, session.machine.clone(), vec![session.id])),
                    }
                    continue;
                }
                open_project(&mut opened, project)
            }
        };
        placed.resize(opened.len(), Vec::new());
        placed[at].push(session.id);
    }
    placed.resize(opened.len(), Vec::new());
    let mut machines: Vec<(Option<String>, MachineProjects)> = Vec::new();
    fn machine_of(machines: &mut Vec<(Option<String>, MachineProjects)>, key: Option<String>, name: Option<String>) -> usize {
        match machines.iter().position(|(k, _)| *k == key) {
            Some(at) => at,
            None => {
                machines.push((key, MachineProjects { machine: name, projects: Vec::new() }));
                machines.len() - 1
            }
        }
    }
    for (project, sessions) in opened.iter().zip(placed) {
        let at = machine_of(&mut machines, machine_key(project.machine.as_deref()), project.machine.clone());
        machines[at].1.projects.push(ProjectSessions { project: project.clone(), sessions, loose: false });
    }
    for (key, name, sessions) in loose {
        let folder = loose_folder_of(folders, name.as_deref()).to_string();
        let at = machine_of(&mut machines, key, name.clone());
        machines[at].1.projects.push(ProjectSessions { project: OpenedProject { machine: name, folder }, sessions, loose: true });
    }
    let mut machines: Vec<MachineProjects> = machines.into_iter().map(|(_, m)| m).collect();
    // This computer first, then the other machines by name.
    machines.sort_by_key(|m| (m.machine.is_some(), m.machine.as_deref().map(str::to_lowercase)));
    ProjectGrouping { machines, opened }
}

/// The sessions of `sessions` that belong to `project`, by the rule `group_by_project` places them with.
pub(in crate::client) fn sessions_placed_in<'a>(project: &OpenedProject, sessions: &'a [Placed], opened: &[OpenedProject]) -> Vec<&'a Placed> {
    sessions
        .iter()
        .filter(|s| same_project(place_project(&place_of(s, opened), opened), project))
        .collect()
}

/// `opened` without `project`. Refused while a session that has not ended is in it: closing the project must not hide a
/// running session, and the session would open it again. A project that is not open closes as a no-op.
pub(in crate::client) fn close_project(
    opened: &[OpenedProject],
    project: &OpenedProject,
    sessions: &[Placed],
) -> Result<Vec<OpenedProject>, SessionsRunning> {
    let mut running: Vec<&Placed> = sessions_placed_in(project, sessions, opened).into_iter().filter(|s| !s.ended).collect();
    if !running.is_empty() {
        running.sort_by_key(|s| (s.created, s.id));
        return Err(SessionsRunning(running.into_iter().map(|s| s.id).collect()));
    }
    Ok(opened.iter().filter(|p| !same_project(p, project)).cloned().collect())
}

/// The projects to keep in the saved list: every one already saved, and one a session opened only while a session in it
/// is in git. Any other folder a terminal passes through is listed while one is in it, and not kept.
pub(in crate::client) fn kept_projects(grouping: &ProjectGrouping, saved: &[OpenedProject], sessions: &[Placed]) -> Vec<OpenedProject> {
    grouping
        .opened
        .iter()
        .filter(|project| {
            saved.iter().any(|s| same_project(s, project))
                || sessions_placed_in(project, sessions, &grouping.opened).iter().any(|s| s.repo_root.is_some())
        })
        .cloned()
        .collect()
}

// ---- the saved list ------------------------------------------------------------------------------------------------

/// The version of the file this build writes. A file of a newer version is set aside, not misread.
const OPENED_VERSION: u32 = 1;

/// The file as it is written: `{"version": 1, "projects": [{"machine": null, "folder": "..."}]}`.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct OpenedFile {
    version: u32,
    projects: Vec<OpenedProject>,
}

/// Where the TUI keeps its opened projects: one file per server, as its other saved state is.
pub(in crate::client) fn opened_path(data_dir: &Path, socket: Option<&str>) -> PathBuf {
    let app = env!("APP_COMMAND");
    let name = match socket {
        Some(l) if l != "default" => format!("{app}-projects-{l}.json"),
        _ => format!("{app}-projects.json"),
    };
    data_dir.join(name)
}

/// The saved projects. A file that does not parse, or is of a newer version, is kept as `<file>.bak` and the list starts
/// empty: a bad file never stops the app, and nothing in it is lost.
pub(in crate::client) fn read_opened(path: &Path) -> Vec<OpenedProject> {
    let file: OpenedFile = crate::config::read_state(path);
    if file.version > OPENED_VERSION {
        let bak = path.with_extension("json.bak");
        tracing::warn!("{} is from a newer version ({}); kept it as {}", path.display(), file.version, bak.display());
        if let Err(e) = std::fs::copy(path, &bak) {
            tracing::warn!("couldn't keep {}: {e}", bak.display());
        }
        return Vec::new();
    }
    file.projects
}

/// Write the list beside the old one and swap it in, so a crash never leaves half a file.
pub(in crate::client) fn write_opened(path: &Path, projects: &[OpenedProject]) -> std::io::Result<()> {
    let file = OpenedFile { version: OPENED_VERSION, projects: projects.to_vec() };
    let text = serde_json::to_string_pretty(&file).map_err(std::io::Error::other)?;
    crate::config::write_atomic(path, text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::client::ids::MachineId;
    use crate::protocol::SessionKey;

    const HOME: &str = "/home/me";

    /// A session made `n`th, as the daemon lists a pane: `root` is the main checkout.
    fn on(machine: Option<&str>, n: u32, cwd: &str, root: Option<&str>) -> Placed {
        let id = MachineId(u16::from(machine.is_some()));
        Placed {
            id: ClientSession::on(id, SessionKey::Pane(n)),
            machine: machine.map(str::to_string),
            cwd: cwd.into(),
            repo_root: root.map(str::to_string),
            created: u64::from(n),
            ended: false,
        }
    }
    fn s(n: u32, cwd: &str, root: Option<&str>) -> Placed {
        on(None, n, cwd, root)
    }
    fn here(folder: &str) -> OpenedProject {
        OpenedProject::here(folder)
    }
    fn there(machine: &str, folder: &str) -> OpenedProject {
        OpenedProject { machine: Some(machine.into()), folder: folder.into() }
    }
    fn local(folder: &str) -> LooseFolders {
        LooseFolders { local: folder.into(), homes: Vec::new() }
    }
    fn pane(s: ClientSession) -> String {
        match s.key {
            SessionKey::Pane(n) if s.machine == MachineId::LOCAL => format!("t{n}"),
            SessionKey::Pane(n) => format!("box/t{n}"),
            SessionKey::Conversation(c) => format!("c{}", c.0),
        }
    }
    /// A machine and its projects as `(folder, session ids)`.
    type Shape = (String, Vec<(String, Vec<String>)>);

    /// Each machine's projects as `folder: session ids`, to read a grouping at a glance.
    fn shape(g: &ProjectGrouping) -> Vec<Shape> {
        g.machines
            .iter()
            .map(|m| {
                let projects = m.projects.iter().map(|p| (p.project.folder.clone(), p.sessions.iter().copied().map(pane).collect())).collect();
                (m.machine.clone().unwrap_or_else(|| "here".into()), projects)
            })
            .collect()
    }
    fn strs(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| (*s).to_string()).collect()
    }

    #[test]
    fn puts_every_session_of_every_machine_under_exactly_one_project_of_its_own_machine() {
        let sessions = [
            s(1, "/code/shop", Some("/code/shop")),
            s(2, "/code/shop/api", Some("/code/shop")),
            s(3, "/notes", None),
            on(Some("box"), 1, "/code/shop", Some("/code/shop")),
        ];
        let g = group_by_project(&sessions, &[here("/code/shop"), here("/notes")], &LooseFolders::default());
        assert_eq!(
            shape(&g),
            vec![
                ("here".into(), vec![("/code/shop".into(), strs(&["t1", "t2"])), ("/notes".into(), strs(&["t3"]))]),
                ("box".into(), vec![("/code/shop".into(), strs(&["box/t1"]))]),
            ]
        );
        let placed: usize = g.machines.iter().flat_map(|m| &m.projects).map(|p| p.sessions.len()).sum();
        assert_eq!(placed, sessions.len(), "no session is lost or listed twice");
    }

    #[test]
    fn opens_the_repository_root_for_a_git_session_and_the_folder_for_any_other_when_no_project_fits() {
        let g = group_by_project(&[s(1, "/code/shop/api/src", Some("/code/shop")), s(2, "/tmp/scratch", None)], &[], &LooseFolders::default());
        assert_eq!(g.opened, [here("/code/shop"), here("/tmp/scratch")]);
    }

    #[test]
    fn hands_back_the_same_list_when_every_session_already_has_a_project() {
        let saved = [here("/code/shop")];
        assert_eq!(group_by_project(&[s(1, "/code/shop", Some("/code/shop"))], &saved, &LooseFolders::default()).opened, saved);
    }

    #[test]
    fn puts_a_session_in_a_linked_worktree_under_its_main_repository() {
        let sessions = [s(1, "/code/shop", Some("/code/shop")), s(2, "/home/me/.maiker/worktrees/shop/red-kite/web", Some("/code/shop"))];
        let g = group_by_project(&sessions, &[], &LooseFolders::default());
        assert_eq!(g.opened, [here("/code/shop")]);
        assert_eq!(shape(&g), vec![("here".into(), vec![("/code/shop".into(), strs(&["t1", "t2"]))])]);
    }

    #[test]
    fn puts_a_session_in_a_subfolder_under_the_deepest_opened_project_around_it() {
        let sessions = [s(1, "/home/me/notes/2026/nov", None), s(2, "/home/me/notes/old", None), s(3, "/home/me/notes-archive", None)];
        let g = group_by_project(&sessions, &[here("/home/me/notes"), here("/home/me/notes/2026")], &LooseFolders::default());
        assert_eq!(
            shape(&g),
            vec![(
                "here".into(),
                vec![
                    ("/home/me/notes".into(), strs(&["t2"])),
                    ("/home/me/notes/2026".into(), strs(&["t1"])),
                    ("/home/me/notes-archive".into(), strs(&["t3"]))
                ]
            )]
        );
    }

    #[test]
    fn compares_macos_folders_whatever_their_case_and_linux_folders_with_it() {
        assert!(same_project(&here("/Users/cody/Dev/app"), &here("/Users/cody/dev/App/")));
        assert!(same_project(&here("/Volumes/Work/app"), &here("/Volumes/work/app")));
        assert!(!same_project(&here("/home/cody/Dev/app"), &here("/home/cody/dev/app")));
    }

    #[test]
    fn compares_windows_folders_by_drive_and_folder_whatever_their_case_and_slashes() {
        let sessions = [s(1, "C:\\Users\\me\\Notes\\week", None), s(2, "C:\\dev\\shop\\api", Some("C:/dev/shop")), s(3, "D:\\notes", None)];
        let g = group_by_project(&sessions, &[here("c:/users/ME/notes/"), here("C:\\Dev\\Shop")], &LooseFolders::default());
        assert_eq!(g.opened, [here("c:/users/ME/notes/"), here("C:\\Dev\\Shop"), here("D:\\notes")]);
        assert_eq!(
            shape(&g),
            vec![(
                "here".into(),
                vec![("c:/users/ME/notes/".into(), strs(&["t1"])), ("C:\\Dev\\Shop".into(), strs(&["t2"])), ("D:\\notes".into(), strs(&["t3"]))]
            )]
        );
    }

    #[test]
    fn keeps_the_same_folder_on_two_machines_as_two_projects() {
        let sessions = [s(1, "/srv/api", None), on(Some("Build"), 1, "/srv/api", None)];
        let g = group_by_project(&sessions, &[there("build", "/srv/api")], &LooseFolders::default());
        assert_eq!(g.opened, [there("build", "/srv/api"), here("/srv/api")]);
        assert_eq!(
            shape(&g),
            vec![("here".into(), vec![("/srv/api".into(), strs(&["t1"]))]), ("build".into(), vec![("/srv/api".into(), strs(&["box/t1"]))])]
        );
    }

    #[test]
    fn keeps_a_project_with_no_sessions_listed() {
        let g = group_by_project(&[], &[here("/code/shop")], &LooseFolders::default());
        assert_eq!(shape(&g), vec![("here".into(), vec![("/code/shop".into(), Vec::new())])]);
    }

    #[test]
    fn lets_the_first_session_in_a_new_folder_decide_what_is_opened_whatever_order_the_list_is_in() {
        let g = group_by_project(&[s(2, "/home/me/notes/nov", None), s(1, "/home/me/notes", None)], &[], &LooseFolders::default());
        assert_eq!(shape(&g), vec![("here".into(), vec![("/home/me/notes".into(), strs(&["t1", "t2"]))])]);
    }

    #[test]
    fn sessions_in_the_start_folder_are_one_no_project_group_after_this_computers_projects_and_open_none() {
        let sessions = [s(1, HOME, None), s(2, "/code/shop", Some("/code/shop")), s(3, HOME, None)];
        let g = group_by_project(&sessions, &[here("/code/shop")], &local(HOME));
        assert_eq!(g.opened, [here("/code/shop")]);
        let first: Vec<_> = g.machines[0].projects.iter().map(|p| (p.project.folder.clone(), p.sessions.iter().copied().map(pane).collect::<Vec<_>>(), p.loose)).collect();
        assert_eq!(first, vec![("/code/shop".into(), strs(&["t2"]), false), (HOME.into(), strs(&["t1", "t3"]), true)]);
    }

    #[test]
    fn a_git_start_folders_worktrees_and_a_windows_start_folder_in_any_spelling_count_as_no_project() {
        let loose = |g: &ProjectGrouping| -> Vec<String> {
            g.machines.iter().flat_map(|m| &m.projects).filter(|p| p.loose).flat_map(|p| p.sessions.iter().copied().map(pane)).collect()
        };
        let tree = group_by_project(&[s(1, "/home/me/.maiker/worktrees/me/fix", Some(HOME))], &[], &local(HOME));
        assert_eq!(loose(&tree), ["t1"]);
        let windows = group_by_project(&[s(2, "c:/users/me", None)], &[], &local("C:\\Users\\me"));
        assert_eq!(loose(&windows), ["t2"]);
    }

    #[test]
    fn sessions_in_the_start_folder_stay_in_an_opened_project_that_holds_them_and_no_group_is_left_empty() {
        let g = group_by_project(&[s(1, HOME, None)], &[here(HOME)], &local(HOME));
        assert_eq!(shape(&g), vec![("here".into(), vec![(HOME.into(), strs(&["t1"]))])]);
        assert!(group_by_project(&[], &[], &local(HOME)).machines.is_empty());
    }

    #[test]
    fn another_machines_home_is_a_project_there_while_it_is_not_known_and_no_project_once_it_is() {
        let g = group_by_project(&[on(Some("box"), 1, HOME, None)], &[], &local(HOME));
        assert!(g.machines.iter().flat_map(|m| &m.projects).all(|p| !p.loose));
        assert_eq!(g.opened, [there("box", HOME)]);

        let sessions = [on(Some("Box"), 1, "/home/dev", None), on(Some("Box"), 2, "/srv/api", Some("/srv/api")), s(3, HOME, None)];
        let folders = LooseFolders { local: HOME.into(), homes: vec![("box".into(), "/home/dev".into())] };
        let g = group_by_project(&sessions, &[], &folders);
        assert_eq!(g.opened, [there("Box", "/srv/api")]);
        let seen: Vec<_> = g
            .machines
            .iter()
            .map(|m| (m.machine.clone(), m.projects.iter().map(|p| (p.project.folder.clone(), p.loose)).collect::<Vec<_>>()))
            .collect();
        assert_eq!(
            seen,
            vec![(None, vec![(HOME.into(), true)]), (Some("Box".into()), vec![("/srv/api".into(), false), ("/home/dev".into(), true)])]
        );
    }

    #[test]
    fn a_session_in_the_start_folder_opens_a_project_as_before_while_the_start_folder_is_not_known() {
        assert_eq!(group_by_project(&[s(1, HOME, None)], &[], &LooseFolders::default()).opened, [here(HOME)]);
    }

    #[test]
    fn opening_adds_a_folder_not_open_yet_and_finds_one_open_in_any_spelling() {
        let mut opened = vec![here("/a")];
        assert_eq!(open_project(&mut opened, here("/b")), 1);
        assert_eq!(opened, [here("/a"), here("/b")]);
        let mut opened = vec![here("C:\\dev\\shop")];
        assert_eq!(open_project(&mut opened, here("c:/DEV/shop/")), 0);
        assert_eq!(opened, [here("C:\\dev\\shop")], "not added twice");
        assert!(!same_project(&here("/code/Shop"), &here("/code/shop")));
    }

    #[test]
    fn closing_is_refused_while_a_session_that_has_not_ended_is_in_it_naming_those_sessions() {
        let sessions = [s(1, "/code/shop", Some("/code/shop")), s(2, "/notes", None)];
        let refused = close_project(&[here("/code/shop"), here("/notes")], &here("/code/shop"), &sessions);
        assert_eq!(refused, Err(SessionsRunning(vec![sessions[0].id])));
    }

    #[test]
    fn closing_removes_a_project_whose_sessions_have_all_ended_or_that_has_none() {
        let mut ended = s(1, "/code/shop", Some("/code/shop"));
        ended.ended = true;
        assert_eq!(close_project(&[here("/code/shop"), here("/notes")], &here("/code/shop"), &[ended]), Ok(vec![here("/notes")]));
        assert_eq!(close_project(&[here("/notes")], &here("/notes"), &[]), Ok(Vec::new()));
        assert_eq!(close_project(&[here("/notes")], &here("/other"), &[]), Ok(vec![here("/notes")]), "one not open is a no-op");
    }

    #[test]
    fn only_a_git_project_a_session_opened_is_kept_once_its_sessions_end() {
        let sessions = [s(1, "/code/shop", Some("/code/shop")), s(2, "/tmp/scratch", None)];
        let saved = [here("/notes")];
        let g = group_by_project(&sessions, &saved, &LooseFolders::default());
        assert_eq!(kept_projects(&g, &saved, &sessions), [here("/notes"), here("/code/shop")]);
    }

    #[test]
    fn the_saved_list_is_written_whole_and_read_back_and_a_bad_or_newer_file_is_set_aside() {
        let folder = maitty_test_support::TempFolder::new("opened-projects");
        let path = opened_path(folder.path(), None);
        assert!(read_opened(&path).is_empty(), "no file is an empty list");
        let list = [here("/code/shop"), there("box", "/srv/api")];
        write_opened(&path, &list).unwrap();
        assert_eq!(read_opened(&path), list);

        std::fs::write(&path, "{ not json").unwrap();
        assert!(read_opened(&path).is_empty());
        assert_eq!(std::fs::read_to_string(path.with_extension("json.bak")).unwrap(), "{ not json", "kept, not lost");

        std::fs::write(&path, r#"{"version": 99, "projects": [{"machine": null, "folder": "/x"}]}"#).unwrap();
        assert!(read_opened(&path).is_empty(), "a newer file is not misread");
        assert!(std::fs::read_to_string(path.with_extension("json.bak")).unwrap().contains("99"));

        std::fs::write(&path, r#"{"version": 1, "projects": [{"folder": "/y"}], "later": true}"#).unwrap();
        assert_eq!(read_opened(&path), [here("/y")], "missing fields default and unknown ones are ignored");
    }
}
