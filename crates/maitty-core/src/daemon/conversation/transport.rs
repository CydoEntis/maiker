use super::process::OwnedChild;
use crate::conversation::{
    Conversation, LaunchSettings, PendingStart, Provider, validate_registry,
};
use anyhow::{Context, Result, bail};
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;
use tokio::io::AsyncReadExt;
use tokio_util::codec::{FramedRead, FramedWrite, LinesCodec};

/// The longest line written to a provider.
pub(super) const MAX_FRAME_BYTES: usize = 8 * 1024 * 1024;
const MAX_PREFLIGHT_BYTES: usize = 8 * 1024 * 1024;
const PREFLIGHT_TIMEOUT: Duration = Duration::from_secs(60);
pub(super) const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(30);
const INITIALIZE_ID: i64 = 1;
pub(super) const CONFIG_READ_ID: i64 = 2;
const MAX_STARTUP_NOTIFICATIONS: usize = 8;

// The caller supplies the effective environment; values can contain credentials.
// Deliberately no Debug/Serialize implementation for launch configuration.
pub(crate) struct Launch {
    pub(super) identity: LaunchIdentity,
    pub(crate) environment: Vec<(OsString, OsString)>,
    /// The arguments the daemon's config gives the program, for an agent whose program is the
    /// config's to name. Empty for every other.
    pub(crate) arguments: Vec<OsString>,
    /// The Claude Code or Codex version this chat was admitted on without it being one the adapter
    /// was run against; `None` for a tested version and for every other provider.
    pub(super) untested_cli: Option<String>,
    #[cfg(test)]
    pub(super) failure_point: Option<FailurePoint>,
}

pub(super) enum LaunchIdentity {
    Existing(Box<Conversation>),
    Pending(Box<PendingStart>),
}

impl Launch {
    pub(super) fn id(&self) -> crate::conversation::ConversationId {
        match &self.identity {
            LaunchIdentity::Existing(c) => c.id,
            LaunchIdentity::Pending(p) => p.id,
        }
    }
    pub(super) fn generation(&self) -> u64 {
        match &self.identity {
            LaunchIdentity::Existing(c) => c.generation,
            LaunchIdentity::Pending(p) => p.generation,
        }
    }
    pub(super) fn settings(&self) -> Option<&LaunchSettings> {
        match &self.identity {
            LaunchIdentity::Existing(c) => c.settings.as_ref(),
            LaunchIdentity::Pending(p) => Some(&p.settings),
        }
    }
    pub(super) fn provider(&self) -> Provider {
        self.settings().map_or_else(
            || match &self.identity {
                LaunchIdentity::Existing(conversation) => conversation.binding.provider,
                LaunchIdentity::Pending(_) => Provider::default(),
            },
            |settings| settings.provider,
        )
    }
    pub(super) fn paths(&self) -> (&Path, &Path, &Path) {
        match &self.identity {
            LaunchIdentity::Existing(c) => (
                &c.binding.config_root,
                &c.binding.executable,
                &c.binding.cwd,
            ),
            LaunchIdentity::Pending(p) => (
                &p.settings.config_root,
                &p.settings.executable,
                &p.settings.cwd,
            ),
        }
    }
}

pub(super) struct StartupFailure {
    pub(super) error: anyhow::Error,
    pub(super) process: Option<Box<OwnedChild>>,
    pub(super) reaped: bool,
}

impl From<anyhow::Error> for StartupFailure {
    fn from(error: anyhow::Error) -> Self {
        Self {
            error,
            process: None,
            reaped: true,
        }
    }
}

impl StartupFailure {
    pub(super) fn spawn(error: super::process::SpawnFailure, context: &'static str) -> Self {
        Self {
            error: anyhow::Error::new(error.error).context(context),
            process: error.process,
            reaped: error.reaped,
        }
    }

    pub(super) async fn dispose(mut process: OwnedChild, error: anyhow::Error) -> Self {
        match process.stop().await {
            Ok(_) => error.into(),
            Err(cleanup) => Self {
                error: error.context(format!("Provider cleanup failed: {cleanup}")),
                process: Some(Box::new(process)),
                reaped: false,
            },
        }
    }
}

#[cfg(test)]
#[derive(PartialEq, Eq)]
pub(super) enum FailurePoint {
    PreflightDisposal,
    RuntimeDisposal,
}

