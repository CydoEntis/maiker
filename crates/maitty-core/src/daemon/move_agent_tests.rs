//! Moving an agent between two daemons standing in for two machines (ADR 0026): each has its own
//! clone of one bare `origin`, its own Claude folder, and the target its own upload folder.

use super::branch_agent_tests::{close_all, scratch};
use super::logic_tests::daemon;
use super::*;
use std::path::Path;

fn git(dir: &Path, args: &[&str]) -> String {
    crate::proc::git(dir, args).unwrap().trim().to_owned()
}

/// A bare `origin` and two clones of it, `here` and `there`. `here` is on `feat/x`, one commit
/// ahead of `main` and pushed, with one more file not yet committed.
struct Clones {
    root: maitty_test_support::TempFolder,
    origin: PathBuf,
    here: PathBuf,
    there: PathBuf,
}

fn clones(name: &str) -> Clones {
    let root = scratch(name);
    let base = clean_path(root.path().canonicalize().unwrap());
    let seed = base.join("seed");
    std::fs::create_dir_all(&seed).unwrap();
    git(&seed, &["init", "-q", "-b", "main"]);
    std::fs::write(seed.join("a.txt"), "a").unwrap();
    git(&seed, &["add", "."]);
    git(&seed, &["-c", "user.email=t@t", "-c", "user.name=t", "commit", "-qm", "one"]);
    let origin = base.join("origin.git");
    git(&base, &["clone", "-q", "--bare", seed.to_str().unwrap(), origin.to_str().unwrap()]);
    let clone = |name: &str| {
        let dir = base.join(name);
        git(&base, &["clone", "-q", origin.to_str().unwrap(), dir.to_str().unwrap()]);
        git(&dir, &["config", "user.email", "t@t"]);
        git(&dir, &["config", "user.name", "t"]);
        dir
    };
    let (here, there) = (clone("here"), clone("there"));
    git(&here, &["switch", "-q", "-c", "feat/x"]);
    std::fs::write(here.join("b.txt"), "b").unwrap();
    git(&here, &["add", "."]);
    git(&here, &["commit", "-qm", "two"]);
    git(&here, &["push", "-q", "-u", "origin", "feat/x"]);
    std::fs::write(here.join("c.txt"), "not committed yet").unwrap();
    Clones { root, origin, here, there }
}

fn open(d: &mut Daemon, dir: &Path) -> TermId {
    d.command(0, Command::NewWorkspace { cwd: Some(dir.to_path_buf()), name: None, cmd: None }).unwrap();
    d.workspaces.last().unwrap().tabs[0].focus
}

/// An idle Claude in `dir` whose conversation `abc` is kept in `claude`.
fn claude_in(d: &mut Daemon, dir: &Path, claude: &Path) -> TermId {
    d.claude_folder = Some(claude.to_path_buf());
    let term = open(d, dir);
    let t = d.terms.get_mut(&term).unwrap();
    t.agent = Some("claude".into());
    t.session = Some("abc".into());
    t.status = Status::Idle;
    t.cmd = Some("claude".into());
    let file = super::claude_transcript::claude_transcript_path(claude, &t.cwd, "abc");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, "{\"conversation\":\"abc\"}\n").unwrap();
    term
}

/// What a person's window is answered when it sends `command`, as the loop would run it.
fn ask(d: &mut Daemon, rx: &mut mpsc::Receiver<Ev>, client: ClientId, command: Command) -> ServerMsg {
    let (tx, mut answers) = mpsc::channel(64);
    d.handle(Ev::Connected(client, tx, false, crate::protocol::Surface::Terminal, true));
    d.handle(Ev::Msg(client, ClientMsg::Command(command)));
    let until = Instant::now() + Duration::from_secs(60);
    loop {
        if let Ok(msg @ (ServerMsg::Reply(_) | ServerMsg::Error(_))) = answers.try_recv() {
            return msg;
        }
        assert!(Instant::now() < until, "the daemon never answered");
        match rx.try_recv() {
            Ok(ev) => d.handle(ev),
            Err(_) => std::thread::sleep(Duration::from_millis(20)),
        }
    }
}

