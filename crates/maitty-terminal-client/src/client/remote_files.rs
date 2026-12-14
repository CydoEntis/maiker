//! Files for a pane on another machine (ADR 0014). That machine's daemon lists its folders one at
//! a time (`RepoRequest::Tree`), reads a markdown document with its version
//! (`RepoRequest::FileStamped`) and saves it back (`Command::SaveFile`); nothing here touches that
//! machine's disk, and every answer is vetted (`remote_repo`) before it is read. Other files stay
//! there: their path can still go into the prompt, but they are not read or opened here.

use super::*;
use maitty_machines::remote_repo::{self, READ_ONLY_VERSION};
use maitty_shared::repo::{ChangeKind, RepoReply, RepoRequest};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

/// How long that machine is given to answer before it is taken not to.
const ANSWER_WAIT: Duration = Duration::from_secs(30);
/// The most entries the tree holds, as many as this computer's own tree reads.
const NODES_MAX: usize = 20_000;

/// Tags of these questions, apart from any other feature's.
static NEXT_TAG: AtomicU64 = AtomicU64::new(0x4649_0000_0000);

fn next_tag() -> u64 {
    NEXT_TAG.fetch_add(1, Ordering::Relaxed)
}

/// A question out to the pane's machine, by what its answer is for.
#[derive(Debug, Clone, PartialEq)]
enum Asked {
    /// A folder's entries, by its project path ("" the top).
    Folder(String),
    /// A document's text and version, shown at `path`.
    Document { path: PathBuf, rel: String },
    /// What changed, for the tree's marks.
    Status,
    /// A save of the editor's text at `path`, whose fingerprint is `written`.
    Save { path: PathBuf, text: String, written: u64 },
}

impl Asked {
    /// The request the answer must be the answer to.
    fn request(&self) -> Option<RepoRequest> {
        match self {
            Asked::Folder(rel) => Some(RepoRequest::Tree { path: Some(rel.clone()).filter(|r| !r.is_empty()) }),
            Asked::Document { rel, .. } => Some(RepoRequest::FileStamped { path: rel.clone() }),
            Asked::Status => Some(RepoRequest::Status),
            Asked::Save { .. } => None,
        }
    }
}

/// What Files keeps about another machine's checkout.
#[derive(Debug, Clone, PartialEq)]
pub struct RemoteFiles {
    pub term: ClientTerm,
    /// The machine, as messages name it.
    pub machine: String,
    asked: BTreeMap<u64, (Asked, Instant)>,
    /// Folders listed, and folders that could not be (not asked again while Files is open).
    listed: HashSet<String>,
    failed: HashSet<String>,
    /// Documents read, by where they show: their text and version (`READ_ONLY_VERSION`: not
    /// editable here).
    documents: HashMap<PathBuf, (String, String)>,
    /// The top folder could not be listed (the preview says why).
    pub unlisted: bool,
}

impl RemoteFiles {
    /// Whether the folder at project path `rel` has been listed.
    pub fn listed(&self, rel: &str) -> bool {
        self.listed.contains(rel)
    }

    fn asking(&self, wanted: &Asked) -> bool {
        self.asked.values().any(|(asked, _)| asked == wanted)
    }

    /// Make every question out look asked `ago`.
    #[cfg(test)]
    pub fn age_questions(&mut self, ago: Duration) {
        for (_, at) in self.asked.values_mut() {
            *at = Instant::now() - ago;
        }
    }

    fn saving(&self) -> bool {
        self.asked.values().any(|(asked, _)| matches!(asked, Asked::Save { .. }))
    }
}

/// `root` and `rel` as one path, written with `/` as that machine's paths are.
fn joined(root: &Path, rel: &str) -> PathBuf {
    let root = root.display().to_string();
    PathBuf::from(format!("{}/{rel}", root.trim_end_matches('/')))
}

/// What the preview says of a file that is not a markdown document.
fn stays_there(machine: &str) -> Vec<String> {
    vec![
        format!("Only Markdown documents open from {machine};"),
        "its other files stay there.".into(),
        String::new(),
        "Enter puts its path in your prompt.".into(),
    ]
}

/// A document's text as preview lines, tabs drawn as this computer's preview draws them.
fn preview_lines(text: &str) -> Vec<String> {
    text.lines().map(|l| l.replace('\t', "    ")).collect()
}