impl Launch {
    pub(super) async fn validate(self) -> Result<Self> {
        let mut launch = self.validate_binding().await?;
        if launch.provider() == Provider::Claude {
            let (config_root, executable, cwd) = launch.paths();
            let tag = super::claude::probe_cli(executable, cwd, config_root, &launch.environment).await?;
            if let maitty_provider_claude::CliTag::Untested(version) = tag {
                tracing::warn!("Claude Code {version} was not run against this adapter; the chat starts on what its help lists");
                launch.untested_cli = Some(version);
            }
        }
        Ok(launch)
    }

    /// `validate`, then the checks that run the provider's own binary, so a start that cannot work
    /// is refused before it has a conversation. Codex's is the schema preflight that `connect`
    /// repeats from its cache.
    pub(super) async fn admit(self) -> Result<Self> {
        let mut launch = self.validate().await?;
        if launch.provider() == Provider::Codex {
            let preflight = launch.preflight().await.map_err(|failure| failure.error)?;
            if let Some(version) = &preflight.untested {
                tracing::warn!("Codex {version} was not run against this adapter; the chat starts on what its schema declares");
            }
            launch.untested_cli = preflight.untested;
        }
        Ok(launch)
    }

    async fn validate_binding(mut self) -> Result<Self> {
        tokio::task::spawn_blocking(move || {
            let provider = self.provider();
            // An agent whose chat is only read from its terminal's transcript (follow.rs) has no runtime to start.
            let Some(structured) = &crate::daemon::providers::adapter(provider).structured else {
                bail!("{} has no structured chat runtime", provider.agent_name());
            };
            if let LaunchIdentity::Existing(c) = &self.identity {
                validate_registry(std::slice::from_ref(c)).map_err(|_| anyhow::anyhow!("Invalid structured conversation binding"))?;
                if c.binding.provider != provider || c.binding.profile.is_some() {
                    bail!("Unsupported provider binding: profile-v2 and native profile configuration have no verified structured-chat mapping");
                }
            }
            // A chat in a worktree whose folder was deleted gets it back from its branch.
            if let LaunchIdentity::Existing(c) = &self.identity
                && let Some(origin) = &c.worktree_origin
                && !c.binding.cwd.is_dir()
                && crate::daemon::clean_path(c.binding.cwd.clone())
                    .starts_with(crate::daemon::clean_path(origin.folder.clone()))
            {
                crate::daemon::worktrees::recreate_worktree(&origin.main, &origin.folder, &origin.branch)?;
                if !c.binding.cwd.is_dir() {
                    bail!(
                        "The worktree for branch `{}` is back, but the folder {} this chat ran in is not in it",
                        origin.branch,
                        c.binding.cwd.display()
                    );
                }
            }
            let (config_root, executable, cwd) = self.paths();
            for path in [config_root, cwd] {
                if !path.is_absolute() { bail!("Provider binding requires absolute paths"); }
                if !path.is_dir() { bail!("Provider binding requires existing configuration and working directories"); }
            }
            if !executable.is_absolute() || !executable.is_file() { bail!("Selected provider executable does not exist at an absolute path"); }
            let home = std::fs::canonicalize(config_root).context("Resolve selected provider configuration root")?;
            let executable = crate::daemon::clean_path(
                crate::proc::resolve_executable_path(executable)
                    .context("Resolve selected provider executable")?,
            );
            let cwd=crate::daemon::clean_path(std::fs::canonicalize(cwd).context("Resolve selected provider working directory")?);
            for (key, value) in &self.environment {
                if key.is_empty() || key.to_string_lossy().contains(['=', '\0']) || value.to_string_lossy().contains('\0') {
                    bail!("Invalid effective provider environment");
                }
                if structured.config_variable.is_some_and(|variable| key.to_string_lossy().eq_ignore_ascii_case(variable))
                    && std::fs::canonicalize(Path::new(value)).ok().as_ref() != Some(&home) {
                    bail!("Effective environment disagrees with selected provider configuration root");
                }
            }
            let home=crate::daemon::clean_path(home);
            match &mut self.identity {
                LaunchIdentity::Pending(p)=>{p.settings.config_root=home;p.settings.executable=executable;p.settings.cwd=cwd;}
                LaunchIdentity::Existing(c)=>{
                    c.binding.config_root=home.clone();c.binding.executable=executable.clone();c.binding.cwd=cwd.clone();
                    if let Some(settings)=c.settings.as_mut() {settings.config_root=home;settings.executable=executable;settings.cwd=cwd;}
                }
            }
            Ok(self)
        }).await.context("Validate Codex launch binding in background")?
    }

