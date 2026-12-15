//! Changes for a pane on another machine (its daemon reads and commits), ticked commits, and
//! comments on diff lines. `AGENT_SHOW=1 cargo test changes_more -- --nocapture` prints the frames.

use super::*;
use crate::client::ids::{MachineId, Remote};
use crate::client::reference_fixture::{Layout, Stage, raw_text, world};
use crate::conversation::{ConversationDiff, ConversationDiffFile};
use crate::protocol::{GitRequest, Reply};
use maitty_shared::repo::{RepoReply, RepoRequest};
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

const THERE: MachineId = MachineId(1);

/// Two machines, "build" holding a copy of this one's sessions, with one of build's in front.
fn on_build() -> (App, mpsc::UnboundedReceiver<Outgoing>, mpsc::UnboundedReceiver<Bg>) {
    let mut app = world(Stage::None);
    let (tx, rx) = mpsc::unbounded_channel();
    app.out = tx;
    let (bg_tx, bg_rx) = mpsc::unbounded_channel();
    app.bg = bg_tx;
    let there = app.snap.clone();
    app.remotes.insert(
        THERE,
        Remote {
            name: "build".into(),
            snap: there,
            ..Remote::default()
        },
    );
    app.screen_fresh();
    let tab = app.snap_of(THERE).unwrap().active().unwrap().tab().unwrap();
    app.cmd_on(THERE, Command::FocusPane { term: tab.focus });
    app.screen_focus(ClientTerm::on(THERE, tab.focus));
    (app, rx, bg_rx)
}

fn sent(rx: &mut mpsc::UnboundedReceiver<Outgoing>) -> Vec<Outgoing> {
    std::iter::from_fn(|| rx.try_recv().ok()).collect()
}

/// The diff questions sent, by machine and tag.
fn diff_asks(out: &[Outgoing]) -> Vec<(MachineId, u64)> {
    out.iter()
        .filter_map(|o| match &o.msg {
            ClientMsg::Query(Query::Repo { tag, request: RepoRequest::Diff { path: None }, .. }) => {
                Some((o.machine, *tag))
            }
            _ => None,
        })
        .collect()
}

/// The git steps sent, by machine, request and tag.
fn git_asks(out: &[Outgoing]) -> Vec<(MachineId, GitRequest, u64)> {
    out.iter()
        .filter_map(|o| match &o.msg {
            ClientMsg::Query(Query::Git { request, tag, .. }) => Some((o.machine, request.clone(), *tag)),
            _ => None,
        })
        .collect()
}

fn press(app: &mut App, code: KeyCode) {
    app.on_key(KeyEvent::new(code, KeyModifiers::NONE));
}

fn type_text(app: &mut App, text: &str) {
    for c in text.chars() {
        press(app, KeyCode::Char(c));
    }
}

fn frame(app: &mut App, title: &str) -> String {
    let text = raw_text(app, Layout::Floating, 140, 34, "unicode");
    if maitty_shared::brand::env_var("SHOW").is_ok() {
        println!("---- {title}\n{text}");
    }
    text
}

fn file(path: &str, patch: &str) -> ConversationDiffFile {
    let additions = patch.lines().filter(|l| l.starts_with('+') && !l.starts_with("+++")).count();
    let deletions = patch.lines().filter(|l| l.starts_with('-') && !l.starts_with("---")).count();
    ConversationDiffFile { path: path.into(), additions, deletions, patch: patch.into(), binary: false }
}

fn two_files() -> RepoReply {
    let files = vec![
        file(
            "src/a.rs",
            "diff --git a/src/a.rs b/src/a.rs\n--- a/src/a.rs\n+++ b/src/a.rs\n@@ -1,2 +1,2 @@\n fn a() {\n-    old();\n+    new();\n",
        ),
        file(
            "docs/b.md",
            "diff --git a/docs/b.md b/docs/b.md\nnew file mode 100644\n--- /dev/null\n+++ b/docs/b.md\n@@ -0,0 +1 @@\n+# Notes\n",
        ),
    ];
    RepoReply::Diff(ConversationDiff { additions: 2, deletions: 1, total_files: 2, truncated: false, files })
}