/// Put `entries`, the listing of folder `rel`, into the tree in place of what it held there.
fn put_listing(v: &mut views::FilesTree, rel: &str, entries: Vec<crate::conversation::ConversationFileEntry>) {
    let parent = if rel.is_empty() { None } else { Some(rel) };
    let child_of = |n: &views::FileNode| match n.rel.rsplit_once('/') {
        Some((up, _)) => Some(up) == parent,
        None => parent.is_none(),
    };
    v.all.retain(|n| !child_of(n));
    let depth = parent.map_or(0, |p| p.matches('/').count() + 1);
    let room = NODES_MAX.saturating_sub(v.all.len());
    let fresh = entries
        .into_iter()
        .filter(|e| !e.name.is_empty() && e.name != "." && e.name != ".." && !e.name.contains(['/', '\\']))
        .take(room)
        .map(|e| {
            let rel = match parent {
                Some(p) => format!("{p}/{}", e.name),
                None => e.name.clone(),
            };
            views::FileNode { path: joined(&v.root, &rel), rel, label: e.name, depth, is_dir: e.is_directory }
        });
    v.all.extend(fresh);
    v.all.sort_by_key(views::tree_order);
}

/// The tree's marks from what changed there: 'A' for a new file, 'M' for any other change.
fn marks(status: &maitty_shared::repo::RepoStatus) -> HashMap<String, char> {
    status
        .files
        .iter()
        .map(|f| {
            let mark = if matches!(f.kind, ChangeKind::Added | ChangeKind::Untracked) { 'A' } else { 'M' };
            (f.path.clone(), mark)
        })
        .collect()
}

impl App {
    /// Files for a pane on another machine: its daemon lists the top folder first.
    pub(super) fn open_remote_files(&mut self, term: ClientTerm) {
        let Some(info) = self.term_info(term).cloned() else {
            return self.notify("no pane to show the files of".into(), true);
        };
        let machine = match self.machine_name(term.machine) {
            "" => self.machine.name().to_owned(),
            name => name.to_owned(),
        };
        let root = info.top.clone().unwrap_or_else(|| info.cwd.clone());
        let mut v = views::FilesTree::new(root, info.branch.clone());
        v.remote = Some(RemoteFiles {
            term,
            machine,
            asked: BTreeMap::new(),
            listed: HashSet::new(),
            failed: HashSet::new(),
            documents: HashMap::new(),
            unlisted: false,
        });
        self.ask_remote_files(&mut v, Asked::Folder(String::new()));
        self.show_view(View::Files(Box::new(v)));
    }

    /// `f` opens Files for the pane on another machine, closes it, or gives it back the keys.
    pub(super) fn toggle_remote_files(&mut self, term: ClientTerm) {
        let open = matches!(&self.view, Some(View::Files(v)) if v.remote.as_ref().is_some_and(|r| r.term == term));
        if open && !self.view_has_keys() {
            self.view_set_aside = None;
        } else if open {
            self.view = None;
        } else {
            self.open_remote_files(term);
        }
    }

    fn ask_remote_files(&self, v: &mut views::FilesTree, asked: Asked) {
        let Some(remote) = v.remote.as_mut() else { return };
        let tag = next_tag();
        let term = remote.term;
        // A save is sent by `remote_save`, with the version it is made against.
        let Some(request) = asked.request() else { return };
        let msg = ClientMsg::Query(Query::Repo { term: term.term, tag, request });
        remote.asked.insert(tag, (asked, Instant::now()));
        self.send(term.machine, msg);
    }

    /// Called after every event: the folders opened in another machine's tree and the file
    /// chosen there are asked for, and a question it has not answered in time is given up.
    pub(super) fn remote_files_tick(&mut self) {
        let Some(View::Files(mut v)) = self.view.take() else { return };
        if v.remote.is_some() {
            self.follow_remote_files(&mut v);
        }
        self.view = Some(View::Files(v));
    }