    fn command(&self, home: &Path) -> Command {
        let (_, executable, cwd) = self.paths();
        let mut command = Command::new(executable);
        command
            .env_clear()
            .envs(
                self.environment
                    .iter()
                    .filter(|(key, _)| {
                        !crate::ipc::is_identity_env(&key.to_string_lossy())
                    })
                    .cloned(),
            )
            .env("CODEX_HOME", home)
            .current_dir(cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        crate::proc::quiet(&mut command);
        command
    }

    pub(super) async fn connect(
        &self,
        identity: &crate::protocol::StructuredIdentity,
    ) -> Result<Connection, StartupFailure> {
        let turn_steer = self.preflight().await?.turn_steer;
        let mut command = self.command(self.paths().0);
        identify(&mut command, identity);
        command.arg("app-server").args(["--listen", "stdio://"]);
        let mut process = OwnedChild::spawn(command)
            .await
            .map_err(|error| StartupFailure::spawn(error, "Launch selected Codex app-server"))?;
        let (Some(stdin), Some(stdout), Some(stderr)) = (
            process.child.stdin.take(),
            process.child.stdout.take(),
            process.child.stderr.take(),
        ) else {
            return Err(StartupFailure::dispose(
                process,
                anyhow::anyhow!("Codex app-server pipe missing"),
            )
            .await);
        };
        let said = super::agent_stderr::Tail::default();
        let stderr_task = tokio::spawn(said.clone().drain(stderr));
        Ok(Connection {
            process,
            input: FramedWrite::new(stdin, LinesCodec::new_with_max_length(MAX_FRAME_BYTES)),
            output: FramedRead::new(
                stdout,
                LinesCodec::new_with_max_length(maitty_provider::MAX_OUTPUT_FRAME_BYTES),
            ),
            stderr_task: Some(stderr_task),
            said,
            turn_steer,
        })
    }

    /// Checks the selected Codex against its own generated schema, whatever its version, and says
    /// whether the schema declares `turn/steer`.
    async fn preflight(&self) -> Result<Preflight, StartupFailure> {
        let directory = PreflightDirectory::create().await?;
        // Removed here on every outcome, a failed check too: `Drop` is only the fallback for a
        // cancelled one, and its background removal may never run once the runtime stops.
        let checked = self.preflight_in(&directory).await;
        // A folder something still holds (a virus scanner on Windows) is no reason the agent cannot start.
        if let Err(error) = directory.remove().await {
            tracing::warn!("the Codex check's folder stays behind: {error:#}");
        }
        checked
    }

    async fn preflight_in(&self, directory: &PreflightDirectory) -> Result<Preflight, StartupFailure> {
        let home = directory.0.join("home");
        let schema = directory.0.join("schema");
        let mut version = self.command(&home);
        version.arg("--version");
        let version = self.run_preflight(version).await?;
        let version = std::str::from_utf8(&version)
            .context("Codex version is not UTF-8")?
            .trim();
        let version = maitty_provider_codex::version_number(version).map_err(anyhow::Error::msg)?;
        tracing::info!("the chat's agent is Codex {}", super::agent_stderr::one_line(version));
        // A passed check holds for this path and version, so the slow schema
        // generation is not repeated for every conversation. A changed version
        // is a different key and is checked in full.
        let key = (self.paths().1.to_path_buf(), version.to_owned());
        if let Some(passed) = preflight_already_passed(&key) {
            return Ok(passed);
        }
        let mut generate = self.command(&home);
        generate
            .args(["app-server", "generate-json-schema", "--out"])
            .arg(&schema);
        self.run_preflight(generate).await?;
        let inventory = tokio::task::spawn_blocking(move || -> Result<String> {
            let read = |name: &str| -> Result<Value> {
                let path = schema.join(name);
                if std::fs::metadata(&path).context("Inspect generated Codex schema")?.len() > MAX_PREFLIGHT_BYTES as u64 {
                    bail!("Generated Codex schema exceeds size limit");
                }
                let bytes = std::fs::read(path).context("Read generated Codex schema")?;
                serde_json::from_slice(&bytes).map_err(|_| anyhow::anyhow!("Invalid generated Codex schema"))
            };
            Ok(json!({"clientRequests": read("ClientRequest.json")?, "serverRequests": read("ServerRequest.json")?}).to_string())
        }).await.context("Read Codex schema in background")??;
        let tag = maitty_provider_codex::check_compatibility(version, &inventory)
            .map_err(anyhow::Error::new)?;
        let untested = match tag {
            maitty_provider_codex::CodexTag::Tested => None,
            maitty_provider_codex::CodexTag::Untested(version) => Some(version),
        };
        let passed = Preflight { turn_steer: maitty_provider_codex::supports_turn_steer(&inventory), untested };
        remember_preflight_passed(key, passed.clone());
        Ok(passed)
    }
}

/// What a passed Codex preflight found out.
#[derive(Clone)]
struct Preflight {
    /// Whether the schema declares `turn/steer`.
    turn_steer: bool,
    /// The version, when the adapter was not run against it.
    untested: Option<String>,
}

type PreflightKey = (PathBuf, String);

/// The executables whose preflight passed, each with what it found.
fn passed_preflights()
-> &'static std::sync::Mutex<std::collections::HashMap<PreflightKey, Preflight>> {
    static PASSED: std::sync::OnceLock<
        std::sync::Mutex<std::collections::HashMap<PreflightKey, Preflight>>,
    > = std::sync::OnceLock::new();
    PASSED.get_or_init(Default::default)
}