/// Changes open on build's pane, its diff answered.
fn open_with_diff() -> (App, mpsc::UnboundedReceiver<Outgoing>, mpsc::UnboundedReceiver<Bg>) {
    open_with(two_files())
}

/// Changes open on build's pane, with `reply` as its diff.
fn open_with(reply: RepoReply) -> (App, mpsc::UnboundedReceiver<Outgoing>, mpsc::UnboundedReceiver<Bg>) {
    let (mut app, mut rx, bg) = on_build();
    sent(&mut rx);
    app.act(Action::Changes);
    let asks = diff_asks(&sent(&mut rx));
    assert_eq!(asks.len(), 1, "one diff question");
    assert_eq!(asks[0].0, THERE, "asked of the pane's machine");
    app.on_machine_server(THERE, ServerMsg::Reply(Reply::Repo { tag: asks[0].1, reply }));
    (app, rx, bg)
}

fn view(app: &App) -> &views::ChangesView {
    match &app.view {
        Some(View::Changes(v)) => v,
        _ => panic!("Changes is not open"),
    }
}

#[test]
fn changes_on_another_machine_are_asked_of_it_and_never_read_here() {
    let (mut app, mut rx, mut bg) = on_build();
    sent(&mut rx);
    app.act(Action::Changes);
    assert!(app.notice.is_none(), "no local-only refusal: {:?}", app.notice);
    let asks = diff_asks(&sent(&mut rx));
    assert_eq!(asks.iter().map(|(m, _)| *m).collect::<Vec<_>>(), [THERE]);
    let waiting = frame(&mut app, "changes on build, waiting");
    assert!(waiting.contains("reading the changes on build…"), "{waiting}");
    // An answer to another tag, or from another machine, is not this view's.
    app.on_machine_server(MachineId::LOCAL, ServerMsg::Reply(Reply::Repo { tag: asks[0].1, reply: two_files() }));
    assert!(view(&app).review.is_none());
    app.on_machine_server(THERE, ServerMsg::Reply(Reply::Repo { tag: asks[0].1, reply: two_files() }));
    let shown = frame(&mut app, "changes on build");
    assert!(shown.contains("a.rs") && shown.contains("b.md") && shown.contains("on build"), "{shown}");
    assert!(shown.contains("# Notes"), "the first file in the list, its diff: {shown}");
    press(&mut app, KeyCode::Down);
    app.request_diff();
    let r = view(&app).review.as_ref().unwrap();
    assert!(r.diff.iter().any(|l| l.contains("new();")), "the other file's diff: {:?}", r.diff);
    frame(&mut app, "changes on build, the second file");
    assert!(bg.try_recv().is_err(), "nothing was read with git here");
}

fn ctrl_enter(app: &mut App) {
    app.on_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::CONTROL));
}

