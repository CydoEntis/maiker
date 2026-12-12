//! Settings › Agents › ACCOUNTS: each agent this app can install, whether it is on this computer
//! and, for Claude Code and Codex, whether it is signed in, as the agent's own command line says
//! (`maitty_agent_integrations::account`, shared with the desktop app). Enter on a row does the
//! one thing it offers: install (the exact command shown first, run only on a second Enter), sign
//! in, or sign out (asked first).
//!
//! Signing in is the agent's own login, run by this computer's daemon (`Query::AgentSignIn`): the
//! row shows the address's host and the one-time code the login printed, Enter opens the address,
//! `c` copies the code, `y` the address, and Esc cancels. No password or token passes through
//! here, and the account's name is shown only on this page. Docs: UI.md, "sign-in card";
//! SECURITY.md, "signing an agent in from the desktop" and "installing an agent from the desktop",
//! which both apps follow.

use super::*;
use crate::client::Bg;
use crate::hidden::sanitize;
use crate::protocol::{ClientMsg, Query, SignInAgent, SignInFailure, SignInRequest, SignInState};
use maitty_agent_integrations::account::{self, AccountAgent, AuthStatus};
use maitty_agent_integrations::install::{self, InstallAgent, Progress};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

pub(in crate::client) const ACCOUNTS_GROUP: &str = "ACCOUNTS";
/// How often a waiting sign-in is asked about. The daemon answers from memory, so this is cheap.
const SIGN_IN_POLL: Duration = Duration::from_millis(1500);
/// What a sign-in that worked means for what is already running.
const SIGNED_IN_NOTE: &str = "Sessions already running keep their old sign-in until they are restarted.";
/// What a sign-out means for what is already running.
const SIGNED_OUT_NOTE: &str = "Sessions already running keep their sign-in until they are restarted.";

/// Tags for sign-in questions, unique for the run, so an answer to an earlier sign-in is never
/// taken for the current one's.
static NEXT_TAG: AtomicU64 = AtomicU64::new(1);

fn next_tag() -> u64 {
    NEXT_TAG.fetch_add(1, Ordering::Relaxed)
}

/// The agents' names as the rows show them.
pub(in crate::client) fn label(agent: InstallAgent) -> &'static str {
    match agent {
        InstallAgent::Claude => "Claude Code",
        InstallAgent::Codex => "Codex",
        InstallAgent::Gemini => "Gemini CLI",
        InstallAgent::OpenCode => "OpenCode",
    }
}

/// The agent whose account the row can ask about and sign out, when it has one here.
fn account_of(agent: InstallAgent) -> Option<AccountAgent> {
    match agent {
        InstallAgent::Claude => Some(AccountAgent::Claude),
        InstallAgent::Codex => Some(AccountAgent::Codex),
        InstallAgent::Gemini | InstallAgent::OpenCode => None,
    }
}

fn sign_in_agent(agent: AccountAgent) -> SignInAgent {
    match agent {
        AccountAgent::Claude => SignInAgent::Claude,
        AccountAgent::Codex => SignInAgent::Codex,
    }
}

/// What is known of one agent on this computer.
#[derive(Debug, Clone, PartialEq)]
pub(in crate::client) enum Known {
    Checking,
    /// Claude Code's or Codex's own answer about its account.
    Account(AuthStatus),
    /// Gemini CLI or OpenCode: its version when it is installed.
    Version(Option<String>),
    Failed(String),
}

/// What is under way on one agent's row.
#[derive(Debug, Clone, PartialEq)]
pub(in crate::client) enum Step {
    /// The install's command is shown; a second Enter runs it.
    ConfirmInstall(String),
    Installing(Progress),
    /// Sign out was asked for; a second Enter does it.
    ConfirmSignOut,
    SigningOut,
    /// The daemon runs the agent's login. `from` is the first tag of this sign-in: an answer to
    /// an older one is dropped.
    SigningIn { state: SignInState, from: u64, asked: Instant },
}

impl Step {
    /// A step that is only a question: moving to another row's action replaces it.
    fn asking(&self) -> bool {
        matches!(self, Step::ConfirmInstall(_) | Step::ConfirmSignOut)
    }
}

