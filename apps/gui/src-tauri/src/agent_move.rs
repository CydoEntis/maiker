//! Moving an agent from this computer to another machine (ADR 0026). This computer's daemon gets
//! it ready (its work committed and its branch pushed to `origin`), its conversation file goes over
//! the machine's ssh line like any sent file, and that machine's daemon carries it on in a new
//! worktree. Each step runs only once the one before it worked, and a failure says which step and
//! why. The window closes the original only once the new session runs, so until then it keeps
//! running here.

use maitty_shared::protocol::{MOVE_UPLOAD_PREFIX, MovedAgent, PreparedMove};
use serde::Serialize;
use std::path::{Path, PathBuf};

/// The steps of a move, apart so the order and the failures can be tried without machines.
pub(crate) trait MoveSteps {
    /// This computer's daemon gets the agent in `term` ready.
    async fn prepare(&self, term: u32) -> Result<PreparedMove, String>;
    /// `file` is sent to the other machine as `name`; where it landed there.
    async fn upload(&self, name: String, file: PathBuf) -> Result<String, String>;
    /// The other machine's daemon carries the agent on; the new worktree's folder.
    async fn take(&self, moved: MovedAgent, transcript: String) -> Result<String, String>;
}

/// A move that went through, for the window to say so.
#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Moved {
    pub folder: String,
    pub branch: String,
    /// Whether work that was not committed was committed for the move.
    pub committed: bool,
}

/// What a conversation file is sent as: the upload folder's clean-up knows the prefix, and the
/// other daemon reads which conversation it is from the file's own name.
fn upload_name(file: &Path) -> Result<String, String> {
    file.file_name()
        .and_then(|name| name.to_str())
        .filter(|name| !name.starts_with('.') && name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')))
        .map(|name| format!("{MOVE_UPLOAD_PREFIX}{name}"))
        .ok_or_else(|| "its conversation file has a name that cannot be sent".to_owned())
}

/// Moves the agent in `term` to the machine called `machine`.
pub(crate) async fn run(steps: &impl MoveSteps, term: u32, machine: &str) -> Result<Moved, String> {
    let prepared = steps.prepare(term).await.map_err(|why| format!("It could not be got ready to move: {why}"))?;
    let name = upload_name(&prepared.transcript)?;
    let sent = steps
        .upload(name, prepared.transcript.clone())
        .await
        .map_err(|why| format!("Its conversation could not be sent to {machine}: {why}"))?;
    let branch = prepared.moved.branch.clone();
    let folder = steps.take(prepared.moved, sent).await.map_err(|why| format!("{machine} could not carry it on: {why}"))?;
    Ok(Moved { folder, branch, committed: prepared.committed })
}

/// The steps as they really run: this computer's daemon, the machine's ssh line and its daemon.
struct OverTheLine<'a> {
    wire: &'a crate::terminal_stream::Wire,
    machine: u16,
    target: maitty_machines::Machine,
}

impl MoveSteps for OverTheLine<'_> {
    async fn prepare(&self, term: u32) -> Result<PreparedMove, String> {
        maitty_desktop_client::prepare_move(term).await.map_err(|error| format!("{error:#}"))
    }

    async fn upload(&self, name: String, file: PathBuf) -> Result<String, String> {
        let machine = self.target.clone();
        tauri::async_runtime::spawn_blocking(move || {
            maitty_machines::remote_send::send_file(&machine, &name, &file, &maitty_machines::ssh_run::Watch::default())
        })
        .await
        .map_err(|error| format!("the send stopped: {error}"))?
    }

    async fn take(&self, moved: MovedAgent, transcript: String) -> Result<String, String> {
        let not_here = || Err("an agent is carried on by another machine's daemon only".to_owned());
        let daemon = self.wire.worktree_daemon(Some(self.machine), not_here)?;
        maitty_desktop_client::take_move(moved, transcript, daemon).await.map_err(|error| format!("{error:#}"))
    }
}