#[test]
fn a_commit_takes_the_picked_files_with_the_message_shown() {
    let (mut app, mut rx, _bg) = open_with_diff();
    assert_eq!(view(&app).picked(), ["src/a.rs", "docs/b.md"], "every changed file starts in the commit");
    // The list is in path order, so the chosen file is docs/b.md.
    press(&mut app, KeyCode::Char(' '));
    assert_eq!(view(&app).picked(), ["src/a.rs"], "space leaves the chosen file out");
    let shown = frame(&mut app, "the changes panel with one file left out");
    assert!(shown.contains("1 of 2 in the next commit") && shown.contains("[ ]") && shown.contains("[x]"), "{shown}");
    assert!(shown.contains("Commit 1 of 2") && shown.contains("Message written by"), "{shown}");
    press(&mut app, KeyCode::Char('m'));
    assert!(view(&app).extra.message.is_some(), "m edits the message");
    for _ in 0..view(&app).message_text().len() {
        press(&mut app, KeyCode::Backspace);
    }
    ctrl_enter(&mut app);
    assert!(git_asks(&sent(&mut rx)).is_empty(), "an empty message commits nothing");
    type_text(&mut app, "Use new()");
    press(&mut app, KeyCode::Enter);
    type_text(&mut app, "and more");
    assert_eq!(view(&app).message_text(), "Use new()\nand more", "enter is a new line");
    press(&mut app, KeyCode::Esc);
    assert!(view(&app).extra.message.is_none() && view(&app).extra.draft.is_some(), "esc stops editing and keeps the text");
    ctrl_enter(&mut app);
    let asks = git_asks(&sent(&mut rx));
    assert_eq!(asks.len(), 1);
    assert_eq!(asks[0].0, THERE);
    assert_eq!(
        asks[0].1,
        GitRequest::Commit { message: "Use new()\nand more".into(), paths: Some(vec!["src/a.rs".into()]) }
    );
    assert!(view(&app).extra.busy.is_some() && view(&app).extra.draft.is_none());
    app.on_machine_server(THERE, ServerMsg::Reply(Reply::GitDone { tag: asks[0].2, outcome: Ok("Committed 1 file on main".into()) }));
    assert!(view(&app).extra.busy.is_none());
    assert_eq!(app.notice.as_ref().map(|(m, _, e)| (m.as_str(), *e)), Some(("Committed 1 file on main", false)));
    assert_eq!(diff_asks(&sent(&mut rx)).len(), 1, "read again after the commit");
}

#[test]
fn a_commit_with_no_file_picked_asks_for_one_in_the_warning_colour() {
    let (mut app, mut rx, _bg) = open_with_diff();
    press(&mut app, KeyCode::Char(' '));
    press(&mut app, KeyCode::Down);
    press(&mut app, KeyCode::Char(' '));
    ctrl_enter(&mut app);
    assert!(git_asks(&sent(&mut rx)).is_empty());
    assert_eq!(app.notice.as_ref().map(|(m, _, e)| (m.as_str(), *e)), Some(("Pick at least one file to commit", false)));
    assert!(app.notice_warn, "yellow, not red");
}

#[test]
fn fetch_pull_push_and_a_pull_request_go_to_that_machine() {
    let (mut app, mut rx, _bg) = open_with_diff();
    sent(&mut rx);
    press(&mut app, KeyCode::Char('f'));
    let fetch = git_asks(&sent(&mut rx));
    assert_eq!(fetch.iter().map(|a| a.1.clone()).collect::<Vec<_>>(), [GitRequest::Fetch]);
    press(&mut app, KeyCode::Char('u'));
    assert!(git_asks(&sent(&mut rx)).is_empty(), "one step at a time");
    app.on_machine_server(THERE, ServerMsg::Reply(Reply::GitDone { tag: fetch[0].2, outcome: Err("no remote".into()) }));
    assert_eq!(app.notice.as_ref().map(|(m, _, e)| (m.as_str(), *e)), Some(("no remote", true)));
    for (key, want) in [('u', GitRequest::Pull), ('P', GitRequest::Push)] {
        press(&mut app, KeyCode::Char(key));
        let asks = git_asks(&sent(&mut rx));
        assert_eq!(asks.iter().map(|a| a.1.clone()).collect::<Vec<_>>(), [want]);
        app.on_machine_server(THERE, ServerMsg::Reply(Reply::GitDone { tag: asks[0].2, outcome: Ok("done".into()) }));
    }
    sent(&mut rx);
    press(&mut app, KeyCode::Char('p'));
    let asked = frame(&mut app, "pull request question");
    assert!(asked.contains("Push and open a pull"), "{asked}");
    assert!(git_asks(&sent(&mut rx)).is_empty(), "asked first");
    press(&mut app, KeyCode::Char('y'));
    assert_eq!(git_asks(&sent(&mut rx)).iter().map(|a| a.1.clone()).collect::<Vec<_>>(), [GitRequest::PullRequest]);
    // Merging, discarding and the editor stay with this computer's checkouts.
    press(&mut app, KeyCode::Char('d'));
    assert!(app.notice.as_ref().is_some_and(|(m, _, _)| m.contains("local-only")));
    assert!(app.view.is_some(), "nothing was thrown away");
}