fn preflight_already_passed(key: &PreflightKey) -> Option<Preflight> {
    passed_preflights()
        .lock()
        .ok()
        .and_then(|passed| passed.get(key).cloned())
}

fn remember_preflight_passed(key: PreflightKey, preflight: Preflight) {
    // A poisoned lock only means the next start repeats the full check.
    if let Ok(mut passed) = passed_preflights().lock() {
        passed.insert(key, preflight);
    }
}

#[cfg(test)]
mod preflight_cache_tests {
    use super::*;

    #[test]
    fn a_passed_binary_and_version_is_remembered_but_a_new_version_is_not() {
        let path = PathBuf::from("codex-for-cache-test");
        assert!(preflight_already_passed(&(path.clone(), "9.9.9".into())).is_none());
        remember_preflight_passed((path.clone(), "9.9.9".into()), Preflight { turn_steer: true, untested: Some("9.9.9".into()) });
        let remembered = preflight_already_passed(&(path.clone(), "9.9.9".into())).unwrap();
        assert!(remembered.turn_steer && remembered.untested.as_deref() == Some("9.9.9"));
        assert!(preflight_already_passed(&(path, "9.9.10".into())).is_none());
    }
}

struct PreflightDirectory(PathBuf);
impl PreflightDirectory {
    async fn create() -> Result<Self> {
        tokio::task::spawn_blocking(|| -> Result<Self> {
            let mut entropy = [0_u8; 16];
            getrandom::fill(&mut entropy)
                .map_err(|error| anyhow::anyhow!("Allocate Codex preflight identity: {error}"))?;
            let suffix: String = entropy.iter().map(|n| format!("{n:02x}")).collect();
            let path = std::env::temp_dir().join(format!(
                "{}-codex-preflight-{suffix}",
                crate::brand::APP_COMMAND
            ));
            std::fs::create_dir(&path).context("Create isolated Codex preflight folder")?;
            let directory = Self(path);
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(&directory.0, std::fs::Permissions::from_mode(0o700))?;
            }
            std::fs::create_dir(directory.0.join("home"))?;
            Ok(directory)
        })
        .await
        .context("Prepare Codex preflight in background")?
    }

    async fn remove(self) -> Result<()> {
        let path = self.0.clone();
        tokio::task::spawn_blocking(move || std::fs::remove_dir_all(path))
            .await
            .context("Clean up Codex preflight in background")?
            .context("Clean up isolated Codex preflight")
    }
}
impl Drop for PreflightDirectory {
    fn drop(&mut self) {
        // Only a cancelled check gets here with the folder still there. Removed at once: a
        // removal handed to the runtime never runs once the runtime stops, which left the
        // folder behind. It holds a few small files, so this is quick.
        if let Err(error) = std::fs::remove_dir_all(&self.0)
            && error.kind() != std::io::ErrorKind::NotFound
        {
            tracing::warn!(%error, "Cannot clean Codex preflight folder");
        }
    }
}