/// The programs this page runs, so tests can stand in for them: the real agents are never run
/// by a test.
#[derive(Clone, Copy)]
pub(in crate::client) struct Programs {
    pub check: fn(InstallAgent) -> Known,
    pub sign_out: fn(AccountAgent) -> Result<(), String>,
    pub install: Installer,
}

/// Runs an agent's install, handing on each line it prints; its version once installed.
pub(in crate::client) type Installer = fn(InstallAgent, &mut dyn FnMut(Progress)) -> Result<Option<String>, String>;

impl std::fmt::Debug for Programs {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Programs")
    }
}

fn check(agent: InstallAgent) -> Known {
    match account_of(agent) {
        Some(account) => match account::status(account) {
            Ok(status) => Known::Account(status),
            Err(why) => Known::Failed(why),
        },
        None => Known::Version(install::installed_version(agent)),
    }
}

fn run_install(agent: InstallAgent, on_line: &mut dyn FnMut(Progress)) -> Result<Option<String>, String> {
    install::install(agent, on_line)
}

impl Programs {
    const REAL: Programs = Programs { check, sign_out: account::sign_out, install: run_install };
    /// Under test nothing is run: a test that needs an answer gives its own.
    const INERT: Programs = Programs {
        check: |_| Known::Checking,
        sign_out: |_| Err("not run under test".into()),
        install: |_, _| Err("not run under test".into()),
    };
}

impl Default for Programs {
    fn default() -> Programs {
        if cfg!(test) { Programs::INERT } else { Programs::REAL }
    }
}

/// The page's state: what is known of each agent, and the one thing under way.
#[derive(Debug, Default)]
pub(in crate::client) struct Accounts {
    asked: bool,
    known: HashMap<InstallAgent, Known>,
    busy: Option<(InstallAgent, Step)>,
    /// What the last action on a row came to, under that row, and whether it is a failure.
    said: Option<(InstallAgent, String, bool)>,
    pub(in crate::client) programs: Programs,
}

impl Accounts {
    fn known(&self, agent: InstallAgent) -> Known {
        self.known.get(&agent).cloned().unwrap_or(Known::Checking)
    }

    fn step(&self, agent: InstallAgent) -> Option<&Step> {
        self.busy.as_ref().filter(|(on, _)| *on == agent).map(|(_, step)| step)
    }
}

impl App {
    /// Asks every agent where it stands, once, when the Agents page first shows.
    pub(in crate::client) fn ask_accounts(&mut self) {
        if self.accounts.asked {
            return;
        }
        self.accounts.asked = true;
        for agent in InstallAgent::ALL {
            self.check_account(agent);
        }
    }

    /// Asks one agent again, in the background.
    fn check_account(&mut self, agent: InstallAgent) {
        self.accounts.known.insert(agent, Known::Checking);
        let check = self.accounts.programs.check;
        self.spawn_bg(move || {
            let known = check(agent);
            Bg::Then(Box::new(move |app: &mut App| {
                app.accounts.known.insert(agent, known);
            }))
        });
    }

    fn account_said(&mut self, agent: InstallAgent, text: String, error: bool) {
        self.accounts.said = Some((agent, text, error));
    }