#[test]
fn a_comment_on_a_diff_line_goes_to_the_agents_message_box() {
    let (mut app, _rx, _bg) = open_with_diff();
    press(&mut app, KeyCode::Down);
    app.request_diff();
    press(&mut app, KeyCode::Char('l'));
    let first = view(&app).extra.line.expect("the diff has the keys");
    assert_eq!(view(&app).review.as_ref().unwrap().diff[first], " fn a() {");
    press(&mut app, KeyCode::Down);
    press(&mut app, KeyCode::Down);
    press(&mut app, KeyCode::Enter);
    type_text(&mut app, "why new?");
    let writing = frame(&mut app, "writing a comment");
    assert!(writing.contains("on src/a.rs, line 2") && writing.contains("why new?"), "{writing}");
    press(&mut app, KeyCode::Enter);
    let shown = frame(&mut app, "a comment under its line");
    assert!(shown.contains("✎ why new?") && shown.contains("· ✎ 1"), "{shown}");
    press(&mut app, KeyCode::Char('s'));
    match &app.mode {
        Mode::Compose(c) => assert_eq!(c.text, "About src/a.rs, line 2:\n>     new();\n\nwhy new?"),
        other => panic!("no message box: {other:?} {:?}", app.notice),
    }
    assert!(view(&app).extra.comments.is_empty(), "handed to the message box");
}

#[test]
fn a_refusal_or_no_answer_from_that_machine_says_so() {
    let (mut app, mut rx, _bg) = on_build();
    sent(&mut rx);
    app.act(Action::Changes);
    sent(&mut rx);
    app.on_machine_server(THERE, ServerMsg::Error("not a git repository".into()));
    assert!(view(&app).error.as_deref().is_some_and(|e| e.contains("not a git repository")));
    app.view = None;
    app.act(Action::Changes);
    if let Some(View::Changes(v)) = &mut app.view
        && let Some(remote) = v.extra.remote.as_mut()
        && let Some((_, at)) = &mut remote.asked
    {
        *at = Instant::now() - Duration::from_secs(31);
    }
    app.changes_tick();
    let why = view(&app).error.clone().unwrap_or_default();
    assert!(why.contains("build did not answer"), "{why}");
}

fn draw_at(app: &mut App, w: u16, h: u16) {
    app.screen_fresh();
    let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(w, h)).unwrap();
    term.draw(|f| render::draw(app, f)).unwrap();
}

#[test]
fn ctrl_g_opens_and_closes_changes_from_the_sidebar_but_a_pane_keeps_the_key() {
    let (mut app, mut rx, _bg) = on_build();
    sent(&mut rx);
    let ctrl_g = || KeyEvent::new(KeyCode::Char('g'), KeyModifiers::CONTROL);
    app.on_key(ctrl_g());
    assert!(app.view.is_none(), "in a pane ctrl+g belongs to the agent");
    app.mode = Mode::Side;
    app.on_key(ctrl_g());
    assert!(matches!(app.view, Some(View::Changes(_))), "from the sidebar it opens Changes");
    app.on_key(ctrl_g());
    assert!(app.view.is_none(), "and the same key closes it");
}

#[test]
fn a_click_on_a_files_box_picks_or_unpicks_it() {
    let (mut app, _rx, _bg) = open_with_diff();
    draw_at(&mut app, 200, 50);
    let tick = app
        .hits
        .iter()
        .find_map(|(_, h)| match h {
            Hit::Button(Btn::Tick(_)) => Some(*h),
            _ => None,
        })
        .expect("a box to click");
    assert!(app.on_button(tick, false));
    assert_eq!(view(&app).picked().len(), 1, "one file is out of the commit");
    draw_at(&mut app, 200, 50);
    assert!(app.on_button(tick, false));
    assert_eq!(view(&app).picked().len(), 2, "clicking again puts it back");
}

/// The discards sent, by machine, path and tag.
fn discard_asks(out: &[Outgoing]) -> Vec<(MachineId, String, u64)> {
    out.iter()
        .filter_map(|o| match &o.msg {
            ClientMsg::Query(Query::DiscardFile { path, tag, .. }) => Some((o.machine, path.clone(), *tag)),
            _ => None,
        })
        .collect()
}