/// Tells the provider process `command` starts which chat it is, so the tools it runs (`mcp`)
/// reach the daemon as that chat's runtime and not as a person (ADR 0016).
pub(super) fn identify(command: &mut Command, identity: &crate::protocol::StructuredIdentity) {
    let [id, generation, connection, token] = crate::ipc::STRUCTURED_KEYS;
    for (key, value) in [
        (id, identity.conversation.0.to_string()),
        (generation, identity.generation.to_string()),
        (connection, identity.connection.to_string()),
        (token, identity.token.clone()),
    ] {
        for name in maitty_shared::brand::env_names(key) {
            command.env(name, &value);
        }
    }
}

impl Launch {
    async fn run_preflight(&self, command: Command) -> Result<Vec<u8>, StartupFailure> {
        let mut process = OwnedChild::spawn(command)
            .await
            .map_err(|error| StartupFailure::spawn(error, "Start Codex compatibility preflight"))?;
        #[cfg(test)]
        if self.failure_point == Some(FailurePoint::PreflightDisposal) {
            process.fail_next_stop();
        }
        process.child.stdin.take();
        let (Some(stdout), Some(stderr)) =
            (process.child.stdout.take(), process.child.stderr.take())
        else {
            return Err(StartupFailure::dispose(
                process,
                anyhow::anyhow!("Codex preflight pipe missing"),
            )
            .await);
        };
        let said = super::agent_stderr::Tail::default();
        let drained = said.clone();
        let run = async {
            let mut bytes = Vec::new();
            let read = async {
                stdout
                    .take((MAX_PREFLIGHT_BYTES + 1) as u64)
                    .read_to_end(&mut bytes)
                    .await?;
                if bytes.len() > MAX_PREFLIGHT_BYTES {
                    bail!("Codex preflight output exceeds size limit");
                }
                Ok::<_, anyhow::Error>(())
            };
            let ((), (), status) = tokio::try_join!(
                read,
                async {
                    drained
                        .drain(stderr)
                        .await
                        .context("Drain preflight stderr")
                },
                async {
                    process
                        .child
                        .wait()
                        .await
                        .context("Wait for Codex preflight")
                }
            )?;
            if !status.success() {
                bail!("Codex compatibility preflight failed");
            }
            Ok(bytes)
        };
        let result = tokio::time::timeout(PREFLIGHT_TIMEOUT, run)
            .await
            .context("Codex compatibility preflight timed out")
            .and_then(|r| r)
            .map_err(|error| said.explain("Codex", error));
        match process.stop().await {
            Ok(_) => result.map_err(StartupFailure::from),
            Err(cleanup) => Err(StartupFailure {
                error: result
                    .err()
                    .unwrap_or_else(|| anyhow::anyhow!("Codex compatibility preflight completed"))
                    .context(format!("Dispose Codex preflight process tree: {cleanup}")),
                process: Some(Box::new(process)),
                reaped: false,
            }),
        }
    }
}

pub(in crate::daemon) use maitty_provider_codex::envelope::RpcError;
pub(super) use maitty_provider_codex::envelope::{Envelope, RequestId, decode};

pub(super) struct Connection {
    pub(super) process: OwnedChild,
    input: FramedWrite<tokio::process::ChildStdin, LinesCodec>,
    output: FramedRead<tokio::process::ChildStdout, LinesCodec>,
    stderr_task: Option<tokio::task::JoinHandle<std::io::Result<()>>>,
    pub(super) said: super::agent_stderr::Tail,
    /// Whether this Codex's schema declares `turn/steer`.
    pub(super) turn_steer: bool,
}