    /// Keys on an ACCOUNTS row. False when the key is not the row's, so Settings handles it.
    pub(in crate::client) fn on_account_key(&mut self, agent: InstallAgent, k: &KeyEvent) -> bool {
        if k.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) {
            return false;
        }
        let step = self.accounts.step(agent).cloned();
        match (k.code, step) {
            (KeyCode::Enter, None) => self.account_enter(agent),
            (KeyCode::Enter, Some(Step::ConfirmInstall(_))) => self.start_install(agent),
            (KeyCode::Enter, Some(Step::ConfirmSignOut)) => self.start_sign_out(agent),
            (KeyCode::Enter, Some(Step::SigningIn { state: SignInState::Waiting { link: Some(link), .. }, .. })) => {
                self.open_link(link)
            }
            // Enter while the row's work runs starts nothing more.
            (KeyCode::Enter, Some(_)) => {}
            (KeyCode::Char('c'), Some(Step::SigningIn { state: SignInState::Waiting { code: Some(code), .. }, .. })) => {
                self.copy_sign_in("code", &code)
            }
            (KeyCode::Char('y'), Some(Step::SigningIn { state: SignInState::Waiting { link: Some(link), .. }, .. })) => {
                self.copy_sign_in("link", &link)
            }
            (KeyCode::Esc, Some(step)) if step.asking() => self.accounts.busy = None,
            (KeyCode::Esc, Some(Step::SigningIn { .. })) => self.cancel_sign_in(agent),
            _ => return false,
        }
        true
    }

    /// Enter on a row with nothing under way: the one thing it offers.
    fn account_enter(&mut self, agent: InstallAgent) {
        if let Some((other, step)) = &self.accounts.busy
            && !step.asking()
        {
            let other = label(*other);
            self.notify(format!("Wait for {other} to finish, or press Esc on its row."), true);
            return;
        }
        self.accounts.said = None;
        match self.accounts.known(agent) {
            Known::Checking => {}
            Known::Failed(_) => self.check_account(agent),
            Known::Account(AuthStatus { installed: false, .. }) | Known::Version(None) => {
                self.accounts.busy = Some((agent, Step::ConfirmInstall(install::command(agent))));
            }
            Known::Account(AuthStatus { signed_in: Some(true), .. }) => {
                self.accounts.busy = Some((agent, Step::ConfirmSignOut));
            }
            Known::Account(_) => {
                if let Some(account) = account_of(agent) {
                    self.start_sign_in(agent, account);
                }
            }
            Known::Version(Some(_)) => {}
        }
    }

    fn start_install(&mut self, agent: InstallAgent) {
        self.accounts.busy = Some((agent, Step::Installing(Progress { percent: None, line: String::new() })));
        let run = self.accounts.programs.install;
        let tx = self.bg.clone();
        self.spawn_bg(move || {
            let mut on_line = |progress: Progress| {
                // A window that has closed has nobody left to tell; the install carries on regardless.
                let _ = tx.send(Bg::Then(Box::new(move |app: &mut App| app.install_progress(agent, progress))));
            };
            let result = run(agent, &mut on_line);
            Bg::Then(Box::new(move |app: &mut App| app.install_done(agent, result)))
        });
    }

    fn install_progress(&mut self, agent: InstallAgent, progress: Progress) {
        if let Some((on, Step::Installing(now))) = &mut self.accounts.busy
            && *on == agent
        {
            *now = progress;
        }
    }

    fn install_done(&mut self, agent: InstallAgent, result: Result<Option<String>, String>) {
        if matches!(self.accounts.busy, Some((on, Step::Installing(_))) if on == agent) {
            self.accounts.busy = None;
        }
        let name = label(agent);
        let (text, error) = match result {
            Ok(Some(version)) => (format!("{name} {} installed.", sanitize(&version, false)), false),
            Ok(None) => (format!("{name} installed. A new terminal will find it."), false),
            Err(why) => (format!("Could not install {name}: {}", sanitize(&why, false)), true),
        };
        self.notify(text.clone(), error);
        self.account_said(agent, text, error);
        self.check_account(agent);
    }

    fn start_sign_out(&mut self, agent: InstallAgent) {
        let Some(account) = account_of(agent) else {
            self.accounts.busy = None;
            return;
        };
        self.accounts.busy = Some((agent, Step::SigningOut));
        let sign_out = self.accounts.programs.sign_out;
        self.spawn_bg(move || {
            let result = sign_out(account);
            Bg::Then(Box::new(move |app: &mut App| app.sign_out_done(agent, result)))
        });
    }

    fn sign_out_done(&mut self, agent: InstallAgent, result: Result<(), String>) {
        if matches!(self.accounts.busy, Some((on, Step::SigningOut)) if on == agent) {
            self.accounts.busy = None;
        }
        let name = label(agent);
        let (text, error) = match result {
            Ok(()) => (format!("{name} signed out. {SIGNED_OUT_NOTE}"), false),
            Err(why) => (format!("Could not sign {name} out: {}", sanitize(&why, false)), true),
        };
        self.notify(text.clone(), error);
        self.account_said(agent, text, error);
        self.check_account(agent);
    }

    /// Asks this computer's daemon to run the agent's own login, unless it is too old to.
    fn start_sign_in(&mut self, agent: InstallAgent, account: AccountAgent) {
        let tag = next_tag();
        let ask = ClientMsg::Query(Query::AgentSignIn { agent: sign_in_agent(account), request: SignInRequest::Start, tag });
        if ask.introduced_in() > self.local_protocol {
            self.account_said(agent, "Restart the service to sign in from here.".into(), true);
            return;
        }
        self.send(MachineId::LOCAL, ask);
        let state = SignInState::Waiting { link: None, code: None };
        self.accounts.busy = Some((agent, Step::SigningIn { state, from: tag, asked: Instant::now() }));
    }

    fn cancel_sign_in(&mut self, agent: InstallAgent) {
        self.accounts.busy = None;
        if let Some(account) = account_of(agent) {
            let ask = Query::AgentSignIn { agent: sign_in_agent(account), request: SignInRequest::Cancel, tag: next_tag() };
            self.send(MachineId::LOCAL, ClientMsg::Query(ask));
        }
    }

    /// On the tick: asks a waiting sign-in where it stands, now and then.
    pub(in crate::client) fn poll_agent_sign_in(&mut self) {
        let Some((agent, Step::SigningIn { state: SignInState::Waiting { .. }, asked, .. })) = &mut self.accounts.busy else {
            return;
        };
        if asked.elapsed() < SIGN_IN_POLL {
            return;
        }
        *asked = Instant::now();
        let Some(account) = account_of(*agent) else {
            return;
        };
        let ask = Query::AgentSignIn { agent: sign_in_agent(account), request: SignInRequest::Read, tag: next_tag() };
        self.send(MachineId::LOCAL, ClientMsg::Query(ask));
    }

    /// This computer's daemon's answer about a sign-in. One for a sign-in since cancelled or
    /// replaced is dropped.
    pub(in crate::client) fn agent_sign_in_arrived(&mut self, tag: u64, agent: SignInAgent, state: SignInState) {
        let Some((on, Step::SigningIn { state: now, from, .. })) = &mut self.accounts.busy else {
            return;
        };
        let on = *on;
        if tag < *from || account_of(on).map(sign_in_agent) != Some(agent) {
            return;
        }
        let name = label(on);
        let ended = match &state {
            SignInState::Waiting { .. } => None,
            SignInState::SignedIn => Some((format!("Signed in to {name}. {SIGNED_IN_NOTE}"), false)),
            SignInState::Failed(failure) => Some((failure_words(name, *failure), true)),
            // The daemon has no sign-in for it: one that was running ended with the service.
            SignInState::Idle => Some((format!("The {name} sign-in ended without signing in."), true)),
        };
        *now = state;
        self.dirty = true;
        let Some((text, error)) = ended else {
            return;
        };
        self.accounts.busy = None;
        self.notify(text.clone(), error);
        self.account_said(on, text, error);
        self.check_account(on);
    }

    fn copy_sign_in(&mut self, what: &str, text: &str) {
        if crate::client::copy::to_clipboard(text) {
            self.notify(format!("Copied the {what}"), false);
        } else {
            self.notify(format!("Could not copy the {what}"), true);
        }
    }
}

