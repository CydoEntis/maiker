//! Durable identity metadata, independent of a terminal or provider connection.

use serde::{Deserialize, Serialize};
use std::path::{Component, Path, PathBuf};

pub mod capabilities;
pub mod history;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LaunchSettings {
    #[serde(default)]
    pub provider: Provider,
    pub executable: PathBuf,
    pub config_root: PathBuf,
    pub cwd: PathBuf,
    pub model: Option<String>,
    pub model_provider: Option<String>,
    pub approval_policy: ApprovalPolicy,
    pub sandbox: Sandbox,
    /// The `[[agents]]` entry an ACP conversation runs, by name. Set for [`Provider::Acp`] and
    /// for no other provider.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
}

/// The longest name an agent run over ACP may have.
pub const ACP_AGENT_NAME_MAX: usize = 32;

/// Whether `name` can name an agent run over ACP: lowercase letters, digits, `-` and `_`.
pub fn acp_agent_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= ACP_AGENT_NAME_MAX
        && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ApprovalPolicy {
    Untrusted,
    OnRequest,
    Never,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Sandbox {
    ReadOnly,
    WorkspaceWrite,
    /// No sandbox. Only chosen explicitly, together with an approval policy of Never.
    FullAccess,
}

/// How far a running chat's agent may go without asking, as a person changes it mid-chat (ADR
/// 0005): the pair `LaunchSettings` starts it with, set again. Takes effect from the next message.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Permissions {
    pub approval_policy: ApprovalPolicy,
    pub sandbox: Sandbox,
}

impl Permissions {
    /// No sandbox goes only with no approvals, as at start: a provider has no posture that
    /// asks first but then runs unsandboxed.
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.sandbox == Sandbox::FullAccess && self.approval_policy != ApprovalPolicy::Never {
            return Err("Full access asks nothing: it goes only with the approval policy Never");
        }
        Ok(())
    }

    /// What `settings` would run with these permissions.
    pub fn apply_to(self, settings: &mut LaunchSettings) {
        settings.approval_policy = self.approval_policy;
        settings.sandbox = self.sandbox;
    }
}

/// Reasoning efforts both providers' CLIs accept, lowest first.
pub const TURN_EFFORTS: [&str; 5] = ["low", "medium", "high", "xhigh", "max"];
/// The model aliases `claude --model` takes, strongest first. Each names the newest model of its
/// family, as `/model` names it ("Fable 5.2"); a family Claude Code adds needs adding here.
pub const CLAUDE_MODEL_ALIASES: [&str; 4] = ["fable", "opus", "sonnet", "haiku"];
/// Longest model name a message may carry.
pub const MAX_MODEL_CHARS: usize = 64;

/// What the user picked in the chat for the next message: a model and a reasoning effort. A field
/// left `None` keeps what the conversation already uses. Permissions are not part of it: they
/// change with `Command::ConversationSetPermissions` (ADR 0005).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TurnChoice {
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub effort: Option<String>,
}

