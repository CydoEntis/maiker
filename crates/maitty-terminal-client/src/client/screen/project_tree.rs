//! The order the project sidebar lists everything in, its machine headings, what its filter offers, and which sessions
//! are rows at all. The rules are the desktop app's (`model/sidebarTree.ts`, `model/sidebarSessions.ts`), ported with
//! their tests; the drawing is `side_projects.rs`. A row's place never depends on its state, so nothing moves when an
//! agent starts or stops working.

use super::opened_projects::{MachineProjects, OpenedProject, ProjectSessions, same_project};
use crate::client::ids::{ClientSession, MachineId};
use std::collections::{HashMap, HashSet};

/// What the group of sessions with no project is called, as the desktop app calls it.
pub(in crate::client) const NO_PROJECT: &str = "No project";
/// What a machine key calls this computer: a configured machine's name never holds a space.
const THIS_COMPUTER_KEY: &str = "this computer";
/// Machine headings only once there are this many machines: with one, a heading says nothing.
const MACHINES_NEEDING_HEADINGS: usize = 2;

/// A machine as the sidebar heads it, in the order the headings go (this computer first).
#[derive(Debug, Clone, PartialEq)]
pub(in crate::client) struct MachineHead {
    pub id: MachineId,
    /// Its configured name; `None` for this computer.
    pub name: Option<String>,
    /// What the heading says.
    pub label: String,
    pub down: bool,
}

/// A machine as the filter and the fold keys name it: its real name whatever its case.
pub(in crate::client) fn machine_key(name: Option<&str>) -> String {
    name.map_or_else(|| THIS_COMPUTER_KEY.to_string(), str::to_lowercase)
}

/// What a project heading says: the name you gave it, else its folder's last part; No project for the loose group.
pub(in crate::client) fn project_name(entry: &ProjectSessions, renamed: impl Fn(&OpenedProject) -> Option<String>) -> String {
    if entry.loose {
        return NO_PROJECT.to_string();
    }
    renamed(&entry.project).unwrap_or_else(|| base_name(&entry.project.folder))
}

/// A folder's last part, on any machine's spelling (`C:\dev\notes` is `notes`).
pub(in crate::client) fn base_name(folder: &str) -> String {
    folder
        .split(['/', '\\'])
        .rfind(|part| !part.is_empty())
        .map_or_else(|| folder.to_string(), str::to_string)
}

/// The key a project heading's fold is kept under: its machine and its folder, never the machine's number.
pub(in crate::client) fn project_fold_key(project: &OpenedProject) -> String {
    format!("p:{}:{}", machine_key(project.machine.as_deref()), project.folder)
}

/// What narrows the sidebar: one project by its heading's name, one machine by its `machine_key`; `None` is all.
#[derive(Debug, Clone, Default, PartialEq)]
pub(in crate::client) struct SidebarFilter {
    pub project: Option<String>,
    pub machine: Option<String>,
}

impl SidebarFilter {
    pub fn is_on(&self) -> bool {
        self.project.is_some() || self.machine.is_some()
    }
}

/// How the projects are ordered: the one opened last first, by name, or by machine (this computer first).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::client) enum ProjectSort {
    Recent,
    Name,
    Machine,
}

impl ProjectSort {
    /// Saved as `""`, `name` or `machine`; anything else reads as the default.
    pub fn of(saved: &str) -> ProjectSort {
        match saved {
            "name" => ProjectSort::Name,
            "machine" => ProjectSort::Machine,
            _ => ProjectSort::Recent,
        }
    }

    pub fn saved(self) -> &'static str {
        match self {
            ProjectSort::Recent => "",
            ProjectSort::Name => "name",
            ProjectSort::Machine => "machine",
        }
    }
}

/// Whether the filter leaves a project of this name on this machine in the list.
pub(in crate::client) fn passes_filter(filter: &SidebarFilter, head: &MachineHead, name: &str) -> bool {
    filter.machine.as_ref().is_none_or(|m| *m == machine_key(head.name.as_deref())) && filter.project.as_ref().is_none_or(|p| p == name)
}