impl Connection {
    pub(super) async fn runtime_policy(
        &mut self,
        cwd: &Path,
    ) -> Result<(serde_json::Map<String, Value>, Vec<Envelope>)> {
        self.request(
            CONFIG_READ_ID,
            "config/read",
            json!({"cwd":cwd,"includeLayers":false}),
        )
        .await?;
        let mut notifications = Vec::new();
        let structured = crate::ipc::structured_env();
        let route = crate::ipc::runtime_route_env();
        loop {
            match self.next().await? {
                Envelope::Response {
                    id: RequestId::Integer(CONFIG_READ_ID),
                    result: Ok(response),
                } => {
                    return Ok((
                        maitty_provider_codex::runtime_policy_overrides(
                            &response,
                            &structured.iter().map(String::as_str).collect::<Vec<_>>(),
                            &route.iter().map(String::as_str).collect::<Vec<_>>(),
                        )?,
                        notifications,
                    ));
                }
                Envelope::Notification { method, params } => {
                    // Past the limit they are about the app-server, not about this chat's turns.
                    if notifications.len() < MAX_STARTUP_NOTIFICATIONS {
                        notifications.push(Envelope::Notification { method, params });
                    } else {
                        tracing::debug!(%method, "skipped a Codex notification while starting");
                    }
                }
                _ => bail!(
                    "Codex effective configuration response was rejected, mismatched or interrupted by an unsupported startup request"
                ),
            }
        }
    }
    pub(super) async fn request(&mut self, id: i64, method: &str, params: Value) -> Result<()> {
        tokio::time::timeout(
            HANDSHAKE_TIMEOUT,
            self.input
                .send(json!({"id": id, "method": method, "params": params}).to_string()),
        )
        .await
        .context("Codex request write timed out")?
        .context("Write Codex request")
    }

    pub(super) async fn respond(&mut self, id: &RequestId, response: Value) -> Result<()> {
        tokio::time::timeout(
            HANDSHAKE_TIMEOUT,
            self.input
                .send(json!({"id": id, "result": response}).to_string()),
        )
        .await
        .context("Codex response write timed out")?
        .context("Write Codex response")
    }
    pub(super) async fn handshake(&mut self, config_root: &Path) -> Result<()> {
        let request = json!({"id": INITIALIZE_ID, "method": "initialize", "params": {
            "clientInfo": {"name": crate::brand::APP_COMMAND, "version": env!("APP_VERSION")},
            "capabilities": {"experimentalApi": true}
        }});
        self.input
            .send(request.to_string())
            .await
            .context("Write Codex initialize")?;
        let result = loop {
            match self.next().await? {
                Envelope::Response {
                    id: RequestId::Integer(INITIALIZE_ID),
                    result: Ok(value),
                } => break value,
                Envelope::Response {
                    id: RequestId::Integer(INITIALIZE_ID),
                    result: Err(_),
                } => bail!("Codex rejected initialize"),
                // A warning about its configuration, say: nothing to wait for.
                Envelope::Notification { method, .. } => {
                    tracing::debug!(%method, "skipped a Codex notification before it answered");
                }
                _ => bail!("Codex initialize response does not match pending request"),
            }
        };
        let home = result
            .get("codexHome")
            .and_then(Value::as_str)
            .context("Codex initialize response lacks codexHome")?;
        for field in ["platformFamily", "platformOs", "userAgent"] {
            if !result
                .get(field)
                .and_then(Value::as_str)
                .is_some_and(|s| !s.is_empty())
            {
                bail!("Codex initialize response lacks required platform identity");
            }
        }
        let actual = PathBuf::from(home);
        if !actual.is_absolute() {
            bail!("Codex initialized with a relative configuration root");
        }
        let expected = config_root.to_path_buf();
        let matches = tokio::task::spawn_blocking(move || -> Result<bool> {
            Ok(
                std::fs::canonicalize(actual).context("Resolve initialized Codex home")?
                    == std::fs::canonicalize(expected).context("Resolve expected Codex home")?,
            )
        })
        .await
        .context("Validate Codex home in background")??;
        if !matches {
            bail!("Codex initialized with a different configuration root");
        }
        self.input
            .send(json!({"method": "initialized"}).to_string())
            .await
            .context("Write Codex initialized")?;
        Ok(())
    }

    pub(super) async fn next(&mut self) -> Result<Envelope> {
        loop {
            let line = self.line().await?;
            if maitty_provider_codex::envelope::is_frame(&line) {
                return decode(&line);
            }
            tracing::debug!(bytes = line.len(), "skipped a Codex line that is no frame");
        }
    }

    async fn line(&mut self) -> Result<String> {
        // A descendant can retain a pipe after its owning provider exits.
        let frame = tokio::select! {
            frame = self.output.next() => frame,
            status = self.process.child.wait() => {
                status.context("Wait for Codex app-server exit")?;
                bail!("Codex stdout closed: provider process exited");
            }
        };
        frame
            .context("Codex stdout closed")?
            .map_err(|_| anyhow::anyhow!("Codex stdout frame invalid or exceeds size limit"))
    }