impl TurnChoice {
    /// Refuses anything that is not a plain model name or a known effort. The values reach a
    /// command line, so a name that could read as an option is refused too.
    pub fn validate(&self) -> Result<(), &'static str> {
        if let Some(model) = &self.model {
            let plain = |c: char| c.is_ascii_alphanumeric() || ".-_:/[]".contains(c);
            if model.is_empty()
                || model.len() > MAX_MODEL_CHARS
                || model.starts_with('-')
                || !model.chars().all(plain)
            {
                return Err("The model name is not valid");
            }
        }
        if let Some(effort) = &self.effort
            && !TURN_EFFORTS.contains(&effort.as_str())
        {
            return Err("The reasoning effort is not one the agents accept");
        }
        Ok(())
    }

    /// Nothing picked: the message goes out as it always did.
    pub fn is_empty(&self) -> bool {
        self.model.is_none() && self.effort.is_none()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum StartTarget {
    Create(LaunchSettings),
    Session {
        settings: LaunchSettings,
        thread_id: String,
    },
    Conversation {
        id: ConversationId,
        generation: u64,
    },
    /// A new conversation with the agent the daemon's own config names `agent` and runs over
    /// ACP. The daemon chooses the program; a client names only the agent and the folder.
    Acp { agent: String, cwd: PathBuf },
    /// The agent's own saved conversation `session` in `cwd`, run over ACP as `Acp` runs one and
    /// loaded by its id (`session/load`), which only an agent that says it can load one does; any
    /// other refuses the start. The client names only the agent, the folder and the id.
    AcpSession { agent: String, cwd: PathBuf, session: String },
    /// A new Claude Code or Codex conversation in `cwd` whose program and settings folder the
    /// daemon finds on its own machine. A client on another machine knows neither, so it names
    /// the provider, the folder and the posture, and never a program to run.
    Agent {
        provider: Provider,
        cwd: PathBuf,
        sandbox: Sandbox,
        approval_policy: ApprovalPolicy,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingStart {
    pub id: ConversationId,
    pub generation: u64,
    pub settings: LaunchSettings,
    pub thread_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Delivery {
    SubmissionUncertain,
    Acknowledged { turn_id: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Receipt {
    pub conversation: ConversationId,
    pub generation: u64,
    pub operation: u64,
    pub delivery: Delivery,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Operation {
    pub receipt: Receipt,
    pub digest: String,
}

/// How a conversation's agent is set up, as its own file says: for Claude, the permission mode and the model
/// answering. `None` for a field the file has not said (yet); never guessed.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SessionMeta {
    #[serde(default)]
    pub mode: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReadResult {
    pub conversation: ConversationId,
    pub generation: u64,
    pub status: crate::protocol::Status,
    pub receipt: Option<Receipt>,
    pub history: history::Page,
    pub error: Option<String>,
    /// The latest turn failed because nobody is signed in to its agent, or the sign-in is no longer
    /// good. False from a daemon that does not say; never read out of the error's words.
    #[serde(default)]
    pub signed_out: bool,
    pub checks: Vec<crate::protocol::CheckInfo>,
    pub approvals: Vec<ApprovalRequest>,
    /// The most recent approvals a person already answered, oldest first, so the answer
    /// survives a restart of the viewing app.
    #[serde(default)]
    pub answered_approvals: Vec<AnsweredApproval>,
    #[serde(default)]
    pub cancelling: bool,
    /// Messages sent while a turn was running, held by the daemon in order and delivered once
    /// each when the turn ends; the window may close and they are still delivered.
    #[serde(default)]
    pub queued: Vec<QueuedMessage>,
    /// The agent's mode and model from its own file, for a conversation that follows an agent in a pane.
    #[serde(default)]
    pub meta: Option<SessionMeta>,
}

/// A message waiting for the running turn to end.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueuedMessage {
    /// The sender's operation number, which names the message for `ConversationDequeue`.
    pub operation: u64,
    pub text: String,
    /// The agent it waited for stopped, so it never goes out by itself: a person sends it or takes it back.
    #[serde(default)]
    pub held: bool,
}

/// The answer to a send that was queued instead of delivered.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueuedReceipt {
    pub conversation: ConversationId,
    pub generation: u64,
    pub operation: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AnsweredApproval {
    pub request: ApprovalRequest,
    pub decision: ApprovalDecision,
    /// Unix milliseconds when the daemon relayed the answer to the provider.
    #[serde(default)]
    pub answered_at_ms: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConversationDiff {
    pub files: Vec<ConversationDiffFile>,
    pub additions: usize,
    pub deletions: usize,
    pub total_files: usize,
    pub truncated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConversationDiffFile {
    pub path: String,
    pub additions: usize,
    pub deletions: usize,
    pub patch: String,
    pub binary: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConversationFileEntry {
    pub name: String,
    pub is_directory: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApprovalRequest {
    pub request_id: ProviderRequestId,
    pub kind: ApprovalRequestKind,
    pub item_id: Option<String>,
    pub turn_id: Option<String>,
    pub command: Option<String>,
    pub reason: Option<String>,
    pub cwd: Option<PathBuf>,
    pub changes: Vec<FileChangePreview>,
    pub questions: Vec<UserInputQuestion>,
    #[serde(default)]
    pub permissions: Option<serde_json::Value>,
    pub choices: Vec<ApprovalDecision>,
    /// A command request the person may approve "always in this project". Absent from a peer that
    /// predates it, which then offers no such choice.
    #[serde(default)]
    pub can_remember: bool,
    /// The provider's own name for each of `choices`, in the same order, for a provider that
    /// names its options. They pair with `choices` only while the two are as long as each
    /// other; empty from a provider that names none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub choice_labels: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileChangePreview {
    pub path: String,
    pub kind: String,
    pub diff: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UserInputQuestion {
    pub id: String,
    pub header: String,
    pub question: String,
    pub is_other: bool,
    pub is_secret: bool,
    pub options: Vec<UserInputOption>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UserInputOption {
    pub label: String,
    pub description: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ApprovalRequestKind {
    Command,
    FileChange,
    Permission,
    UserInput,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ApprovalDecision {
    Accept,
    AcceptForSession,
    Decline,
    Cancel,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ProviderRequestId {
    Integer(i64),
    Text(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ConversationId(pub u64);

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Provider {
    #[default]
    Codex,
    Claude,
    Gemini,
    /// An agent with no adapter of its own, run over the Agent Client Protocol. Which agent is
    /// in the conversation's `agent`.
    Acp,
}

impl Provider {
    /// The providers that are one agent each, and so can be told from a pane's agent name.
    pub const ALL: [Provider; 3] = [Provider::Codex, Provider::Claude, Provider::Gemini];

    /// The agent's command, which is also its name in a terminal pane. For [`Provider::Acp`]
    /// it is the protocol's name: the agent's own is in the conversation's `agent`.
    pub fn agent_name(self) -> &'static str {
        match self {
            Provider::Codex => "codex",
            Provider::Claude => "claude",
            Provider::Gemini => "gemini",
            Provider::Acp => "acp",
        }
    }

    /// The agent's name as a person reads it: the provider's, or for [`Provider::Acp`] the
    /// conversation's own `agent`.
    pub fn agent_label(self, agent: Option<&str>) -> String {
        match (self, agent) {
            (Provider::Codex, _) => "Codex".into(),
            (Provider::Claude, _) => "Claude".into(),
            (Provider::Gemini, _) => "Gemini".into(),
            (Provider::Acp, Some(agent)) => agent.into(),
            (Provider::Acp, None) => "Agent".into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NativeBinding {
    pub provider: Provider,
    pub session_id: String,
    pub account: Option<String>,
    pub profile: Option<String>,
    pub config_root: PathBuf,
    pub executable: PathBuf,
    pub cwd: PathBuf,
    pub worktree: Option<PathBuf>,
    /// The `[[agents]]` entry an ACP conversation runs. Set for [`Provider::Acp`] only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ExecutionKind {
    Native,
    #[default]
    Structured,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RecoveryState {
    Stopped,
    Running,
    Transferring,
    RecoveryRequired,
    /// A value a newer peer sent that this build does not know (`crate::protocol::UNKNOWN_VALUES_READ_SINCE`).
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Conversation {
    pub id: ConversationId,
    pub binding: NativeBinding,
    pub execution: ExecutionKind,
    pub generation: u64,
    pub state: RecoveryState,
    #[serde(default)]
    pub settings: Option<LaunchSettings>,
    #[serde(default)]
    pub awaiting_first_user_message: bool,
    /// The name you gave it, shared by every client (None: each client words it itself).
    #[serde(default)]
    pub title: Option<String>,
    /// Put away: hidden from the lists, still running and still in the daemon.
    #[serde(default)]
    pub archived: bool,
    /// Where its worktree came from, when it runs in one: lets a send make the folder again.
    #[serde(default)]
    pub worktree_origin: Option<WorktreeOrigin>,
}

/// A chat's linked worktree: enough to make its folder again from the branch when the folder
/// has been deleted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorktreeOrigin {
    /// The repository's main checkout.
    pub main: PathBuf,
    /// The worktree's folder (its top, which may be above the chat's working directory).
    pub folder: PathBuf,
    pub branch: String,
}

/// Longest name a conversation may carry.
pub const MAX_TITLE_CHARS: usize = 80;

/// A name as it is stored: no control characters, trimmed, at most [`MAX_TITLE_CHARS`] long.
/// Nothing left means "no name".
pub fn clean_title(raw: &str) -> Option<String> {
    let text: String = raw.chars().filter(|c| !c.is_control()).collect();
    let text: String = text.trim().chars().take(MAX_TITLE_CHARS).collect();
    let text = text.trim_end().to_string();
    (!text.is_empty()).then_some(text)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IdentityError {
    IncompleteBinding,
    DuplicateId,
    DuplicateNativeSession,
    GenerationExhausted,
    InvalidOperation,
}

impl Conversation {
    /// Where its agent works: its worktree when it has one.
    pub fn working_folder(&self) -> &std::path::Path {
        self.binding.worktree.as_deref().unwrap_or(&self.binding.cwd)
    }

    /// Fence a writer that was running when the daemon went away. Returns whether this record
    /// was one: its generation moved and it now needs recovery.
    pub fn recover(&mut self) -> Result<bool, IdentityError> {
        if matches!(
            self.state,
            RecoveryState::Running | RecoveryState::Transferring
        ) {
            self.generation = self
                .generation
                .checked_add(1)
                .ok_or(IdentityError::GenerationExhausted)?;
            self.state = RecoveryState::RecoveryRequired;
            return Ok(true);
        }
        Ok(false)
    }
}

fn exact_path(path: &Path) -> bool {
    path.is_absolute()
        && !path
            .components()
            .any(|part| matches!(part, Component::ParentDir | Component::CurDir))
}

fn identity_text(text: &str) -> bool {
    !text.trim().is_empty() && !text.chars().any(char::is_control)
}

pub fn validate_settings(settings: &LaunchSettings) -> Result<(), IdentityError> {
    if ![&settings.config_root, &settings.executable, &settings.cwd]
        .into_iter()
        .all(|p| exact_path(p))
        || settings.model.as_deref().is_some_and(|s| !identity_text(s))
        || settings
            .model_provider
            .as_deref()
            .is_some_and(|s| !identity_text(s))
        || !agent_fits(settings.provider, settings.agent.as_deref())
    {
        return Err(IdentityError::IncompleteBinding);
    }
    Ok(())
}

/// An ACP conversation names its agent, and no other conversation names one.
fn agent_fits(provider: Provider, agent: Option<&str>) -> bool {
    match (provider, agent) {
        (Provider::Acp, Some(agent)) => acp_agent_name(agent),
        (Provider::Acp, None) => false,
        (_, agent) => agent.is_none(),
    }
}

pub fn validate_metadata(
    records: &[Conversation],
    pending: &[PendingStart],
    operations: &[Operation],
) -> Result<(), IdentityError> {
    validate_registry(records)?;
    for (index, start) in pending.iter().enumerate() {
        validate_settings(&start.settings)?;
        if start.id.0 == 0
            || start.generation == 0
            || start
                .thread_id
                .as_deref()
                .is_some_and(|s| !identity_text(s))
        {
            return Err(IdentityError::IncompleteBinding);
        }
        if records.iter().any(|c| c.id == start.id)
            || pending[..index].iter().any(|p| p.id == start.id)
        {
            return Err(IdentityError::DuplicateId);
        }
    }
    for (index, operation) in operations.iter().enumerate() {
        let r = &operation.receipt;
        if r.operation == 0
            || r.generation == 0
            || !records
                .iter()
                .any(|c| c.id == r.conversation && c.generation >= r.generation)
            || operation.digest.len() != 64
            || !operation.digest.bytes().all(|b| b.is_ascii_hexdigit())
            || matches!(&r.delivery,Delivery::Acknowledged {turn_id} if !identity_text(turn_id))
            || operations[..index]
                .iter()
                .any(|o| o.receipt.conversation == r.conversation)
        {
            return Err(IdentityError::InvalidOperation);
        }
    }
    Ok(())
}

pub fn validate_registry(records: &[Conversation]) -> Result<(), IdentityError> {
    for (index, record) in records.iter().enumerate() {
        let binding = &record.binding;
        if let Some(settings) = &record.settings {
            validate_settings(settings)?;
            if settings.config_root != binding.config_root
                || settings.executable != binding.executable
                || settings.cwd != binding.cwd
                || settings.provider != binding.provider
                || settings.agent != binding.agent
            {
                return Err(IdentityError::IncompleteBinding);
            }
        }
        if record.id.0 == 0
            || record.generation == 0
            || !identity_text(&binding.session_id)
            || binding
                .account
                .as_deref()
                .is_some_and(|s| !identity_text(s))
            || binding
                .profile
                .as_deref()
                .is_some_and(|s| !identity_text(s))
            || ![&binding.config_root, &binding.executable, &binding.cwd]
                .into_iter()
                .all(|p| exact_path(p))
            || binding.worktree.as_deref().is_some_and(|p| !exact_path(p))
            || !agent_fits(binding.provider, binding.agent.as_deref())
            || record
                .worktree_origin
                .as_ref()
                .is_some_and(|o| {
                    !exact_path(&o.main)
                        || !exact_path(&o.folder)
                        || o.branch.trim().is_empty()
                        // A worktree is never its own repository or one of its parents.
                        || o.main.starts_with(&o.folder)
                })
        {
            return Err(IdentityError::IncompleteBinding);
        }
        for other in &records[..index] {
            if record.id == other.id {
                return Err(IdentityError::DuplicateId);
            }
            // A different cwd or executable does not make a second writer safe.
            if binding.provider == other.binding.provider
                && binding.session_id == other.binding.session_id
                && binding.config_root == other.binding.config_root
            {
                return Err(IdentityError::DuplicateNativeSession);
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod turn_choice_tests {
    use super::TurnChoice;

    fn choice(model: Option<&str>, effort: Option<&str>) -> TurnChoice {
        TurnChoice { model: model.map(str::to_owned), effort: effort.map(str::to_owned) }
    }

    #[test]
    fn plain_models_and_known_efforts_pass_and_anything_that_could_read_as_an_option_is_refused() {
        assert!(choice(Some("opus"), Some("max")).validate().is_ok());
        assert!(choice(Some("claude-sonnet-4.5[1m]"), None).validate().is_ok());
        assert!(choice(None, None).is_empty());
        for model in ["", "--dangerously-skip-permissions", "a b", "a\nb", &"x".repeat(65)] {
            assert!(choice(Some(model), None).validate().is_err(), "{model:?}");
        }
        assert!(choice(None, Some("ultra-extreme")).validate().is_err());
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn conversation() -> Conversation {
        Conversation {
            id: ConversationId(1),
            binding: NativeBinding {
                agent: None,
                provider: Provider::Codex,
                session_id: "exact-session".into(),
                account: Some("work".into()),
                profile: Some("native-profile".into()),
                config_root: std::env::temp_dir().join("synthetic-config"),
                executable: std::env::temp_dir().join("synthetic-codex.exe"),
                cwd: std::env::temp_dir().join("synthetic-repo"),
                worktree: Some(std::env::temp_dir().join("synthetic-tree")),
            },
            execution: ExecutionKind::Structured,
            generation: 7,
            state: RecoveryState::Stopped,
            settings: None,
            awaiting_first_user_message: false,
            title: None,
            archived: false,
            worktree_origin: None,
        }
    }

    #[test]
    fn exact_identity_survives_round_trip_without_a_pane() {
        let c = conversation();
        let back: Conversation = serde_json::from_str(&serde_json::to_string(&c).unwrap()).unwrap();
        assert_eq!(back, c);
        assert!(validate_registry(&[back]).is_ok());

        let mut c = conversation();
        c.worktree_origin = Some(WorktreeOrigin {
            main: std::env::temp_dir().join("main"),
            folder: std::env::temp_dir().join("tree"),
            branch: "task".into(),
        });
        let back: Conversation = serde_json::from_str(&serde_json::to_string(&c).unwrap()).unwrap();
        assert_eq!(back, c);
        assert!(validate_registry(&[back]).is_ok());
    }

    /// Every field added to a saved conversation after the first is defaulted, so an older
    /// registry still loads: not waiting, no worktree origin, no title, not archived.
    #[test]
    fn a_saved_conversation_from_before_the_newer_fields_still_loads() {
        let mut old = serde_json::to_value(conversation()).unwrap();
        let map = old.as_object_mut().unwrap();
        for field in ["awaiting_first_user_message", "worktree_origin", "title", "archived"] {
            map.remove(field).expect(field);
        }
        let old: Conversation = serde_json::from_value(old).unwrap();
        assert!(!old.awaiting_first_user_message);
        assert_eq!((old.worktree_origin, old.title), (None, None));
        assert!(!old.archived);
    }

    #[test]
    fn a_worktree_origin_must_be_exact_and_apart_from_its_main_checkout() {
        let tmp = std::env::temp_dir();
        let origin = |main: PathBuf, folder: PathBuf, branch: &str| {
            let mut c = conversation();
            c.worktree_origin = Some(WorktreeOrigin { main, folder, branch: branch.into() });
            validate_registry(&[c])
        };
        let main = tmp.join("main");
        assert!(origin(main.clone(), tmp.join("tree"), "task").is_ok());
        assert!(origin(main.clone(), main.clone(), "task").is_err(), "the folder is the main checkout");
        assert!(origin(main.clone(), tmp.clone(), "task").is_err(), "the folder is above the main checkout");
        assert!(origin(PathBuf::from("main"), tmp.join("tree"), "task").is_err(), "relative main");
        assert!(origin(main.clone(), PathBuf::from("tree"), "task").is_err(), "relative folder");
        assert!(origin(main.clone(), tmp.join("tree"), "").is_err(), "no branch");
        assert!(origin(main, tmp.join("tree"), "  ").is_err(), "a blank branch");
    }

    #[test]
    fn a_peer_that_predates_gemini_still_reads_the_providers_it_knew() {
        for (wire, provider) in [("\"Codex\"", Provider::Codex), ("\"Claude\"", Provider::Claude)] {
            assert_eq!(serde_json::from_str::<Provider>(wire).unwrap(), provider);
        }
        assert_eq!(serde_json::to_string(&Provider::Gemini).unwrap(), "\"Gemini\"");
        assert_eq!(serde_json::from_str::<Provider>("\"Gemini\"").unwrap(), Provider::Gemini);
    }

    #[test]
    fn legacy_launch_settings_default_to_codex() {
        let settings = LaunchSettings {
            agent: None,
            provider: Provider::Claude,
            executable: std::env::temp_dir().join("synthetic-claude.exe"),
            config_root: std::env::temp_dir().join("synthetic-claude-config"),
            cwd: std::env::temp_dir().join("synthetic-repo"),
            model: None,
            model_provider: None,
            approval_policy: ApprovalPolicy::OnRequest,
            sandbox: Sandbox::ReadOnly,
        };
        let mut legacy = serde_json::to_value(settings).unwrap();
        legacy.as_object_mut().unwrap().remove("provider");
        let decoded: LaunchSettings = serde_json::from_value(legacy).unwrap();
        assert_eq!(decoded.provider, Provider::Codex);
    }

    fn acp_settings(agent: Option<&str>) -> LaunchSettings {
        let base = conversation().binding;
        LaunchSettings {
            provider: Provider::Acp,
            executable: base.executable,
            config_root: base.config_root,
            cwd: base.cwd,
            model: None,
            model_provider: None,
            approval_policy: ApprovalPolicy::OnRequest,
            sandbox: Sandbox::ReadOnly,
            agent: agent.map(str::to_owned),
        }
    }

    #[test]
    fn an_acp_conversation_must_name_its_agent_and_no_other_may() {
        let named_codex = LaunchSettings { provider: Provider::Codex, ..acp_settings(Some("gemini")) };

        assert_eq!(validate_settings(&acp_settings(Some("gemini"))), Ok(()));
        assert_eq!(validate_settings(&acp_settings(None)), Err(IdentityError::IncompleteBinding));
        assert_eq!(validate_settings(&acp_settings(Some("Gemini CLI"))), Err(IdentityError::IncompleteBinding));
        assert_eq!(validate_settings(&named_codex), Err(IdentityError::IncompleteBinding));
    }

    #[test]
    fn a_saved_acp_conversation_keeps_its_agent_and_one_without_it_is_refused() {
        let mut saved = conversation();
        saved.binding.provider = Provider::Acp;
        saved.binding.agent = Some("gemini".into());
        saved.settings = Some(LaunchSettings { cwd: saved.binding.cwd.clone(), ..acp_settings(Some("gemini")) });
        let mut unnamed = saved.clone();
        unnamed.binding.agent = None;
        unnamed.settings = None;
        let mut other_agent = saved.clone();
        other_agent.binding.agent = Some("opencode".into());

        let read: Conversation = serde_json::from_value(serde_json::to_value(&saved).unwrap()).unwrap();

        assert_eq!(read.binding.agent.as_deref(), Some("gemini"));
        assert_eq!(validate_registry(&[saved]), Ok(()));
        assert_eq!(validate_registry(&[unnamed]), Err(IdentityError::IncompleteBinding));
        assert_eq!(validate_registry(&[other_agent]), Err(IdentityError::IncompleteBinding));
    }

    #[test]
    fn an_approval_from_before_option_names_reads_with_none_and_writes_as_it_did() {
        let old = serde_json::json!({
            "request_id": 4, "kind": "Command", "item_id": null, "turn_id": null, "command": "ls",
            "reason": null, "cwd": null, "changes": [], "questions": [], "choices": ["Accept", "Decline"]
        });

        let read: ApprovalRequest = serde_json::from_value(old).unwrap();
        let named = ApprovalRequest { choice_labels: vec!["Allow".into(), "Reject".into()], ..read.clone() };

        assert!(read.choice_labels.is_empty());
        assert!(serde_json::to_value(&read).unwrap().get("choice_labels").is_none());
        assert_eq!(serde_json::to_value(&named).unwrap()["choice_labels"], serde_json::json!(["Allow", "Reject"]));
    }

    #[test]
    fn an_agent_name_is_short_lowercase_and_free_of_spaces() {
        assert!(acp_agent_name("gemini") && acp_agent_name("open-code_2"));
        assert!(!acp_agent_name("") && !acp_agent_name("Gemini") && !acp_agent_name("a b"));
        assert!(!acp_agent_name(&"a".repeat(ACP_AGENT_NAME_MAX + 1)));
    }

    #[test]
    fn interrupted_writers_are_fenced_on_restart() {
        for state in [RecoveryState::Running, RecoveryState::Transferring] {
            let mut c = conversation();
            c.state = state;
            c.recover().unwrap();
            assert_eq!(
                (c.generation, c.state),
                (8, RecoveryState::RecoveryRequired)
            );
            c.recover().unwrap();
            assert_eq!(c.generation, 8);
        }
    }

    #[test]
    fn ambiguous_or_incomplete_bindings_are_refused() {
        let c = conversation();
        assert_eq!(
            validate_registry(&[c.clone(), c.clone()]),
            Err(IdentityError::DuplicateId)
        );
        let mut duplicate = c.clone();
        duplicate.id = ConversationId(2);
        duplicate.binding.cwd.push("elsewhere");
        assert_eq!(
            validate_registry(&[c.clone(), duplicate]),
            Err(IdentityError::DuplicateNativeSession)
        );
        let mut incomplete = c.clone();
        incomplete.binding.executable = "codex".into();
        assert_eq!(
            validate_registry(&[incomplete]),
            Err(IdentityError::IncompleteBinding)
        );
        // Launch settings must match the recorded provider.
        let mut mismatched = c;
        mismatched.settings = Some(LaunchSettings {
            agent: None,
            provider: Provider::Claude,
            executable: mismatched.binding.executable.clone(),
            config_root: mismatched.binding.config_root.clone(),
            cwd: mismatched.binding.cwd.clone(),
            model: None,
            model_provider: None,
            approval_policy: ApprovalPolicy::OnRequest,
            sandbox: Sandbox::ReadOnly,
        });
        assert_eq!(
            validate_registry(&[mismatched]),
            Err(IdentityError::IncompleteBinding)
        );
    }

    #[test]
    fn exhausted_generations_never_wrap() {
        let mut c = conversation();
        c.generation = u64::MAX;
        c.state = RecoveryState::Transferring;
        assert_eq!(c.recover(), Err(IdentityError::GenerationExhausted));
        assert_eq!(c.generation, u64::MAX);
    }
}

#[cfg(test)]
mod title_tests {
    use super::*;

    #[test]
    fn a_title_is_trimmed_stripped_of_control_characters_and_capped() {
        assert_eq!(clean_title("  Fix login \n").as_deref(), Some("Fix login"));
        assert_eq!(clean_title("a\u{7}b").as_deref(), Some("ab"));
        assert_eq!(clean_title(" \t "), None);
        assert_eq!(clean_title(""), None);
        let long = "x".repeat(MAX_TITLE_CHARS + 20);
        assert_eq!(clean_title(&long).unwrap().chars().count(), MAX_TITLE_CHARS);
    }
}