#[test]
fn a_files_changes_are_discarded_on_its_machine_only_after_a_yes() {
    let (mut app, mut rx, _bg) = open_with_diff();
    sent(&mut rx);
    // The list is in path order, so the chosen file is docs/b.md, which is new.
    press(&mut app, KeyCode::Char('z'));
    let asked = frame(&mut app, "the discard question");
    assert!(asked.contains("Delete new b.md for good?"), "{asked}");
    press(&mut app, KeyCode::Char('n'));
    assert!(discard_asks(&sent(&mut rx)).is_empty(), "no says no");
    assert!(view(&app).confirm.is_none());
    press(&mut app, KeyCode::Down);
    press(&mut app, KeyCode::Char('z'));
    assert!(frame(&mut app, "discarding a changed file").contains("Discard a.rs changes for good?"));
    press(&mut app, KeyCode::Char('y'));
    let asks = discard_asks(&sent(&mut rx));
    assert_eq!(asks.iter().map(|(m, p, _)| (*m, p.as_str())).collect::<Vec<_>>(), [(THERE, "src/a.rs")]);
    assert!(view(&app).extra.busy.is_some());
    app.on_machine_server(THERE, ServerMsg::Reply(Reply::GitDone { tag: asks[0].2, outcome: Ok("Discarded the changes to src/a.rs".into()) }));
    assert_eq!(app.notice.as_ref().map(|(m, _, e)| (m.as_str(), *e)), Some(("Discarded the changes to src/a.rs", false)));
    assert_eq!(diff_asks(&sent(&mut rx)).len(), 1, "read again after the discard");
}

fn diff_of(files: Vec<ConversationDiffFile>) -> RepoReply {
    let total_files = files.len();
    RepoReply::Diff(ConversationDiff { additions: 0, deletions: 0, total_files, truncated: false, files })
}

/// A one-line change to `path`.
fn edited(path: &str) -> ConversationDiffFile {
    file(path, &format!("diff --git a/{path} b/{path}\n--- a/{path}\n+++ b/{path}\n@@ -1 +1 @@\n-old\n+new\n"))
}

#[test]
fn files_sit_under_their_folders_and_one_tick_takes_a_whole_folder() {
    let (mut app, _rx, _bg) = open_with(diff_of(vec![edited("src/ui/a.rs"), edited("src/ui/b.rs"), edited("README.md")]));
    let shown = frame(&mut app, "changes grouped by folder");
    let lines: Vec<&str> = shown.lines().collect();
    let at = |text: &str| lines.iter().position(|l| l.contains(text)).unwrap_or_else(|| panic!("no {text}: {shown}"));
    assert!(at("[x] /") < at("README.md") && at("README.md") < at("[x] src/ui/"), "the project's top first: {shown}");
    assert!(at("[x] src/ui/") < at("M a.rs") && at("M a.rs") < at("M b.rs"), "a folder's files by name under it: {shown}");
    press(&mut app, KeyCode::Down);
    press(&mut app, KeyCode::Char('g'));
    assert_eq!(view(&app).picked(), ["README.md"], "g leaves the chosen file's whole folder out");
    assert!(frame(&mut app, "a folder left out").contains("[ ] src/ui/"));
    press(&mut app, KeyCode::Char(' '));
    let some = frame(&mut app, "one file of the folder back in");
    assert!(some.contains("[-] src/ui/"), "partly picked: {some}");
    press(&mut app, KeyCode::Char('g'));
    assert_eq!(view(&app).picked().len(), 3, "a partly picked folder is picked whole");
    // The folder's own box, clicked.
    draw_at(&mut app, 200, 50);
    let folder_box = app
        .hits
        .iter()
        .filter_map(|(_, h)| match h {
            Hit::Button(Btn::Tick(i)) => Some(*i),
            _ => None,
        })
        .find(|i| matches!(view(&app).rows().get(*i), Some(views::ChangesRow::Dir(f, _)) if f == "src/ui"))
        .expect("the folder's box");
    assert!(app.on_button(Hit::Button(Btn::Tick(folder_box)), false));
    assert_eq!(view(&app).picked(), ["README.md"], "clicking the folder's box leaves it all out");
}