/// Move the agent in `term`, on this computer, to the connected machine numbered `machine`.
#[tauri::command]
pub async fn move_agent(
    wire: tauri::State<'_, crate::terminal_stream::Wire>,
    machines: tauri::State<'_, crate::machines::Machines>,
    term: u32,
    machine: u16,
) -> Result<Moved, String> {
    let name = wire.remote_name(Some(machine))?;
    let ssh = [maitty_machines::SSH_PROGRAM.to_owned()];
    let target = crate::file_send::target(&machines.0.machines, &ssh, &name, "move")?.machine;
    run(&OverTheLine { wire: &wire, machine, target }, term, &name).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    /// Steps that answer as told and note which ran.
    struct Fake {
        prepare: Result<PreparedMove, String>,
        upload: Result<String, String>,
        take: Result<String, String>,
        ran: Mutex<Vec<String>>,
    }

    impl MoveSteps for Fake {
        async fn prepare(&self, term: u32) -> Result<PreparedMove, String> {
            self.ran.lock().unwrap().push(format!("prepare {term}"));
            self.prepare.clone()
        }
        async fn upload(&self, name: String, _file: PathBuf) -> Result<String, String> {
            self.ran.lock().unwrap().push(format!("upload {name}"));
            self.upload.clone()
        }
        async fn take(&self, moved: MovedAgent, transcript: String) -> Result<String, String> {
            self.ran.lock().unwrap().push(format!("take {} from {transcript}", moved.session));
            self.take.clone()
        }
    }

    fn prepared() -> PreparedMove {
        PreparedMove {
            moved: MovedAgent {
                agent: "claude".into(),
                session: "abc".into(),
                branch: "feat/x".into(),
                commit: "a".repeat(40),
                origin: "github.com/me/app".into(),
                bypass: false,
            },
            transcript: PathBuf::from("/home/me/.claude/projects/-home-me-app/abc.jsonl"),
            committed: true,
        }
    }

    fn fake(prepare: Result<PreparedMove, String>, upload: Result<String, String>, take: Result<String, String>) -> Fake {
        Fake { prepare, upload, take, ran: Mutex::new(Vec::new()) }
    }

    fn moving(steps: &Fake) -> Result<Moved, String> {
        tauri::async_runtime::block_on(run(steps, 7, "server"))
    }

    #[test]
    fn a_move_gets_ready_sends_the_conversation_then_is_carried_on() {
        let steps = fake(Ok(prepared()), Ok("/home/me/.cache/maiker/pastes/paste-move-abc.jsonl".into()), Ok("/srv/app-worktrees/feat-x".into()));
        let moved = moving(&steps).unwrap();
        assert_eq!(moved, Moved { folder: "/srv/app-worktrees/feat-x".into(), branch: "feat/x".into(), committed: true });
        assert_eq!(
            *steps.ran.lock().unwrap(),
            ["prepare 7", "upload paste-move-abc.jsonl", "take abc from /home/me/.cache/maiker/pastes/paste-move-abc.jsonl"]
        );
    }

    #[test]
    fn each_failure_stops_the_move_there_and_says_which_step_and_why() {
        let gone = || Err::<String, String>("never".into());
        let cases = [
            (fake(Err("it is in the middle of a turn".into()), gone(), gone()), "could not be got ready to move: it is in the middle", 1),
            (fake(Ok(prepared()), Err("ssh: connection refused".into()), gone()), "could not be sent to server: ssh: connection refused", 2),
            (fake(Ok(prepared()), Ok("/x/paste-move-abc.jsonl".into()), Err("this machine has no checkout".into())), "server could not carry it on: this machine has no checkout", 3),
        ];
        for (steps, why, steps_run) in cases {
            let said = moving(&steps).unwrap_err();
            assert!(said.contains(why), "{said:?} should say {why:?}");
            assert_eq!(steps.ran.lock().unwrap().len(), steps_run, "nothing after the step that failed ran");
        }
        let odd = PreparedMove { transcript: PathBuf::from("/x/.hidden"), ..prepared() };
        let steps = fake(Ok(odd), gone(), gone());
        assert!(moving(&steps).unwrap_err().contains("cannot be sent"));
        assert_eq!(steps.ran.lock().unwrap().len(), 1);
    }
}