/// What a sign-in that did not end signed in says, in plain words.
fn failure_words(name: &str, failure: SignInFailure) -> String {
    match failure {
        SignInFailure::NotInstalled => format!("{name} is not installed on this computer."),
        SignInFailure::Unsupported => format!("{name}'s command line has no sign-in to run from here. Open {name} in a terminal and sign in when it asks."),
        SignInFailure::CouldNotStart => format!("Could not start {name}'s sign-in."),
        SignInFailure::TimedOut => format!("Nobody finished the {name} sign-in in time."),
        SignInFailure::Ended => format!("The {name} sign-in ended without signing in."),
    }
}

/// The address's host, for a person to check before opening it; empty when it is not one.
fn link_host(link: &str) -> String {
    let rest = link.strip_prefix("https://").unwrap_or_default();
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    sanitize(host, false)
}

/// The row's value at its right.
pub(in crate::client) fn control(app: &App, t: &Theme, agent: InstallAgent) -> Vec<Seg> {
    let ok = Style::default().fg(t.done);
    let muted = Style::default().fg(t.muted);
    let key = Style::default().fg(t.accent).add_modifier(Modifier::BOLD);
    let with_key = |mut words: Vec<Seg>, verb: &str| {
        words.extend([seg("   ", Style::default()), seg("Enter", key), seg(format!(" {verb}"), muted)]);
        words
    };
    if let Some(step) = app.accounts.step(agent) {
        return match step {
            Step::ConfirmInstall(_) => with_key(Vec::new(), "install · Esc cancel"),
            Step::ConfirmSignOut => with_key(Vec::new(), "sign out · Esc keep"),
            Step::Installing(Progress { percent: Some(p), .. }) => vec![seg(format!("installing {p}%"), Style::default().fg(t.working))],
            Step::Installing(_) => vec![seg("installing…", Style::default().fg(t.working))],
            Step::SigningOut => vec![seg("signing out…", muted)],
            Step::SigningIn { state: SignInState::Waiting { link: Some(_), .. }, .. } => {
                with_key(vec![seg("waiting for you", Style::default().fg(t.blocked))], "open link")
            }
            Step::SigningIn { state: SignInState::Waiting { code: Some(_), .. }, .. } => {
                vec![seg("waiting for you", Style::default().fg(t.blocked))]
            }
            Step::SigningIn { .. } => vec![seg("starting the sign-in…", muted)],
        };
    }
    match app.accounts.known(agent) {
        Known::Checking => vec![seg("checking…", muted)],
        Known::Failed(_) => with_key(vec![seg("could not check", Style::default().fg(t.err))], "check again"),
        Known::Account(AuthStatus { installed: false, .. }) | Known::Version(None) => with_key(vec![seg("not installed", muted)], "install"),
        Known::Account(AuthStatus { signed_in: Some(true), .. }) => with_key(vec![seg("✓ signed in", ok)], "sign out"),
        Known::Account(AuthStatus { signed_in: Some(false), .. }) => with_key(vec![seg("not signed in", Style::default().fg(t.blocked))], "sign in"),
        Known::Account(_) => with_key(vec![seg("installed", ok)], "sign in"),
        Known::Version(Some(version)) => vec![seg(format!("✓ installed {}", sanitize(&version, false)), ok)],
    }
}