#[test]
fn v_draws_the_diff_old_beside_new_where_the_panel_is_wide_enough() {
    let (mut app, _rx, _bg) = open_with_diff();
    press(&mut app, KeyCode::Down);
    app.request_diff();
    press(&mut app, KeyCode::Char('v'));
    assert!(app.screen.saved.changes_split, "kept for the next time");
    let narrow = frame(&mut app, "split asked for in a narrow panel");
    assert!(narrow.contains("too narrow to split"), "{narrow}");
    assert!(!narrow.lines().any(|l| l.contains("− ") && l.contains("+ ")), "unified: {narrow}");
    app.screen.saved.sheet_w.insert("changes".into(), 100);
    let wide = raw_text(&mut app, Layout::Floating, 220, 34, "unicode");
    if maitty_shared::brand::env_var("SHOW").is_ok() {
        println!("---- old beside new\n{wide}");
    }
    assert!(wide.contains("old │ new"), "{wide}");
    assert!(wide.lines().any(|l| l.contains("−     old();") && l.contains("+     new();")), "the removal beside its addition: {wide}");
    press(&mut app, KeyCode::Char('v'));
    let unified = raw_text(&mut app, Layout::Floating, 220, 34, "unicode");
    assert!(!unified.contains("old │ new") && !unified.lines().any(|l| l.contains("−     old();") && l.contains("+     new();")), "{unified}");
}

/// The Repo questions sent, by machine, request and tag.
fn repo_asks(out: &[Outgoing]) -> Vec<(MachineId, RepoRequest, u64)> {
    out.iter()
        .filter_map(|o| match &o.msg {
            ClientMsg::Query(Query::Repo { tag, request, .. }) => Some((o.machine, request.clone(), *tag)),
            _ => None,
        })
        .collect()
}

/// Build's pane in the view finished one turn, from 100 s to 130 s.
fn one_turn_ended(app: &mut App) {
    use crate::protocol::{TurnEvent, TurnKind};
    let term = view(app).term.expect("the view's pane");
    let info = app.remotes.get_mut(&THERE).and_then(|r| r.snap.terms.get_mut(&term.term)).expect("build's pane");
    info.timeline = vec![
        TurnEvent { at: 100, kind: TurnKind::Working, detail: String::new(), files: None },
        TurnEvent { at: 130, kind: TurnKind::Done, detail: String::new(), files: None },
    ];
}

fn snapshot(commit: &str, at: u64) -> maitty_shared::repo::RepoSnapshot {
    maitty_shared::repo::RepoSnapshot { commit: commit.into(), at, why: "before codex's turn".into() }
}

#[test]
fn opened_to_review_a_finished_turn_it_shows_that_turn_once_the_files_are_read() {
    let (mut app, mut rx, _bg) = on_build();
    sent(&mut rx);
    app.act(Action::Changes);
    let asks = diff_asks(&sent(&mut rx));
    one_turn_ended(&mut app);
    if let Some(View::Changes(v)) = &mut app.view {
        v.extra.turn_first = true;
    }
    app.on_machine_server(THERE, ServerMsg::Reply(Reply::Repo { tag: asks[0].1, reply: two_files() }));
    let asked: Vec<RepoRequest> = repo_asks(&sent(&mut rx)).into_iter().map(|(_, request, _)| request).collect();
    assert_eq!(asked, [RepoRequest::Snapshots], "the turn's snapshots are asked for");
    assert!(view(&app).extra.turn.is_some(), "the turn shows");
    assert!(!view(&app).extra.turn_first, "and only the first time");
}

