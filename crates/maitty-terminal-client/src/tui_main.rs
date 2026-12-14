//! The terminal UI's own program (`<command>-tui`): the full-screen window over the service's
//! sessions. The service and the command-line tools are the main program (`app.rs`); this one
//! takes a folder to open and `--remote`, and nothing else.

use crate::cli::target::Target;
use crate::{cli, client, config, ipc, restart};
use clap::Parser;
use std::path::PathBuf;

/// The terminal UI: every session, with the ones that need you on top.
#[derive(Parser)]
#[command(name = concat!(env!("APP_COMMAND"), "-tui"), version = env!("APP_VERSION"), about)]
struct TuiArgs {
    /// Directory to open as a workspace (switches to it if already open).
    path: Option<PathBuf>,
    /// Work on another machine over SSH (user@host): the UI here, agents there. Needs
    /// this app installed there too.
    #[arg(long)]
    remote: Option<String>,
}

pub(crate) fn run() {
    let args = TuiArgs::parse();
    if let Err(error) = config::initialize_data_dir() {
        eprintln!(concat!(env!("APP_COMMAND"), "-tui: {:#}"), error);
        std::process::exit(2);
    }
    if let Some(r) = &args.remote {
        // SAFETY: set once at startup, before any thread is started.
        unsafe { std::env::set_var(concat!(env!("APP_ENV"), "_REMOTE"), r) };
    }
    config::migrate_old_names();
    cli::update::tidy();
    if let Some(p) = &args.path
        && !p.is_dir()
    {
        eprintln!(concat!(env!("APP_COMMAND"), "-tui: `{}` is not a directory"), p.display());
        std::process::exit(2);
    }
    if let Err(e) = open_client(args.path) {
        eprintln!(concat!(env!("APP_COMMAND"), "-tui: {:#}"), e);
        std::process::exit(1);
    }
}

/// Open the window. A server of another version is replaced on the way in: without asking
/// when nothing is mid-turn (it says `Updating <app>…`), after one Enter when something is.
/// When this window was told to give way to a newly installed the app, that one opens here.
pub(crate) fn open_client(open: Option<std::path::PathBuf>) -> anyhow::Result<()> {
    run_client(open)?;
    if cli::restart::relaunch_requested() {
        if cli::restart::server_stopping() {
            // The old server is stopping; the installed the app starts the new one.
            let _ = cli::restart::wait_until_server_gone();
        }
        eprintln!(concat!("Restarting ", env!("APP_COMMAND"), "…"));
        cli::restart::relaunch()?;
    }
    Ok(())
}

fn run_client(open: Option<std::path::PathBuf>) -> anyhow::Result<()> {
    use std::io::IsTerminal;
    let terminal = std::io::stdin().is_terminal() && std::io::stdout().is_terminal();
    let local = !ipc::Machine::current().is_remote();
    // An older server of a protocol this the app speaks is replaced at once when it is idle.
    if terminal
        && local
        && restart::replace_older_idle_server(restart::read().as_ref(), env!("APP_VERSION"))
    {
        replace_server()?;
    }
    let err = match client::run(client::Options { open: open.clone() }) {
        Err(e) => e,
        done => return done,
    };
    let Some(daemon) = client::restart_prompt::wanted(&err, terminal, !local) else {
        return Err(err);
    };
    match restart::plan_for_mismatch(daemon, restart::read().as_ref(), restart::saved_agents()) {
        restart::Plan::Replace => replace_server()?,
        restart::Plan::Ask { resume, busy } => {
            match client::restart_prompt::offer(daemon, resume, busy)? {
                client::restart_prompt::Choice::Quit => return Err(err),
                client::restart_prompt::Choice::Restart => {
                    cli::kill_server(&Target::current(), false)?
                }
                client::restart_prompt::Choice::Update => return update_to_reach_the_server(),
            }
        }
    }
    client::run(client::Options { open })
}

/// The running server is newer than this app: install the newest release over this app and
/// start it in this one's place. The server and its sessions are not touched.
fn update_to_reach_the_server() -> anyhow::Result<()> {
    if !cli::update::latest_tag().is_ok_and(|tag| cli::update::is_newer(&tag)) {
        anyhow::bail!(
            "this {} {} is the newest release, but an even newer copy started the server that is \
             running. `{} doctor` lists the copies on this computer; run the newer one.",
            env!("APP_COMMAND"),
            env!("APP_VERSION"),
            env!("APP_COMMAND"),
        );
    }
    eprintln!(concat!("Updating ", env!("APP_COMMAND"), "…"));
    let (version, _) = cli::update::install_latest()?;
    eprintln!("Updated to {version}.");
    cli::restart::relaunch()
}

/// Stop this socket's server (saving its sessions first when it can be asked; one it can't
/// talk to is stopped by its process, as `<app> kill-server` does) so the next start is
/// this version, with the sessions restored.
fn replace_server() -> anyhow::Result<()> {
    eprintln!(concat!("Updating ", env!("APP_COMMAND"), "…"));
    cli::kill_server(&Target::current(), false)
}