    fn follow_remote_files(&mut self, v: &mut views::FilesTree) {
        let Some(remote) = v.remote.as_mut() else { return };
        let late: Vec<u64> = remote
            .asked
            .iter()
            .filter(|(_, (_, at))| at.elapsed() >= ANSWER_WAIT)
            .map(|(tag, _)| *tag)
            .collect();
        if !late.is_empty() {
            let why = format!("{} did not answer: update {APP_COMMAND} there to see its files from here", remote.machine);
            for tag in late {
                Self::remote_files_gave_up(v, tag, &why);
            }
            self.dirty = true;
        }
        let Some(remote) = v.remote.as_ref() else { return };
        let unlisted: Vec<String> = v
            .expanded
            .iter()
            .filter_map(|path| views::rel_of(&v.root, path))
            .filter(|rel| !remote.listed(rel) && !remote.failed.contains(rel) && !remote.asking(&Asked::Folder(rel.clone())))
            .collect();
        for rel in unlisted {
            self.ask_remote_files(v, Asked::Folder(rel));
        }
        let Some(path) = v.preview_wanted.take() else { return };
        let Some(remote) = v.remote.as_ref() else { return };
        let rel = views::rel_of(&v.root, &path).unwrap_or_default();
        if !remote_repo::is_document_path(&rel) {
            let lines = stays_there(&remote.machine);
            v.preview_read(&path, lines);
            return;
        }
        let read_before = remote.documents.get(&path).map(|(text, _)| preview_lines(text));
        let asked = Asked::Document { path: path.clone(), rel };
        let asking = remote.asking(&asked);
        // A document read before shows at once, and is read again so it is current.
        if let Some(lines) = read_before {
            v.preview_read(&path, lines);
        }
        if !asking {
            self.ask_remote_files(v, asked);
        }
        self.dirty = true;
    }

    /// Whether `tag` from `machine` answers a question the open Files asked.
    pub(super) fn remote_files_waits(&self, machine: MachineId, tag: u64) -> bool {
        matches!(&self.view, Some(View::Files(v))
            if v.remote.as_ref().is_some_and(|r| r.term.machine == machine && r.asked.contains_key(&tag)))
    }

    /// The pane's machine answered: vetted first, then into the tree, the preview or the editor.
    pub(super) fn remote_files_arrived(&mut self, tag: u64, reply: RepoReply) {
        let Some(View::Files(mut v)) = self.view.take() else { return };
        let saved = self.remote_files_answer(&mut v, tag, reply);
        self.view = Some(View::Files(v));
        self.dirty = true;
        // Said as a save here is: the editor takes it in, and a toast says how it went.
        if let Some((path, outcome)) = saved {
            self.edit_saved(&path, outcome);
        }
    }

    /// Takes in one answer; a save's comes back for `edit_saved`.
    fn remote_files_answer(&mut self, v: &mut views::FilesTree, tag: u64, reply: RepoReply) -> Option<(PathBuf, views::SaveOutcome)> {
        let remote = v.remote.as_mut()?;
        let (asked, _) = remote.asked.remove(&tag)?;
        let reply = crate::protocol::Reply::Repo { tag, reply };
        let vetted = match asked.request() {
            Some(request) => remote_repo::vet_repo_reply(&request, reply),
            None => remote_repo::vet_save_reply(reply),
        };
        let reply = match vetted {
            Ok(crate::protocol::Reply::Repo { reply, .. }) => reply,
            Ok(_) => return None,
            Err(why) => {
                let why = format!("{} answered something this window did not ask for: {why}", remote.machine);
                tracing::debug!(why, "refused an answer about another machine's files");
                remote.asked.insert(tag, (asked, Instant::now()));
                Self::remote_files_gave_up(v, tag, &why);
                self.notify(why, true);
                return None;
            }
        };
        match (asked, reply) {
            (Asked::Folder(rel), RepoReply::Tree(entries)) => {
                let top = rel.is_empty();
                remote.listed.insert(rel.clone());
                put_listing(v, &rel, entries);
                v.loading = false;
                v.sel = v.sel.min(v.visible().len().saturating_sub(1));
                v.refresh_preview();
                // The marks come after the top folder: a refusal of them is then not taken for the tree's.
                if top && v.branch.is_some() {
                    self.ask_remote_files(v, Asked::Status);
                }
            }
            (Asked::Document { path, .. }, RepoReply::FileStamped { text, version }) => {
                let lines = preview_lines(&text);
                remote.documents.insert(path.clone(), (text, version));
                v.preview_read(&path, lines);
            }
            (Asked::Status, RepoReply::Status(status)) => v.git = marks(&status),
            // `vet_save_reply` lets only these two through.
            (Asked::Save { path, text, written, .. }, saved) => {
                let outcome = match saved {
                    RepoReply::Saved { version } => {
                        remote.documents.insert(path.clone(), (text, version));
                        (views::Saved::Done, written)
                    }
                    _ => (views::Saved::ChangedOnDisk, written),
                };
                return Some((path, Ok(outcome)));
            }
            _ => {}
        }
        None
    }