fn error_of(msg: ServerMsg) -> String {
    match msg {
        ServerMsg::Error(why) => why,
        other => panic!("expected a refusal, got {other:?}"),
    }
}

/// The target machine: its own Claude folder and upload folder, a Claude whose resume only prints,
/// and a session in its clone so the repository is one it shows.
fn target(clones: &Clones) -> (Daemon, mpsc::Receiver<Ev>, PathBuf, PathBuf) {
    let (mut d, rx) = daemon();
    let base = clean_path(clones.root.path().canonicalize().unwrap());
    let (claude, pastes) = (base.join("claude-there"), base.join("pastes"));
    std::fs::create_dir_all(&pastes).unwrap();
    d.claude_folder = Some(claude.clone());
    d.pastes = vec![pastes.clone()];
    if let Some(def) = d.agents.iter_mut().find(|a| a.name == "claude") {
        def.resume = Some("printf resumed-{session}".into());
    }
    open(&mut d, &clones.there);
    (d, rx, claude, pastes)
}

fn uploaded(pastes: &Path, from: &Path) -> String {
    let to = pastes.join(format!("{MOVE_UPLOAD_PREFIX}abc.jsonl"));
    std::fs::copy(from, &to).unwrap();
    to.to_string_lossy().into_owned()
}

#[test]
fn an_agent_moves_with_its_branch_its_uncommitted_work_and_its_conversation() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let _in_rt = rt.enter();
    let clones = clones("move-agent");
    let base = clean_path(clones.root.path().canonicalize().unwrap());
    let (mut here, mut here_rx) = daemon();
    let term = claude_in(&mut here, &clones.here, &base.join("claude-here"));

    let ServerMsg::Reply(Reply::MovePrepared(prepared)) = ask(&mut here, &mut here_rx, 1, Command::PrepareMove { term }) else {
        panic!("expected the move to be got ready")
    };
    assert!(prepared.committed, "the file not yet committed was committed");
    assert_eq!(prepared.moved.branch, "feat/x");
    assert_eq!(prepared.moved.session, "abc");
    assert_eq!(prepared.moved.commit, git(&clones.origin, &["rev-parse", "refs/heads/feat/x"]), "and pushed");
    assert_eq!(Some(prepared.moved.origin.clone()), move_agent::repository_address(clones.origin.to_str().unwrap()));
    assert!(git(&clones.here, &["status", "--porcelain"]).is_empty());
    assert!(here.terms.contains_key(&term), "the original keeps running until the window closes it");

    let (mut there, mut there_rx, claude, pastes) = target(&clones);
    let sent = uploaded(&pastes, &prepared.transcript);
    let ServerMsg::Reply(Reply::Text(folder)) = ask(&mut there, &mut there_rx, 1, Command::TakeMove { moved: prepared.moved, transcript: sent.clone() }) else {
        panic!("expected the new worktree's folder")
    };
    let folder = PathBuf::from(folder);
    assert_eq!(crate::gitfs::head(&folder).map(|h| h.branch).as_deref(), Some("feat/x"));
    assert_eq!(std::fs::read_to_string(folder.join("c.txt")).unwrap(), "not committed yet");
    let moved = super::claude_transcript::claude_transcript_path(&claude, &folder, "abc");
    assert_eq!(std::fs::read_to_string(moved).unwrap(), "{\"conversation\":\"abc\"}\n");
    assert!(!Path::new(&sent).exists(), "the upload is cleared once placed");
    let started = there.workspaces.last().unwrap().tabs[0].focus;
    let t = &there.terms[&started];
    assert!(same_path(&t.cwd, &folder));
    assert_eq!(t.cmd.as_deref(), Some("printf resumed-abc"), "the agent's own resume");
    let note = String::from_utf8_lossy(&t.pending_input.as_ref().unwrap().0).into_owned();
    assert!(note.contains("moved to another machine") && note.contains("feat/x"), "{note}");
    close_all(&mut here);
    close_all(&mut there);
}