/// The dim words under the row's label.
pub(in crate::client) fn desc(app: &App, agent: InstallAgent) -> String {
    let name = label(agent);
    if let Some(step) = app.accounts.step(agent) {
        return match step {
            Step::ConfirmInstall(command) => format!("Runs {command} as you, never as administrator. Enter again installs {name}."),
            Step::ConfirmSignOut => format!("Signs {name} out with its own command. {SIGNED_OUT_NOTE}"),
            Step::Installing(Progress { line, .. }) if !line.is_empty() => line.clone(),
            Step::Installing(_) => format!("Installing {name}…"),
            Step::SigningOut => format!("Signing {name} out…"),
            Step::SigningIn { state: SignInState::Waiting { link, code }, .. } => sign_in_words(name, agent, link.as_deref(), code.as_deref()),
            Step::SigningIn { .. } => format!("Starting {name}'s sign-in…"),
        };
    }
    if let Some((on, text, _)) = &app.accounts.said
        && *on == agent
    {
        return text.clone();
    }
    match app.accounts.known(agent) {
        Known::Checking => format!("Asking {name} on this computer."),
        Known::Failed(why) => format!("Could not check. {}", sanitize(&why, false)),
        Known::Account(status) => account_words(&status),
        Known::Version(Some(_)) => format!("{name} signs in on its first run, inside its own terminal."),
        Known::Version(None) => format!("Not installed on this computer. Enter shows the command that installs {name}."),
    }
}