/// A project of a machine with its heading's name.
#[derive(Debug, Clone, PartialEq)]
pub(in crate::client) struct ListedProject<'a> {
    pub head: usize,
    pub entry: &'a ProjectSessions,
    pub name: String,
}

/// Every project of every listed machine, this computer's first, each machine's in the order they were opened.
pub(in crate::client) fn listed_projects<'a>(
    heads: &[MachineHead],
    machines: &'a [MachineProjects],
    renamed: &impl Fn(&OpenedProject) -> Option<String>,
) -> Vec<ListedProject<'a>> {
    heads
        .iter()
        .enumerate()
        .flat_map(|(at, head)| {
            let key = machine_key(head.name.as_deref());
            machines
                .iter()
                .find(|m| machine_key(m.machine.as_deref()) == key)
                .into_iter()
                .flat_map(|m| &m.projects)
                .map(move |entry| ListedProject { head: at, entry, name: project_name(entry, renamed) })
        })
        .collect()
}

/// A project as the sidebar lists it, with all its sessions in creation order.
#[derive(Debug, Clone, PartialEq)]
pub(in crate::client) struct ProjectGroup {
    /// Its fold key (`project_fold_key`): the machine's name and the folder, which is what makes a project.
    pub key: String,
    pub name: String,
    pub project: OpenedProject,
    /// Its machine, an index into the heads.
    pub head: usize,
    pub sessions: Vec<ClientSession>,
    /// The No project group: listed last, with no menu to close it.
    pub loose: bool,
}

/// The order the sidebar lists projects in. A project is a folder on a machine, so the same folder on two machines is
/// two projects. A project stays where `sort` puts it whatever its sessions do: `Recent` is the one opened last first
/// (`opened` is every opened project in the order it was opened), `Name` is A to Z, and `Machine` is this computer's
/// first, then each machine's by name. The No project group is last in each.
pub(in crate::client) fn sidebar_order(
    heads: &[MachineHead],
    machines: &[MachineProjects],
    filter: &SidebarFilter,
    sort: ProjectSort,
    opened: &[OpenedProject],
    renamed: &impl Fn(&OpenedProject) -> Option<String>,
) -> Vec<ProjectGroup> {
    let mut placed: Vec<(ProjectGroup, usize)> = listed_projects(heads, machines, renamed)
        .into_iter()
        .filter(|p| passes_filter(filter, &heads[p.head], &p.name))
        .enumerate()
        .map(|(at, p)| {
            let opened_at = opened.iter().position(|o| same_project(o, &p.entry.project)).unwrap_or(at);
            let group = ProjectGroup {
                key: project_fold_key(&p.entry.project),
                name: p.name,
                project: p.entry.project.clone(),
                head: p.head,
                sessions: p.entry.sessions.clone(),
                loose: p.entry.loose,
            };
            (group, opened_at)
        })
        .collect();
    let by_name = |a: &ProjectGroup, b: &ProjectGroup| a.name.to_lowercase().cmp(&b.name.to_lowercase());
    // No project is not a project anybody opened, so it sits after all of them whatever the sort.
    placed.sort_by(|(a, a_at), (b, b_at)| {
        a.loose.cmp(&b.loose).then_with(|| match sort {
            ProjectSort::Name => by_name(a, b).then(a.head.cmp(&b.head)),
            ProjectSort::Machine => a.head.cmp(&b.head).then_with(|| by_name(a, b)),
            ProjectSort::Recent => b_at.cmp(a_at),
        })
    });
    placed.into_iter().map(|(group, _)| group).collect()
}

/// A machine's heading with its projects, by index into `sidebar_order`'s list.
#[derive(Debug, Clone, PartialEq)]
pub(in crate::client) struct MachineSection {
    pub head: usize,
    pub projects: Vec<usize>,
}

/// The sidebar's projects under a heading per machine, in the heads' own order, each keeping the order `sidebar_order`
/// gave it. `None` with one machine, which needs no heading.
pub(in crate::client) fn machine_sections(heads: &[MachineHead], projects: &[ProjectGroup]) -> Option<Vec<MachineSection>> {
    if heads.len() < MACHINES_NEEDING_HEADINGS {
        return None;
    }
    Some(
        (0..heads.len())
            .map(|head| MachineSection { head, projects: (0..projects.len()).filter(|at| projects[*at].head == head).collect() })
            .collect(),
    )
}