    /// The question `tag` will not be answered: a folder is left unlisted and says so, a
    /// document says why it is not shown, a save stays unsaved.
    fn remote_files_gave_up(v: &mut views::FilesTree, tag: u64, why: &str) {
        let Some(remote) = v.remote.as_mut() else { return };
        let Some((asked, _)) = remote.asked.remove(&tag) else { return };
        match asked {
            Asked::Folder(rel) => {
                // The tree's column is narrow: the reason shows where a file would.
                if rel.is_empty() {
                    remote.unlisted = true;
                    v.loading = false;
                    v.preview = Some((v.root.clone(), vec!["Could not list the files:".into(), why.to_string()]));
                }
                remote.failed.insert(rel);
            }
            Asked::Document { path, .. } => {
                v.preview_read(&path, vec![format!("Could not read it: {why}")]);
            }
            Asked::Status => {}
            Asked::Save { path, .. } => {
                if let Some(ed) = v.edit.as_mut().filter(|ed| ed.path == path) {
                    ed.finish_save(&Err(why.to_string()));
                }
            }
        }
    }

    /// `machine` refused a request: what the open Files waits on there is not coming. The error
    /// names no request, so every question out is given up.
    pub(super) fn remote_files_failed(&mut self, machine: MachineId, why: &str) {
        let Some(View::Files(v)) = &mut self.view else { return };
        let Some(remote) = v.remote.as_ref().filter(|r| r.term.machine == machine) else { return };
        let tags: Vec<u64> = remote.asked.keys().copied().collect();
        for tag in tags {
            Self::remote_files_gave_up(v, tag, why);
        }
    }

    /// `i` in another machine's Files: the document as it was read, when it may be saved back.
    pub(super) fn remote_edit(&mut self, v: &mut views::FilesTree) {
        let Some(node) = v.selected().filter(|n| !n.is_dir) else { return };
        let Some(remote) = v.remote.as_ref() else { return };
        if !remote_repo::may_save(&node.rel) {
            return self.notify(format!("Only Markdown documents are edited on {} from here.", remote.machine), true);
        }
        match remote.documents.get(&node.path) {
            None => self.notify("It is still being read; try again in a moment.".into(), false),
            Some((_, version)) if version == READ_ONLY_VERSION => self.notify(
                "This file has characters that cannot be shown safely, so it is read only here.".into(),
                true,
            ),
            Some((text, _)) => {
                let mut ed = views::Edit::from_text(&node.path, text);
                if v.drawn() {
                    v.scroll = 0;
                }
                ed.row = v.scroll.min(ed.lines.len().saturating_sub(1));
                v.edit = Some(ed);
            }
        }
    }

    /// Ctrl+S in another machine's editor: that machine's daemon writes it, against the version
    /// read unless the person is saving over a change made there.
    pub(super) fn remote_save(&mut self, v: &mut views::FilesTree, job: views::SaveJob) {
        let Some(remote) = v.remote.as_mut() else { return };
        let path = job.path().to_path_buf();
        let rel = views::rel_of(&v.root, &path).unwrap_or_default();
        let version = remote.documents.get(&path).map(|(_, version)| version.clone());
        let refused = if !remote_repo::may_save(&rel) {
            Some(format!("Only Markdown documents are saved on {} from here.", remote.machine))
        } else if remote.saving() {
            Some("A save is still being written there.".to_string())
        } else {
            version.as_deref().filter(|v| *v == READ_ONLY_VERSION).map(|_| "This file is read only here.".to_string())
        };
        if let Some(why) = refused {
            if let Some(ed) = v.edit.as_mut() {
                ed.finish_save(&Err(why.clone()));
            }
            return self.notify(why, true);
        }
        let tag = next_tag();
        let term = remote.term;
        let msg = ClientMsg::Command(Command::SaveFile {
            term: term.term,
            tag,
            path: rel,
            contents: job.text().to_string(),
            version: version.filter(|_| job.checks_version()),
        });
        let asked = Asked::Save { path, text: job.text().to_string(), written: job.written() };
        remote.asked.insert(tag, (asked, Instant::now()));
        self.send(term.machine, msg);
    }
}