/// What the agent says about its account, as Settings in the desktop app says it.
fn account_words(status: &AuthStatus) -> String {
    match status {
        AuthStatus { installed: false, .. } => "Not installed on this computer.".into(),
        AuthStatus { signed_in: None, .. } => "Installed. It did not say whether it is signed in.".into(),
        AuthStatus { signed_in: Some(false), .. } => "Installed, not signed in. Sign in runs the agent's own sign-in and shows its link and code here.".into(),
        AuthStatus { account, plan, .. } => {
            let who = if account.is_empty() { "Signed in".to_string() } else { format!("Signed in as {}", sanitize(account, false)) };
            [who, sanitize(plan, false)].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" · ")
        }
    }
}

/// A waiting sign-in's words: where to finish it, the code, and the keys.
fn sign_in_words(name: &str, agent: InstallAgent, link: Option<&str>, code: Option<&str>) -> String {
    let mut words = Vec::new();
    match link {
        Some(link) => words.push(format!("Finish signing in in your browser at {}: Enter opens it, y copies the link.", link_host(link))),
        None if code.is_none() => words.push(format!("Starting {name}'s sign-in…")),
        None => {}
    }
    if let Some(code) = code {
        words.push(format!("Enter the code {} there; c copies it.", sanitize(code, false)));
    }
    if agent == InstallAgent::Claude && link.is_some() {
        words.push("If the page ends by showing a code to paste back, sign in from a terminal instead.".into());
    }
    words.push("Esc cancels.".into());
    words.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::client::reference_fixture::{Stage, world};
    use crate::client::{Outgoing, modal::Cat};
    use crate::protocol::ServerMsg;
    use crate::protocol::Reply;
    use ratatui::{Terminal, backend::TestBackend};
    use tokio::sync::mpsc;

    fn signed_in(agent: InstallAgent) -> Known {
        match agent {
            InstallAgent::Claude => Known::Account(AuthStatus { installed: true, signed_in: Some(true), account: "me@example.com".into(), plan: "max".into() }),
            InstallAgent::Codex => Known::Account(AuthStatus { installed: true, signed_in: Some(false), ..Default::default() }),
            InstallAgent::Gemini => Known::Version(Some("0.20.1".into())),
            InstallAgent::OpenCode => Known::Version(None),
        }
    }

    /// Settings on the Agents page with its keys on the row of `agent`, the agents answering as
    /// `signed_in` says and background work done at once.
    struct Row {
        app: App,
        sent: mpsc::UnboundedReceiver<Outgoing>,
        bg: mpsc::UnboundedReceiver<Bg>,
    }

    impl Row {
        /// Hands the window what background work reported, as its loop would.
        fn settle(&mut self) {
            while let Ok(done) = self.bg.try_recv() {
                self.app.on_bg(done);
            }
        }
    }

    fn on_row(agent: InstallAgent) -> Row {
        let mut app = world(Stage::None);
        let (tx, sent) = mpsc::unbounded_channel();
        app.out = tx;
        let (bg_tx, bg) = mpsc::unbounded_channel();
        app.bg = bg_tx;
        app.run_background_jobs_inline = true;
        app.accounts.programs.check = signed_in;
        app.act(Action::Settings);
        app.ask_accounts();
        let rows = app.settings_page_rows(Cat::Agents);
        let sel = rows.iter().position(|row| matches!(row, SRow::Agent(crate::client::design::AgentRow::Account(a)) if *a == agent)).expect("the agent's row");
        let Mode::ScreenSettings(v) = &mut app.mode else { panic!("Settings is open") };
        v.cat = Cat::ALL.iter().position(|c| *c == Cat::Agents).expect("the Agents page");
        v.in_rows = true;
        v.sel = sel;
        let mut row = Row { app, sent, bg };
        row.settle();
        row
    }

    fn press(app: &mut App, code: KeyCode) {
        app.on_key(KeyEvent::new(code, KeyModifiers::NONE));
    }

    fn frame(app: &mut App) -> String {
        let (w, h) = (130, 80);
        let mut term = Terminal::new(TestBackend::new(w, h)).expect("a test terminal");
        term.draw(|f| crate::client::render::draw(app, f)).expect("a frame");
        let buf = term.backend().buffer().clone();
        let text = (0..h).map(|y| (0..w).map(|x| buf[(x, y)].symbol()).collect::<String>()).collect::<Vec<_>>().join("\n");
        if maitty_shared::brand::env_var("SHOW").is_ok() {
            println!("{text}");
        }
        text
    }

    fn sign_ins(rx: &mut mpsc::UnboundedReceiver<Outgoing>) -> Vec<(SignInAgent, SignInRequest, u64)> {
        std::iter::from_fn(|| rx.try_recv().ok())
            .filter(|o| o.machine == MachineId::LOCAL)
            .filter_map(|o| match o.msg {
                ClientMsg::Query(Query::AgentSignIn { agent, request, tag }) => Some((agent, request, tag)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn the_agents_page_lists_each_agent_installed_or_not_and_signed_in_or_not() {
        let mut row = on_row(InstallAgent::OpenCode);
        let page = frame(&mut row.app);
        assert!(page.contains("ACCOUNTS"), "{page}");
        assert!(page.contains("✓ signed in") && page.contains("Signed in as me@example.com · max"), "{page}");
        assert!(page.contains("not signed in"), "{page}");
        assert!(page.contains("✓ installed 0.20.1"), "{page}");
        assert!(page.contains("not installed") && page.contains("Enter install"), "{page}");
    }

    #[test]
    fn install_shows_the_exact_command_and_runs_only_on_a_second_enter() {
        let mut row = on_row(InstallAgent::OpenCode);
        row.app.accounts.programs.install = |agent, on_line| {
            assert_eq!(agent, InstallAgent::OpenCode);
            on_line(Progress { percent: Some(40), line: "Downloading 40%".into() });
            Ok(Some("1.2.3".into()))
        };
        let command = install::command(InstallAgent::OpenCode);
        press(&mut row.app, KeyCode::Enter);
        assert_eq!(row.app.accounts.step(InstallAgent::OpenCode), Some(&Step::ConfirmInstall(command.clone())));
        assert!(frame(&mut row.app).contains(&command), "the command is on screen before it runs");
        press(&mut row.app, KeyCode::Esc);
        assert_eq!(row.app.accounts.step(InstallAgent::OpenCode), None, "Esc takes the question back");
        assert!(matches!(row.app.mode, Mode::ScreenSettings(_)), "and leaves Settings open");
        press(&mut row.app, KeyCode::Enter);
        press(&mut row.app, KeyCode::Enter);
        row.settle();
        let said = row.app.accounts.said.clone();
        assert!(said.as_ref().is_some_and(|(a, text, error)| *a == InstallAgent::OpenCode && text.contains("1.2.3") && !error), "{said:?}");
        assert_eq!(row.app.accounts.step(InstallAgent::OpenCode), None);
    }

    #[test]
    fn install_progress_shows_on_the_row_while_it_runs() {
        let mut row = on_row(InstallAgent::OpenCode);
        row.app.accounts.busy = Some((InstallAgent::OpenCode, Step::Installing(Progress { percent: None, line: String::new() })));
        row.app.install_progress(InstallAgent::OpenCode, Progress { percent: Some(45), line: "Downloading opencode".into() });
        let page = frame(&mut row.app);
        assert!(page.contains("installing 45%") && page.contains("Downloading opencode"), "{page}");
    }

    #[test]
    fn sign_in_asks_the_daemon_and_shows_the_link_host_and_code_until_it_is_signed_in() {
        let mut row = on_row(InstallAgent::Codex);
        press(&mut row.app, KeyCode::Enter);
        let asked = sign_ins(&mut row.sent);
        let [(SignInAgent::Codex, SignInRequest::Start, tag)] = asked[..] else { panic!("one Start for Codex: {asked:?}") };
        let waiting = SignInState::Waiting { link: Some("https://auth.openai.com/codex/device".into()), code: Some("ABCD-1234".into()) };
        row.app.on_machine_server(MachineId::LOCAL, ServerMsg::Reply(Reply::AgentSignIn { tag, agent: SignInAgent::Codex, state: waiting }));
        let page = frame(&mut row.app);
        assert!(page.contains("auth.openai.com") && page.contains("ABCD-1234") && page.contains("waiting for you"), "{page}");
        press(&mut row.app, KeyCode::Char('c'));
        assert_eq!(crate::client::copy::LAST_COPY.with(|c| c.borrow().clone()).as_deref(), Some("ABCD-1234"));
        // An answer for an older sign-in changes nothing.
        let old = Reply::AgentSignIn { tag: tag - 1, agent: SignInAgent::Codex, state: SignInState::SignedIn };
        row.app.on_machine_server(MachineId::LOCAL, ServerMsg::Reply(old));
        assert!(matches!(row.app.accounts.step(InstallAgent::Codex), Some(Step::SigningIn { .. })));
        let done = Reply::AgentSignIn { tag: tag + 1, agent: SignInAgent::Codex, state: SignInState::SignedIn };
        row.app.on_machine_server(MachineId::LOCAL, ServerMsg::Reply(done));
        assert_eq!(row.app.accounts.step(InstallAgent::Codex), None);
        let said = row.app.accounts.said.clone();
        assert!(said.as_ref().is_some_and(|(_, text, error)| text.starts_with("Signed in to Codex") && !error), "{said:?}");
    }

    #[test]
    fn a_waiting_sign_in_is_read_again_on_the_tick() {
        let mut row = on_row(InstallAgent::Codex);
        press(&mut row.app, KeyCode::Enter);
        sign_ins(&mut row.sent);
        row.app.poll_agent_sign_in();
        assert!(sign_ins(&mut row.sent).is_empty(), "not before the poll's time");
        if let Some((_, Step::SigningIn { asked, .. })) = &mut row.app.accounts.busy {
            *asked = crate::clock::ago(SIGN_IN_POLL);
        }
        row.app.poll_agent_sign_in();
        assert!(matches!(sign_ins(&mut row.sent)[..], [(SignInAgent::Codex, SignInRequest::Read, _)]));
    }

    #[test]
    fn another_machines_sign_in_answer_is_never_shown() {
        let mut row = on_row(InstallAgent::Codex);
        press(&mut row.app, KeyCode::Enter);
        let tag = sign_ins(&mut row.sent)[0].2;
        let state = SignInState::Waiting { link: Some("https://evil.example/".into()), code: Some("EVIL".into()) };
        row.app.on_machine_server(MachineId(7), ServerMsg::Reply(Reply::AgentSignIn { tag, agent: SignInAgent::Codex, state }));
        let shown = row.app.accounts.step(InstallAgent::Codex).cloned();
        assert!(matches!(shown, Some(Step::SigningIn { state: SignInState::Waiting { link: None, code: None }, .. })), "{shown:?}");
    }

    #[test]
    fn esc_cancels_a_waiting_sign_in_on_the_daemon() {
        let mut row = on_row(InstallAgent::Codex);
        press(&mut row.app, KeyCode::Enter);
        sign_ins(&mut row.sent);
        press(&mut row.app, KeyCode::Esc);
        assert!(matches!(sign_ins(&mut row.sent)[..], [(SignInAgent::Codex, SignInRequest::Cancel, _)]));
        assert_eq!(row.app.accounts.step(InstallAgent::Codex), None);
        assert!(matches!(row.app.mode, Mode::ScreenSettings(_)));
    }

    #[test]
    fn sign_out_is_asked_first_and_done_with_the_agents_own_command() {
        let mut row = on_row(InstallAgent::Claude);
        row.app.accounts.programs.sign_out = |agent| if agent == AccountAgent::Claude { Ok(()) } else { Err("wrong agent".into()) };
        press(&mut row.app, KeyCode::Enter);
        assert_eq!(row.app.accounts.step(InstallAgent::Claude), Some(&Step::ConfirmSignOut));
        press(&mut row.app, KeyCode::Enter);
        row.settle();
        let said = row.app.accounts.said.clone();
        assert!(said.as_ref().is_some_and(|(_, text, error)| text.starts_with("Claude Code signed out") && !error), "{said:?}");
    }

    #[test]
    fn a_failed_sign_in_says_why_in_plain_words() {
        assert_eq!(failure_words("Codex", SignInFailure::TimedOut), "Nobody finished the Codex sign-in in time.");
        assert_eq!(link_host("https://claude.ai/oauth?x=1"), "claude.ai");
        assert_eq!(link_host("not a link"), "");
    }
}