    pub(super) async fn stop(&mut self) -> Result<()> {
        self.process
            .stop()
            .await
            .context("Dispose Codex app-server process tree")?;
        if let Some(stderr_task) = self.stderr_task.take() {
            stderr_task
                .await
                .context("Join Codex stderr drain")?
                .context("Drain Codex stderr")?;
        }
        Ok(())
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        if let Some(stderr_task) = &self.stderr_task {
            stderr_task.abort();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn claude_launch_validates_existing_paths() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        static NEXT_DIRECTORY: AtomicUsize = AtomicUsize::new(0);

        struct TestDirectory(PathBuf);

        impl Drop for TestDirectory {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }

        let directory = loop {
            let candidate = std::env::temp_dir().join(format!(
                "{}-claude-launch-{}-{}",
                crate::brand::APP_COMMAND,
                std::process::id(),
                NEXT_DIRECTORY.fetch_add(1, Ordering::Relaxed)
            ));
            match std::fs::create_dir(&candidate) {
                Ok(()) => break TestDirectory(candidate),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(error) => panic!("create test directory: {error}"),
            }
        };
        let config_root = directory.0.join("claude-config");
        let cwd = directory.0.join("project");
        std::fs::create_dir(&config_root).unwrap();
        std::fs::create_dir(&cwd).unwrap();
        let executable = directory.0.join(if cfg!(windows) {
            "claude.exe"
        } else {
            "claude"
        });
        std::fs::write(&executable, b"fake claude executable").unwrap();
        let launch = Launch {
            identity: LaunchIdentity::Pending(Box::new(PendingStart {
                id: crate::conversation::ConversationId(1),
                generation: 1,
                settings: LaunchSettings {
                    agent: None,
                    provider: crate::conversation::Provider::Claude,
                    executable,
                    config_root,
                    cwd,
                    model: None,
                    model_provider: None,
                    approval_policy: crate::conversation::ApprovalPolicy::OnRequest,
                    sandbox: crate::conversation::Sandbox::ReadOnly,
                },
                thread_id: None,
            })),
            environment: Vec::new(),
            arguments: Vec::new(),
            untested_cli: None,
            failure_point: None,
        };

        let validated = launch.validate_binding().await.unwrap();
        assert_eq!(validated.provider(), crate::conversation::Provider::Claude);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn launch_validation_preserves_a_mise_shim_invocation_path() {
        use crate::conversation::{ApprovalPolicy, ConversationId, Sandbox};
        use std::os::unix::fs::symlink;
        use std::sync::atomic::{AtomicUsize, Ordering};

        static NEXT_DIRECTORY: AtomicUsize = AtomicUsize::new(0);

        struct TestDirectory(PathBuf);

        impl Drop for TestDirectory {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }

        let directory = loop {
            let candidate = std::env::temp_dir().join(format!(
                "{}-codex-mise-launch-{}-{}",
                crate::brand::APP_COMMAND,
                std::process::id(),
                NEXT_DIRECTORY.fetch_add(1, Ordering::Relaxed)
            ));
            match std::fs::create_dir(&candidate) {
                Ok(()) => break TestDirectory(candidate),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(error) => panic!("create test directory: {error}"),
            }
        };
        let config_root = directory.0.join("codex-home");
        let cwd = directory.0.join("project");
        std::fs::create_dir(&config_root).unwrap();
        std::fs::create_dir(&cwd).unwrap();
        let codex = directory.0.join("codex");
        symlink(std::env::current_exe().unwrap(), &codex).unwrap();

        let launch = Launch {
            identity: LaunchIdentity::Pending(Box::new(PendingStart {
                id: ConversationId(1),
                generation: 1,
                settings: LaunchSettings {
                    agent: None,
                    provider: crate::conversation::Provider::Codex,
                    executable: codex.clone(),
                    config_root,
                    cwd,
                    model: None,
                    model_provider: None,
                    approval_policy: ApprovalPolicy::OnRequest,
                    sandbox: Sandbox::ReadOnly,
                },
                thread_id: None,
            })),
            environment: Vec::new(),
            arguments: Vec::new(),
            untested_cli: None,
            failure_point: None,
        };

        let validated = launch.validate().await.unwrap();

        assert_eq!(validated.paths().1, std::path::absolute(&codex).unwrap());
    }
}