#[derive(Debug, Clone, PartialEq)]
pub(in crate::client) struct ProjectChoice {
    pub name: String,
    pub count: usize,
    pub loose: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub(in crate::client) struct MachineChoice {
    pub key: String,
    pub label: String,
    pub remote: bool,
    pub down: bool,
    pub count: usize,
}

/// What the filter offers: every project by its heading's name (one name on two machines is one choice, and the
/// machine choice tells them apart), and every listed machine, each with how many sessions it has.
pub(in crate::client) fn filter_choices(
    heads: &[MachineHead],
    machines: &[MachineProjects],
    renamed: &impl Fn(&OpenedProject) -> Option<String>,
) -> (Vec<ProjectChoice>, Vec<MachineChoice>) {
    let listed = listed_projects(heads, machines, renamed);
    let mut projects: Vec<ProjectChoice> = Vec::new();
    for p in &listed {
        match projects.iter_mut().find(|c| c.name == p.name) {
            Some(choice) => {
                choice.count += p.entry.sessions.len();
                choice.loose |= p.entry.loose;
            }
            None => projects.push(ProjectChoice { name: p.name.clone(), count: p.entry.sessions.len(), loose: p.entry.loose }),
        }
    }
    let machines = heads
        .iter()
        .enumerate()
        .map(|(at, head)| MachineChoice {
            key: machine_key(head.name.as_deref()),
            label: head.label.clone(),
            remote: head.name.is_some(),
            down: head.down,
            count: listed.iter().filter(|p| p.head == at).map(|p| p.entry.sessions.len()).sum(),
        })
        .collect();
    (projects, machines)
}

/// The sessions the sidebar lists, in `ordered`'s order. A shell another session owns (a split of its tab) is that
/// session's, not a row of its own, but only while the owner is a row itself: a stale record can make two shells own each
/// other, or hang a shell from an owner that is not listed, and hidden then a live shell would be on screen with no row,
/// and closing its project would never reach it. An owner that is owned in turn is not taken as a row here, so a cycle
/// lists every shell in it.
pub(in crate::client) fn listed_in_sidebar(ordered: &[ClientSession], owned: &HashMap<ClientSession, Vec<ClientSession>>) -> Vec<ClientSession> {
    let listed: HashSet<ClientSession> = ordered.iter().copied().collect();
    let mut owners_of: HashMap<ClientSession, Vec<ClientSession>> = HashMap::new();
    for (owner, shells) in owned {
        for shell in shells {
            owners_of.entry(*shell).or_default().push(*owner);
        }
    }
    let is_row = |id: &ClientSession| listed.contains(id) && !owners_of.contains_key(id);
    ordered
        .iter()
        .copied()
        .filter(|session| !owners_of.get(session).is_some_and(|owners| owners.iter().any(is_row)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::super::opened_projects::{LooseFolders, Placed, group_by_project};
    use super::*;
    use crate::protocol::SessionKey;

    const DEVBOX: MachineId = MachineId(4);
    const START: &str = "/home/me";

    fn heads() -> Vec<MachineHead> {
        vec![
            MachineHead { id: MachineId::LOCAL, name: None, label: "This computer".into(), down: false },
            MachineHead { id: DEVBOX, name: Some("devbox".into()), label: "devbox".into(), down: false },
        ]
    }
    fn id(machine: MachineId, n: u32) -> ClientSession {
        ClientSession::on(machine, SessionKey::Pane(n))
    }
    fn session(n: u32, folder: &str) -> Placed {
        Placed { id: id(MachineId::LOCAL, n), machine: None, cwd: folder.into(), repo_root: None, created: u64::from(n), ended: false }
    }
    fn remote(n: u32, folder: &str) -> Placed {
        Placed { id: id(DEVBOX, n), machine: Some("devbox".into()), ..session(n, folder) }
    }
    fn folder(name: &str) -> OpenedProject {
        OpenedProject::here(format!("/home/me/{name}"))
    }
    fn no_names(_: &OpenedProject) -> Option<String> {
        None
    }
    fn order(sessions: &[Placed], saved: &[OpenedProject], filter: &SidebarFilter, sort: ProjectSort) -> Vec<ProjectGroup> {
        order_in(sessions, saved, filter, sort, &LooseFolders::default())
    }
    fn order_in(sessions: &[Placed], saved: &[OpenedProject], filter: &SidebarFilter, sort: ProjectSort, loose: &LooseFolders) -> Vec<ProjectGroup> {
        let g = group_by_project(sessions, saved, loose);
        sidebar_order(&heads(), &g.machines, filter, sort, &g.opened, &no_names)
    }
    fn names(groups: &[ProjectGroup]) -> Vec<&str> {
        groups.iter().map(|g| g.name.as_str()).collect()
    }
    fn all() -> SidebarFilter {
        SidebarFilter::default()
    }

    #[test]
    fn lists_the_project_opened_last_first_whatever_its_sessions_are_doing() {
        let groups = order(&[session(1, "/home/me/a"), session(2, "/home/me/c")], &[folder("a"), folder("b"), folder("c")], &all(), ProjectSort::Recent);
        assert_eq!(names(&groups), ["c", "b", "a"]);
    }

    #[test]
    fn lists_by_name_from_a_to_z_or_by_machine_with_this_computer_first() {
        let sessions = [remote(1, "/srv/api"), session(2, "/home/me/Zoo"), session(3, "/home/me/beta")];
        assert_eq!(names(&order(&sessions, &[], &all(), ProjectSort::Name)), ["api", "beta", "Zoo"]);
        let by_machine: Vec<_> = order(&sessions, &[], &all(), ProjectSort::Machine).into_iter().map(|g| (g.name, g.head)).collect();
        assert_eq!(by_machine, [("beta".into(), 0), ("Zoo".into(), 0), ("api".into(), 1)]);
    }

    #[test]
    fn keeps_every_session_of_a_project_under_it_in_the_order_they_were_made() {
        let groups = order(&[session(3, "/home/me/shop"), session(1, "/home/me/shop"), session(2, "/home/me/shop")], &[], &all(), ProjectSort::Recent);
        assert_eq!(groups[0].sessions, [id(MachineId::LOCAL, 1), id(MachineId::LOCAL, 2), id(MachineId::LOCAL, 3)]);
    }

    #[test]
    fn treats_one_folder_on_two_machines_as_two_projects() {
        let groups = order(&[session(1, "/srv/api"), remote(2, "/srv/api")], &[], &all(), ProjectSort::Machine);
        assert_eq!(groups.iter().map(|g| (g.name.as_str(), g.head)).collect::<Vec<_>>(), [("api", 0), ("api", 1)]);
        assert_ne!(groups[0].key, groups[1].key);
    }

    #[test]
    fn the_no_project_group_holds_the_start_folders_sessions_after_every_opened_project_whatever_the_sort() {
        let sessions = [session(1, START), session(2, "/home/me/shop"), session(3, START), remote(4, "/srv/api")];
        let loose = LooseFolders { local: START.into(), homes: Vec::new() };
        for sort in [ProjectSort::Recent, ProjectSort::Name, ProjectSort::Machine] {
            let groups = order_in(&sessions, &[folder("shop")], &all(), sort, &loose);
            let last = groups.last().expect("a group");
            assert_eq!((last.name.as_str(), last.loose), (NO_PROJECT, true), "{sort:?}");
            assert_eq!(last.sessions, [id(MachineId::LOCAL, 1), id(MachineId::LOCAL, 3)]);
            assert_eq!(groups.iter().filter(|g| g.loose).count(), 1);
        }
        assert_eq!(names(&order_in(&[session(2, "/home/me/shop")], &[], &all(), ProjectSort::Recent, &loose)), ["shop"], "not listed while empty");
    }

    #[test]
    fn the_filter_narrows_the_list_to_one_project_or_one_machine_by_its_real_name() {
        let sessions = [session(1, "/home/me/shop"), session(2, "/home/me/docs"), remote(3, "/srv/api")];
        let docs = SidebarFilter { project: Some("docs".into()), machine: None };
        assert_eq!(names(&order(&sessions, &[], &docs, ProjectSort::Recent)), ["docs"]);
        let devbox = SidebarFilter { project: None, machine: Some(machine_key(Some("DevBox"))) };
        assert_eq!(names(&order(&sessions, &[], &devbox, ProjectSort::Recent)), ["api"]);
        assert!(!passes_filter(&devbox, &heads()[0], "api"));
    }

    #[test]
    fn the_filter_offers_every_project_and_every_machine_with_its_session_count() {
        let sessions = [session(1, "/home/me/shop"), session(2, "/home/me/docs"), remote(3, "/srv/api"), session(4, START)];
        let g = group_by_project(&sessions, &[OpenedProject { machine: Some("devbox".into()), folder: "/srv/shop".into() }], &LooseFolders { local: START.into(), homes: Vec::new() });
        let (projects, machines) = filter_choices(&heads(), &g.machines, &no_names);
        let counts: Vec<_> = projects.iter().map(|c| (c.name.as_str(), c.count, c.loose)).collect();
        assert_eq!(counts, [("shop", 1, false), ("docs", 1, false), (NO_PROJECT, 1, true), ("api", 1, false)], "shop on two machines is one choice");
        let machines: Vec<_> = machines.iter().map(|c| (c.label.as_str(), c.remote, c.count)).collect();
        assert_eq!(machines, [("This computer", false, 3), ("devbox", true, 1)]);
    }

    #[test]
    fn a_heading_names_a_project_by_the_name_you_gave_it_else_by_its_folder_on_windows_too() {
        let entry = |folder: &str| ProjectSessions { project: OpenedProject::here(folder), sessions: Vec::new(), loose: false };
        assert_eq!(project_name(&entry("C:\\dev\\notes"), no_names), "notes");
        assert_eq!(project_name(&entry("/code/sf/"), no_names), "sf");
        assert_eq!(project_name(&entry("/code/sf"), |_| Some("Storefront".into())), "Storefront");
    }

    #[test]
    fn a_fold_is_keyed_by_machine_name_and_folder_never_by_the_machine_number() {
        let on = |m: &str| OpenedProject { machine: Some(m.into()), folder: "/srv/api".into() };
        assert_eq!(project_fold_key(&on("DevBox")), project_fold_key(&on("devbox")));
        assert_ne!(project_fold_key(&on("devbox")), project_fold_key(&OpenedProject::here("/srv/api")));
    }

    #[test]
    fn machine_headings_come_only_with_two_machines_each_keeping_its_projects_order() {
        let groups = order(&[session(1, "/home/me/a"), remote(2, "/srv/api"), session(3, "/home/me/b")], &[], &all(), ProjectSort::Name);
        assert_eq!(machine_sections(&heads()[..1], &groups), None);
        let sections = machine_sections(&heads(), &groups).expect("headings");
        let named: Vec<Vec<&str>> = sections.iter().map(|s| s.projects.iter().map(|at| groups[*at].name.as_str()).collect()).collect();
        assert_eq!(named, [vec!["a", "b"], vec!["api"]]);
    }

    fn shell(n: u32) -> ClientSession {
        id(MachineId::LOCAL, n)
    }

    #[test]
    fn lists_a_session_and_keeps_its_own_shells_under_it() {
        let owned = HashMap::from([(shell(1), vec![shell(2)])]);
        assert_eq!(listed_in_sidebar(&[shell(1), shell(2)], &owned), [shell(1)]);
    }

    #[test]
    fn lists_both_shells_when_stale_records_make_them_own_each_other() {
        let owned = HashMap::from([(shell(1), vec![shell(2)]), (shell(2), vec![shell(1)])]);
        assert_eq!(listed_in_sidebar(&[shell(1), shell(2)], &owned), [shell(1), shell(2)]);
    }

    #[test]
    fn lists_a_shell_whose_owner_is_not_listed() {
        let owned = HashMap::from([(shell(9), vec![shell(2)])]);
        assert_eq!(listed_in_sidebar(&[shell(2)], &owned), [shell(2)]);
    }
}