#[test]
fn a_shows_what_the_last_turn_changed_between_its_snapshots_and_a_again_all_changes() {
    let (mut app, mut rx, _bg) = open_with_diff();
    press(&mut app, KeyCode::Char('a'));
    assert!(app.notice.as_ref().is_some_and(|(m, _, _)| m.contains("has not finished a turn")), "{:?}", app.notice);
    one_turn_ended(&mut app);
    sent(&mut rx);
    press(&mut app, KeyCode::Char('a'));
    let asks = repo_asks(&sent(&mut rx));
    assert_eq!(asks.iter().map(|(m, r, _)| (*m, r.clone())).collect::<Vec<_>>(), [(THERE, RepoRequest::Snapshots)]);
    assert!(frame(&mut app, "reading a turn").contains("reading what the last turn changed…"));
    let snapshots = vec![snapshot("later", 200), snapshot("after", 131), snapshot("before", 100)];
    app.on_machine_server(THERE, ServerMsg::Reply(Reply::Repo { tag: asks[0].2, reply: RepoReply::Snapshots(snapshots) }));
    let range = repo_asks(&sent(&mut rx));
    assert_eq!(
        range.iter().map(|(m, r, _)| (*m, r.clone())).collect::<Vec<_>>(),
        [(THERE, RepoRequest::DiffRange { from: "before".into(), to: "after".into(), path: None })]
    );
    app.on_machine_server(THERE, ServerMsg::Reply(Reply::Repo { tag: range[0].2, reply: diff_of(vec![edited("src/turn.rs")]) }));
    app.request_diff();
    let shown = frame(&mut app, "the last turn's changes");
    assert!(shown.contains("This turn's changes") && shown.contains("turn.rs") && shown.contains("All changes"), "{shown}");
    assert!(!shown.contains("a.rs") && !shown.contains("[x]") && !shown.contains("Commit"), "nothing to tick or commit: {shown}");
    assert!(shown.contains("+ new"), "the turn's diff: {shown}");
    press(&mut app, KeyCode::Char('t'));
    ctrl_enter(&mut app);
    assert!(git_asks(&sent(&mut rx)).is_empty(), "nothing committed from a turn");
    assert!(app.notice.as_ref().is_some_and(|(m, _, _)| m.contains("a shows all of them")));
    press(&mut app, KeyCode::Char('a'));
    assert!(view(&app).extra.turn.is_none());
    let back = frame(&mut app, "all changes again");
    assert!(back.contains("a.rs") && back.contains("b.md") && back.contains("2 of 2 in the next commit"), "{back}");
    assert_eq!(diff_asks(&sent(&mut rx)).len(), 1, "the working tree is read again");
}

#[test]
fn a_turn_without_its_snapshots_shows_every_change_and_says_why() {
    let (mut app, mut rx, _bg) = open_with_diff();
    one_turn_ended(&mut app);
    sent(&mut rx);
    press(&mut app, KeyCode::Char('a'));
    let asks = repo_asks(&sent(&mut rx));
    // Only a snapshot from before the turn: none from after it.
    let snapshots = vec![snapshot("before", 100)];
    app.on_machine_server(THERE, ServerMsg::Reply(Reply::Repo { tag: asks[0].2, reply: RepoReply::Snapshots(snapshots) }));
    assert!(view(&app).extra.turn.is_none() && view(&app).review.is_some());
    assert_eq!(
        app.notice.as_ref().map(|(m, _, _)| m.as_str()),
        Some("showing every change: no snapshot from after this turn is kept")
    );
    // A refusal from that machine leaves the turn too.
    press(&mut app, KeyCode::Char('a'));
    sent(&mut rx);
    app.on_machine_server(THERE, ServerMsg::Error("not a git repository".into()));
    assert!(view(&app).extra.turn.is_none() && view(&app).review.is_some());
    assert!(app.notice.as_ref().is_some_and(|(m, _, e)| m.contains("not a git repository") && *e));
}

/// The commands sent, by machine.
fn commands(out: &[Outgoing]) -> Vec<(MachineId, Command)> {
    out.iter()
        .filter_map(|o| match &o.msg {
            ClientMsg::Command(command) => Some((o.machine, command.clone())),
            _ => None,
        })
        .collect()
}