#[test]
fn an_agent_is_not_got_ready_mid_turn_unless_it_can_move_and_its_checkout_can_send_its_branch() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let _in_rt = rt.enter();
    let clones = clones("move-refused-here");
    let base = clean_path(clones.root.path().canonicalize().unwrap());
    let (mut d, mut rx) = daemon();
    let term = claude_in(&mut d, &clones.here, &base.join("claude-here"));
    let pushed = git(&clones.origin, &["rev-parse", "refs/heads/feat/x"]);

    for (status, why) in [(Status::Working, "middle of a turn"), (Status::Blocked, "middle of a turn")] {
        d.terms.get_mut(&term).unwrap().status = status;
        assert!(error_of(ask(&mut d, &mut rx, 1, Command::PrepareMove { term })).contains(why));
    }
    d.terms.get_mut(&term).unwrap().status = Status::Idle;
    d.terms.get_mut(&term).unwrap().agent = Some("gemini".into());
    assert!(error_of(ask(&mut d, &mut rx, 2, Command::PrepareMove { term })).contains("not supported yet"));
    d.terms.get_mut(&term).unwrap().agent = Some("claude".into());
    d.terms.get_mut(&term).unwrap().session = None;
    assert!(error_of(ask(&mut d, &mut rx, 3, Command::PrepareMove { term })).contains("not known yet"));
    d.terms.get_mut(&term).unwrap().session = Some("abc".into());

    git(&clones.here, &["remote", "remove", "origin"]);
    assert!(error_of(ask(&mut d, &mut rx, 4, Command::PrepareMove { term })).contains("no remote named origin"));
    assert!(!git(&clones.here, &["status", "--porcelain"]).is_empty(), "nothing was committed");
    assert_eq!(git(&clones.origin, &["rev-parse", "refs/heads/feat/x"]), pushed, "and nothing pushed");
    close_all(&mut d);
}

#[test]
fn a_move_is_refused_before_a_worktree_is_made_when_this_machine_cannot_carry_it_on() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let _in_rt = rt.enter();
    let clones = clones("move-refused-there");
    let base = clean_path(clones.root.path().canonicalize().unwrap());
    let (mut d, mut rx, _claude, pastes) = target(&clones);
    let conversation = base.join("conversation.jsonl");
    std::fs::write(&conversation, "{}\n").unwrap();
    let moved = MovedAgent {
        agent: "claude".into(),
        session: "abc".into(),
        branch: "feat/x".into(),
        commit: git(&clones.origin, &["rev-parse", "refs/heads/feat/x"]),
        origin: move_agent::repository_address(clones.origin.to_str().unwrap()).unwrap(),
        bypass: false,
    };
    let take = |moved: MovedAgent, transcript: String| Command::TakeMove { moved, transcript };

    let cases = [
        (take(MovedAgent { agent: "gemini".into(), ..moved.clone() }, uploaded(&pastes, &conversation)), "not supported yet"),
        (take(MovedAgent { origin: "github.com/someone/else".into(), ..moved.clone() }, uploaded(&pastes, &conversation)), "no checkout of"),
        (take(moved.clone(), conversation.to_string_lossy().into_owned()), "where uploads land"),
        (take(MovedAgent { commit: "a".repeat(40), ..moved.clone() }, uploaded(&pastes, &conversation)), "does not have the work"),
        (take(MovedAgent { branch: "a..b".into(), ..moved.clone() }, uploaded(&pastes, &conversation)), "cannot hold .."),
    ];
    let before = d.pending_ops;
    for (client, (command, why)) in (1..).zip(cases) {
        let said = error_of(ask(&mut d, &mut rx, client, command));
        assert!(said.contains(why), "{said:?} should mention {why:?}");
    }
    assert_eq!(d.pending_ops, before, "every take that started has ended");
    assert!(!base.join("there-worktrees").exists(), "and no worktree was made");
    assert_eq!(d.workspaces.len(), 1, "nor any session started");
    close_all(&mut d);
}