/// The last turn's changes shown, read between the snapshots "before" and "after".
fn turn_shown(app: &mut App, rx: &mut tokio::sync::mpsc::UnboundedReceiver<Outgoing>) {
    one_turn_ended(app);
    sent(rx);
    press(app, KeyCode::Char('a'));
    let asks = repo_asks(&sent(rx));
    let snapshots = vec![snapshot("after", 131), snapshot("before", 100)];
    app.on_machine_server(THERE, ServerMsg::Reply(Reply::Repo { tag: asks[0].2, reply: RepoReply::Snapshots(snapshots) }));
    let range = repo_asks(&sent(rx));
    app.on_machine_server(THERE, ServerMsg::Reply(Reply::Repo { tag: range[0].2, reply: diff_of(vec![edited("src/turn.rs")]) }));
}

#[test]
fn r_rewinds_the_checkout_on_its_own_machine_to_before_the_turn_after_listing_what_changes() {
    let (mut app, mut rx, _bg) = open_with_diff();
    turn_shown(&mut app, &mut rx);
    let shown = frame(&mut app, "a turn shown");
    assert!(shown.contains("R rewind"), "{shown}");

    press(&mut app, KeyCode::Char('R'));
    let asks = repo_asks(&sent(&mut rx));
    assert_eq!(asks.iter().map(|(m, r, _)| (*m, r.clone())).collect::<Vec<_>>(), [(THERE, RepoRequest::RestoreFiles { commit: "before".into() })]);
    let files = RepoReply::RestoreFiles { paths: vec!["src/turn.rs".into(), "src/later.rs".into()], total: 2 };
    app.on_machine_server(THERE, ServerMsg::Reply(Reply::Repo { tag: asks[0].2, reply: files }));
    let asking = frame(&mut app, "the rewind asks first");
    assert!(matches!(app.mode, Mode::Confirm(_)), "it asks first");
    assert!(asking.contains("Rewind to before this turn") && asking.contains("src/later.rs") && asking.contains("2 files"), "{asking}");
    assert!(commands(&sent(&mut rx)).is_empty(), "nothing is rewound before you say so");

    press(&mut app, KeyCode::Enter);
    let restore = commands(&sent(&mut rx));
    let [(THERE, Command::RestoreSnapshot { commit, tag, tell_agent: true, .. })] = restore.as_slice() else {
        panic!("one rewind, on the pane's machine, that tells its agent: {restore:?}");
    };
    assert_eq!(commit, "before");
    app.on_machine_server(THERE, ServerMsg::Reply(Reply::Repo { tag: *tag, reply: RepoReply::Restored(2) }));
    assert!(view(&app).extra.turn.is_none(), "the working tree shows again");
    assert!(app.notice.as_ref().is_some_and(|(m, _, e)| m.contains("Rewound 2 files") && m.contains("Snapshots") && !*e), "{:?}", app.notice);
}

#[test]
fn a_rewind_is_refused_while_the_agent_works_and_a_refusal_from_its_machine_keeps_the_turn() {
    let (mut app, mut rx, _bg) = open_with_diff();
    turn_shown(&mut app, &mut rx);
    let term = view(&app).term.expect("the view's pane");
    app.remotes.get_mut(&THERE).and_then(|r| r.snap.terms.get_mut(&term.term)).expect("build's pane").status = crate::protocol::Status::Working;
    press(&mut app, KeyCode::Char('R'));
    assert!(repo_asks(&sent(&mut rx)).is_empty(), "not even asked");
    assert!(app.notice.as_ref().is_some_and(|(m, _, e)| m.contains("working") && *e), "{:?}", app.notice);

    app.remotes.get_mut(&THERE).and_then(|r| r.snap.terms.get_mut(&term.term)).expect("build's pane").status = crate::protocol::Status::Done;
    press(&mut app, KeyCode::Char('R'));
    sent(&mut rx);
    app.on_machine_server(THERE, ServerMsg::Error("An agent is working in this checkout; wait for it to finish before restoring".into()));
    assert!(view(&app).extra.turn.is_some(), "a refused rewind changed nothing, so the turn stays");
    assert!(app.notice.as_ref().is_some_and(|(m, _, e)| m.contains("working in this checkout") && *e), "{:?}", app.notice);
}
