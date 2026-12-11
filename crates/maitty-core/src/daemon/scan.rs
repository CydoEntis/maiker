//! Background process-tree scan: which agent (if any) runs under each pane's shell, and
//! the name of the most recent descendant for pane titles.

use super::Ev;
use crate::config::CompiledAgent;
use crate::protocol::TermId;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

/// Is `pid` inside the process tree under `ancestor`? Walks up the parents.
/// `Some(true)` with the pids passed (to trust next time), `Some(false)` when the walk reached
/// the top without meeting it, `None` when it can't tell (a process already exited).
pub fn descends_from(
    pid: u32,
    ancestor: u32,
    known: &std::collections::HashSet<u32>,
) -> (Option<bool>, Vec<u32>) {
    let mut sys = System::new();
    let mut chain = Vec::new();
    let mut cur = pid;
    for _ in 0..32 {
        if cur == ancestor || known.contains(&cur) {
            return (Some(true), chain);
        }
        chain.push(cur);
        let p = Pid::from_u32(cur);
        sys.refresh_processes_specifics(
            ProcessesToUpdate::Some(&[p]),
            true,
            ProcessRefreshKind::nothing(),
        );
        let Some(proc_) = sys.process(p) else {
            return (None, chain);
        };
        match proc_.parent() {
            Some(parent) if parent.as_u32() != cur && parent.as_u32() != 0 => cur = parent.as_u32(),
            _ => return (Some(false), chain),
        }
    }
    (None, chain)
}
use tokio::sync::mpsc;

/// The most processes walked from a reporter up to its pane.
const MAX_ANCESTORS: usize = 32;

/// Whether the process that sent a status report runs under more than one `agent` program on its
/// way up to the pane's own process (`ancestor`): an agent started by the pane's agent (a headless
/// `claude -p` the agent ran as a command), not the pane's agent itself. Such a nested agent
/// reports its own session starting and ending, which is not the pane's. False when the processes
/// cannot be read, or the agent runs under another program's name (`node`): then nothing is known.
pub fn reports_from_nested_agent(pid: u32, ancestor: u32, agent: &str) -> bool {
    let mut sys = System::new();
    let mut names = Vec::new();
    let mut cur = pid;
    for _ in 0..MAX_ANCESTORS {
        let p = Pid::from_u32(cur);
        sys.refresh_processes_specifics(
            ProcessesToUpdate::Some(&[p]),
            true,
            ProcessRefreshKind::nothing(),
        );
        let Some(process) = sys.process(p) else {
            break;
        };
        names.push(stem(process.name()));
        if cur == ancestor {
            break;
        }
        match process.parent() {
            Some(parent) if parent.as_u32() != cur && parent.as_u32() != 0 => cur = parent.as_u32(),
            _ => break,
        }
    }
    is_nested(&names, agent)
}

/// More than one program of the agent's name among a reporter's ancestors: one agent runs inside
/// another.
fn is_nested(ancestors: &[String], agent: &str) -> bool {
    !agent.is_empty() && ancestors.iter().filter(|name| name.as_str() == agent).count() > 1
}

#[derive(Default)]
pub struct Shared {
    pub roots: Vec<(TermId, u32)>,
    pub agents: Vec<CompiledAgent>,
    pub interval: Duration,
}

#[derive(Debug)]
pub struct Found {
    pub term: TermId,
    pub process: String,
    pub agent: Option<String>,
    /// The shell's own working directory (accurate for shells that `chdir`, like bash).
    pub cwd: Option<std::path::PathBuf>,
    /// The agent process's working directory: where it was started, whatever the shell
    /// reported.
    pub agent_cwd: Option<std::path::PathBuf>,
    /// The agent process, to read its own environment from.
    pub agent_pid: Option<u32>,
    /// The `CLAUDE_CONFIG_DIR` the pane's Claude process runs with: where its hooks must be.
    pub claude_dir: Option<std::path::PathBuf>,
    /// Memory used by everything running in the pane (bytes).
    pub mem: u64,
    /// CPU used by everything running in the pane since the last scan, as a share of the
    /// whole machine (0 to 100).
    pub cpu: f32,
    /// The machine an ssh (or mosh, …) client in the pane is connected to.
    pub remote: Option<String>,
}

/// The programs that are a shell, by the name `leaf_program` gives them.
const SHELLS: [&str; 9] = [
    "pwsh",
    "powershell",
    "cmd",
    "bash",
    "zsh",
    "fish",
    "nu",
    "sh",
    "dash",
];

/// Whether a program `leaf_program` named is a shell, and not something someone runs in one.
pub fn is_shell(name: &str) -> bool {
    SHELLS.contains(&name)
}

/// The program running in a pane (the deepest one under its shell, not a helper): its name
/// and command line. Slow (reads the process table): not for every tick.
pub fn leaf_program(root: u32) -> Option<(String, Vec<String>)> {
    let mut sys = System::new();
    sys.refresh_processes_specifics(
        ProcessesToUpdate::All,
        true,
        ProcessRefreshKind::nothing().with_cmd(UpdateKind::Always),
    );
    let mut children: HashMap<Pid, Vec<Pid>> = HashMap::new();
    for (pid, p) in sys.processes() {
        if let Some(parent) = p.parent() {
            children.entry(parent).or_default().push(*pid);
        }
    }
    let mut queue = vec![(Pid::from_u32(root), 0usize)];
    let mut best: Option<(usize, u64, Pid)> = None;
    let mut i = 0;
    while i < queue.len() {
        let (pid, depth) = queue[i];
        i += 1;
        if let Some(p) = sys.process(pid)
            && depth > 0
            && !IGNORED.contains(&stem(p.name()).as_str())
            && best.is_none_or(|(d, t, _)| (depth, p.start_time()) > (d, t))
        {
            best = Some((depth, p.start_time(), pid));
        }
        for c in children.get(&pid).into_iter().flatten() {
            if queue.len() < 512 {
                queue.push((*c, depth + 1));
            }
        }
    }
    // The shallowest non-shell program is what you started (its helpers are deeper); fall
    // back to the deepest.
    let shells = SHELLS;
    let pick = queue
        .iter()
        .filter(|(_, d)| *d > 0)
        .filter_map(|(pid, _)| sys.process(*pid))
        .find(|p| {
            let n = stem(p.name());
            !IGNORED.contains(&n.as_str()) && !shells.contains(&n.as_str())
        })
        .map(|p| p.pid())
        .or(best.map(|b| b.2))?;
    let p = sys.process(pick)?;
    Some((
        stem(p.name()),
        p.cmd()
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect(),
    ))
}

/// Programs that put the pane on another machine.
const REMOTE_CLIENTS: &[&str] = &["ssh", "mosh", "mosh-client", "autossh", "et"];

/// The host an ssh-like command line connects to: its first argument that isn't an option
/// (or an option's value), without `user@` or `ssh://`.
pub fn remote_host(args: &[String]) -> Option<String> {
    // ssh options that take a value.
    const WITH_VALUE: &[&str] = &[
        "-b", "-B", "-c", "-D", "-E", "-e", "-F", "-I", "-i", "-J", "-L", "-l", "-m", "-O", "-o",
        "-p", "-Q", "-R", "-S", "-W", "-w", "--ssh", "--port",
    ];
    let mut it = args.iter().skip(1);
    while let Some(a) = it.next() {
        if a == "--" {
            return it.next().and_then(|h| clean_host(h));
        }
        if a.starts_with('-') {
            if WITH_VALUE.contains(&a.as_str()) {
                it.next();
            }
            continue;
        }
        return clean_host(a);
    }
    None
}

fn clean_host(a: &str) -> Option<String> {
    let a = a.strip_prefix("ssh://").unwrap_or(a);
    let host = a.rsplit_once('@').map_or(a, |(_, h)| h);
    let host = host.split([':', '/']).next().unwrap_or(host);
    (!host.is_empty()).then(|| host.to_string())
}

/// Helper processes that are never what the user thinks of as "running in the pane".
const IGNORED: &[&str] = &["conhost", "openconsole", "wslhost", "cmd-shim"];

pub fn start(shared: Arc<Mutex<Shared>>, tx: mpsc::Sender<Ev>) {
    std::thread::Builder::new()
        .name("proc-scan".into())
        .spawn(move || {
            let mut sys = System::new();
            loop {
                let (roots, agents, interval) = {
                    let s = shared.lock().unwrap();
                    (s.roots.clone(), s.agents.clone(), s.interval)
                };
                if !roots.is_empty() {
                    refresh_for_scan(&mut sys, &roots);
                    let mut found = scan(&sys, &roots, &agents);
                    read_claude_dirs(&mut sys, &mut found);
                    if tx.blocking_send(Ev::Scan(found)).is_err() {
                        return;
                    }
                }
                std::thread::sleep(interval.max(Duration::from_millis(200)));
            }
        })
        .expect("spawning scanner thread");
}

/// Fills in `claude_dir` for the panes running Claude Code, from the agent process's own
/// environment (only that process is read, only for a pane whose hooks have not reported, which
/// is the daemon's to decide: reading is cheap and this runs on the scan's own thread).
fn read_claude_dirs(sys: &mut System, found: &mut [Found]) {
    let pids: Vec<Pid> = found
        .iter()
        .filter(|f| f.agent.as_deref() == Some("claude"))
        .filter_map(|f| f.agent_pid.map(Pid::from_u32))
        .collect();
    if pids.is_empty() {
        return;
    }
    sys.refresh_processes_specifics(
        ProcessesToUpdate::Some(&pids),
        true,
        ProcessRefreshKind::nothing().with_environ(UpdateKind::OnlyIfNotSet),
    );
    for f in found.iter_mut() {
        f.claude_dir = f
            .agent_pid
            .and_then(|pid| sys.process(Pid::from_u32(pid)))
            .and_then(|p| config_dir_in(p.environ()));
    }
}

/// `CLAUDE_CONFIG_DIR` among a process's `NAME=value` environment entries.
fn config_dir_in(environ: &[std::ffi::OsString]) -> Option<std::path::PathBuf> {
    environ.iter().find_map(|entry| {
        let entry = entry.to_string_lossy();
        let value = entry.strip_prefix("CLAUDE_CONFIG_DIR=")?;
        (!value.is_empty()).then(|| std::path::PathBuf::from(value))
    })
}

/// The most processes read under one pane: a runaway tree is cut off here.
const MAX_PER_ROOT: usize = 512;

/// Who is whose parent, from the processes' own records.
fn child_map(sys: &System) -> HashMap<Pid, Vec<Pid>> {
    let mut children: HashMap<Pid, Vec<Pid>> = HashMap::new();
    for (pid, p) in sys.processes() {
        if let Some(parent) = p.parent() {
            children.entry(parent).or_default().push(*pid);
        }
    }
    children
}

/// Brings `sys` up to date for `scan`. Knowing who is whose parent takes every process on the
/// machine, but only each one's stat. The costly reads (command line, working directory, memory,
/// CPU) go to the panes' own process trees alone: a few dozen processes, not the hundreds that
/// run on a machine, which is what kept an idle daemon busy.
fn refresh_for_scan(sys: &mut System, roots: &[(TermId, u32)]) {
    // Threads are left out: sysinfo counts each one as a process, which is thousands of extra reads.
    sys.refresh_processes_specifics(
        ProcessesToUpdate::All,
        true,
        ProcessRefreshKind::nothing().without_tasks(),
    );
    let children = child_map(sys);
    let mut tree: Vec<Pid> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for &(_, root) in roots {
        let mut queue = vec![Pid::from_u32(root)];
        let mut i = 0;
        while i < queue.len() {
            let pid = queue[i];
            i += 1;
            if seen.insert(pid) {
                tree.push(pid);
            }
            for c in children.get(&pid).into_iter().flatten() {
                if queue.len() < MAX_PER_ROOT {
                    queue.push(*c);
                }
            }
        }
    }
    sys.refresh_processes_specifics(
        ProcessesToUpdate::Some(&tree),
        true,
        ProcessRefreshKind::nothing()
            .without_tasks()
            .with_cmd(UpdateKind::OnlyIfNotSet)
            .with_cwd(UpdateKind::Always)
            .with_memory()
            .with_cpu(),
    );
}

/// Whether a process named `name`, `depth` levels below the pane's shell, makes the pane a
/// session on another machine. Only a remote client the person started counts: one an agent runs
/// for itself (a `git fetch` over ssh, a command on a server) is a step of its work, and reading it
/// as the pane leaving dropped the agent's chat and brought it back under a new id.
fn makes_pane_remote(name: &str, depth: usize, under_agent: bool) -> bool {
    depth > 0 && !under_agent && REMOTE_CLIENTS.contains(&name)
}

fn stem(name: &std::ffi::OsStr) -> String {
    let s = name.to_string_lossy().to_ascii_lowercase();
    s.strip_suffix(".exe").map(str::to_string).unwrap_or(s)
}

fn scan(sys: &System, roots: &[(TermId, u32)], agents: &[CompiledAgent]) -> Vec<Found> {
    // A process's usage is a share of one core; a pane's is told as a share of them all.
    let cores = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1) as f32;
    let children = child_map(sys);
    roots
        .iter()
        .map(|&(term, root)| {
            let root = Pid::from_u32(root);
            // Breadth-first so the shallowest agent wins (an agent's own helpers are deeper). Each
            // entry also says whether it runs under the agent found.
            let mut queue = vec![(root, 0usize, false)];
            let mut agent = None;
            let mut agent_cwd = None;
            let mut agent_pid = None;
            let mut deepest: Option<(usize, u64, String)> = None;
            let mut mem = 0u64;
            let mut cpu = 0f32;
            let mut remote = None;
            let mut i = 0;
            while i < queue.len() {
                let (pid, depth, under_agent) = queue[i];
                i += 1;
                let mut is_agent = false;
                if let Some(p) = sys.process(pid) {
                    mem += p.memory();
                    cpu += p.cpu_usage();
                    let name = stem(p.name());
                    if !IGNORED.contains(&name.as_str()) {
                        if remote.is_none() && makes_pane_remote(&name, depth, under_agent) {
                            let args: Vec<String> = p
                                .cmd()
                                .iter()
                                .map(|a| a.to_string_lossy().into_owned())
                                .collect();
                            remote = remote_host(&args);
                        }
                        if agent.is_none() && depth > 0 {
                            agent = match_agent(&name, p.cmd(), agents);
                            if agent.is_some() {
                                agent_cwd = p.cwd().map(|c| c.to_path_buf());
                                agent_pid = Some(pid.as_u32());
                                is_agent = true;
                            }
                        }
                        let key = (depth, p.start_time());
                        if deepest.as_ref().is_none_or(|(d, t, _)| key > (*d, *t)) {
                            deepest = Some((depth, p.start_time(), name));
                        }
                    }
                }
                for c in children.get(&pid).into_iter().flatten() {
                    if queue.len() < MAX_PER_ROOT {
                        queue.push((*c, depth + 1, under_agent || is_agent));
                    }
                }
            }
            let cwd = sys
                .process(root)
                .and_then(|p| p.cwd())
                .map(|p| p.to_path_buf());
            Found {
                term,
                process: deepest.map(|d| d.2).unwrap_or_default(),
                agent,
                cwd,
                agent_cwd,
                agent_pid,
                claude_dir: None,
                mem,
                cpu: cpu / cores,
                remote,
            }
        })
        .collect()
}

fn match_agent(name: &str, cmd: &[std::ffi::OsString], agents: &[CompiledAgent]) -> Option<String> {
    if let Some(a) = agents.iter().find(|a| {
        a.process.iter().any(|p| p == name)
            || (a.builtin_process
                && a.name == "muse"
                && name
                    .strip_prefix("muse-bin-")
                    .is_some_and(|v| v.starts_with(|c: char| c.is_ascii_digit())))
    }) {
        return Some(a.name.clone());
    }
    if agents.iter().all(|a| a.cmdline.is_empty()) || cmd.is_empty() {
        return None;
    }
    let line = cmd
        .iter()
        .map(|s| s.to_string_lossy())
        .collect::<Vec<_>>()
        .join(" ");
    agents
        .iter()
        .find(|a| {
            if !a.builtin_process {
                return a.cmdline.iter().any(|c| line.contains(c.as_str()));
            }
            entrypoint(name, cmd).is_some_and(|entry| {
                let entry = entry.replace('\\', "/").to_ascii_lowercase();
                a.cmdline
                    .iter()
                    .any(|c| entry.contains(&c.replace('\\', "/").to_ascii_lowercase()))
                    && [
                        "/cli.js",
                        "/cli.mjs",
                        "/cli",
                        "/codex.js",
                        "/bin.js",
                        "/index.js",
                        "/letta.js",
                        "/main.py",
                        "/main.mjs",
                        "/opencode",
                        "/opencode.exe",
                        "/amp",
                        "/auggie",
                        "/grok",
                        "/aider",
                        "/hermes",
                        "/hermes-agent",
                        "/cline",
                        "/cline.exe",
                        "/.cline",
                    ]
                    .iter()
                    .any(|suffix| entry.ends_with(suffix))
            })
        })
        .map(|a| a.name.clone())
}

/// Inspect only the interpreter's executed file. Search and eval arguments often quote
/// agent package names while inspecting another session.
fn entrypoint<'a>(name: &str, cmd: &'a [std::ffi::OsString]) -> Option<std::borrow::Cow<'a, str>> {
    if ![
        "node",
        "nodejs",
        "bun",
        "deno",
        "python",
        "python3",
        "python3.11",
        "python3.12",
        "python3.13",
        "python3.14",
    ]
    .contains(&name)
    {
        return None;
    }
    for arg in cmd.iter().skip(1) {
        let arg = arg.to_string_lossy();
        if [
            "-e", "--eval", "-p", "--print", "-c", "-m", "--test", "test",
        ]
        .contains(&arg.as_ref())
        {
            return None;
        }
        if arg.starts_with('-') {
            if [
                "-r",
                "--require",
                "--import",
                "--loader",
                "--experimental-loader",
                "--inspect-port",
            ]
            .contains(&arg.as_ref())
            {
                return None;
            }
            continue;
        }
        return Some(arg);
    }
    None
}

#[cfg(test)]
mod config_dir_tests {
    #[test]
    fn the_folder_comes_from_the_agents_own_environment() {
        let env: Vec<std::ffi::OsString> = ["HOME=/home/me", "CLAUDE_CONFIG_DIR=/srv/agents/claude-home"]
            .map(Into::into)
            .into();
        assert_eq!(super::config_dir_in(&env), Some("/srv/agents/claude-home".into()));
        let none: Vec<std::ffi::OsString> = vec!["HOME=/home/me".into(), "CLAUDE_CONFIG_DIR=".into()];
        assert_eq!(super::config_dir_in(&none), None);
    }

    #[cfg(unix)]
    #[test]
    fn a_running_process_environment_is_readable() {
        // The reading is the part that differs by platform: a child started with a folder names it.
        let mut child = std::process::Command::new("sleep")
            .arg("5")
            .env("CLAUDE_CONFIG_DIR", "/srv/agents/this-test")
            .spawn()
            .expect("sleep starts");
        let mut sys = sysinfo::System::new();
        let pid = sysinfo::Pid::from_u32(child.id());
        sys.refresh_processes_specifics(
            sysinfo::ProcessesToUpdate::Some(&[pid]),
            true,
            sysinfo::ProcessRefreshKind::nothing().with_environ(sysinfo::UpdateKind::OnlyIfNotSet),
        );
        let got = sys.process(pid).and_then(|p| super::config_dir_in(p.environ()));
        let _ = child.kill();
        let _ = child.wait();
        assert_eq!(got, Some("/srv/agents/this-test".into()));
    }
}

#[cfg(test)]
mod walk_tests {
    #[test]
    fn walks_several_levels_up() {
        let me = std::process::id();
        let mut sys = sysinfo::System::new();
        sys.refresh_processes(sysinfo::ProcessesToUpdate::All, true);
        let mut chain = vec![me];
        let mut cur = sysinfo::Pid::from_u32(me);
        while let Some(p) = sys.process(cur).and_then(|p| p.parent()) {
            chain.push(p.as_u32());
            cur = p;
            if chain.len() > 6 {
                break;
            }
        }
        eprintln!("ancestors: {chain:?}");
        let up = chain[chain.len().min(4) - 1];
        assert!(!super::reports_from_nested_agent(me, up, "claude"));
        let r = super::descends_from(me, up, &Default::default());
        eprintln!("descends_from(me, {up}) = {:?}", r.0);
        assert_eq!(r.0, Some(true));
    }
}

#[cfg(test)]
mod remote_tests {
    use super::{makes_pane_remote, remote_host};

    #[test]
    fn only_an_ssh_the_person_started_makes_the_pane_remote() {
        assert!(makes_pane_remote("ssh", 1, false), "ssh typed at the shell");
        assert!(!makes_pane_remote("ssh", 3, true), "ssh an agent ran for a step of its work");
        assert!(!makes_pane_remote("ssh", 0, false), "the pane's own shell");
        assert!(!makes_pane_remote("bash", 1, false));
    }


    fn host(line: &str) -> Option<String> {
        remote_host(
            &line
                .split_whitespace()
                .map(String::from)
                .collect::<Vec<_>>(),
        )
    }

    #[test]
    fn the_machine_an_ssh_command_reaches() {
        assert_eq!(host("ssh build-box").as_deref(), Some("build-box"));
        assert_eq!(host("ssh vox@10.0.0.4").as_deref(), Some("10.0.0.4"));
        assert_eq!(
            host("ssh -p 2222 -i ~/.ssh/key me@pi.local uptime").as_deref(),
            Some("pi.local"),
            "options and their values are skipped"
        );
        assert_eq!(
            host("ssh -A -o StrictHostKeyChecking=no gpu").as_deref(),
            Some("gpu")
        );
        assert_eq!(host("ssh ssh://me@host:22").as_deref(), Some("host"));
        assert_eq!(
            host("mosh --ssh=ssh -p 22 me@remote").as_deref(),
            Some("remote")
        );
        assert_eq!(host("ssh -V"), None);
    }
}

#[cfg(test)]
mod agent_tests {
    #[test]
    fn all_herdr_agents_and_existing_agents_have_process_identity() {
        let agents = crate::config::Config::default().agent_defs();
        assert_eq!(agents.len(), 29);
        for agent in &agents {
            let process = &agent.process[0];
            assert_eq!(
                super::match_agent(process, &[], &agents).as_deref(),
                Some(agent.name.as_str())
            );
        }
        for process in ["muse-bin-0.9.3", "muse-bin-1"] {
            assert_eq!(
                super::match_agent(process, &[], &agents).as_deref(),
                Some("muse")
            );
        }
        for (name, args) in [
            ("rg", vec!["rg", "@openai/codex"]),
            (
                "powershell",
                vec![
                    "powershell",
                    "-Command",
                    "node /npm/@openai/codex/bin/cli.js",
                ],
            ),
            ("node", vec!["node", "-e", "/npm/@openai/codex/bin/cli.js"]),
            (
                "node",
                vec!["node", "--test", "/npm/@openai/codex/bin/cli.js"],
            ),
            (
                "node",
                vec!["node", "inspect.js", "/npm/@openai/codex/bin/cli.js"],
            ),
            ("node", vec!["node", "/npm/@openai/codex/cli.test.js"]),
        ] {
            let cmd = args.into_iter().map(Into::into).collect::<Vec<_>>();
            assert_eq!(super::match_agent(name, &cmd, &agents), None, "{cmd:?}");
        }
    }

    #[test]
    fn recognizes_current_pi_and_deepseek_node_packages() {
        let agents = crate::config::Config::default().agent_defs();
        for (package, expected) in [
            ("@earendil-works/pi-coding-agent/dist/bundle/cli.js", "pi"),
            ("@mariozechner/pi-coding-agent/dist/cli.js", "pi"),
            ("@deepseek-ai/dsh/lib/bin.js", "deepseek"),
            ("opencode-ai/bin/opencode", "opencode"),
            ("@openai/codex/bin/codex.js", "codex"),
            ("@cline/cli-windows-x64/bin/cline.exe", "cline"),
            ("@oh-my-pi/pi-coding-agent/dist/cli.js", "omp"),
            ("mastracode/dist/cli.js", "mastracode"),
            ("@moonshot-ai/kimi-code/dist/main.mjs", "kimi"),
            ("@letta-ai/letta-code/letta.js", "letta"),
        ] {
            let cmd = [
                "node".into(),
                format!("C:/npm/node_modules/{package}").into(),
            ];
            assert_eq!(
                super::match_agent("node", &cmd, &agents).as_deref(),
                Some(expected)
            );
        }
    }
}

#[cfg(all(test, unix))]
mod refresh_tests {
    use super::*;

    #[test]
    fn only_the_panes_own_tree_gets_the_costly_reads() {
        let mut child = std::process::Command::new("sleep")
            .arg("30")
            .spawn()
            .expect("sleep should start");
        let me = std::process::id();
        let mut sys = System::new();

        refresh_for_scan(&mut sys, &[(1, me)]);

        let kid = sys.process(Pid::from_u32(child.id())).expect("the child is known");
        assert_eq!(kid.parent(), Some(Pid::from_u32(me)));
        assert!(!kid.cmd().is_empty(), "its command line was read");
        assert!(kid.memory() > 0, "its memory was read");
        let init = sys.process(Pid::from_u32(1)).expect("init is known by its parent link");
        assert!(init.cmd().is_empty(), "a process outside every pane is not read in full");
        let _ = child.kill();
        let _ = child.wait();
    }

    #[test]
    fn an_agent_is_nested_when_another_of_its_name_is_above_it() {
        let path = |names: &[&str]| names.iter().map(|name| (*name).to_string()).collect::<Vec<_>>();
        // The pane's own agent: its hook, the agent, the shells the pane started it in.
        assert!(!super::is_nested(&path(&["maiker", "sh", "claude", "bash", "bash"]), "claude"));
        // An agent the pane's agent ran as a command.
        assert!(super::is_nested(&path(&["maiker", "claude", "bash", "claude", "bash"]), "claude"));
        // Another agent's name, or none: nothing to tell.
        assert!(!super::is_nested(&path(&["maiker", "claude", "bash", "claude"]), "codex"));
        assert!(!super::is_nested(&path(&["maiker", "node", "node"]), ""));
    }
}

/// The agents whose conversations Bring in sessions can take over: those Maiker resumes by id.
const BRINGABLE: [&str; 2] = ["claude", "codex"];

/// Programs between an agent and the multiplexer or terminal it runs under, passed over to name that host.
const NOT_A_HOST: [&str; 7] = ["node", "nodejs", "bun", "conhost", "openconsole", "login", "sudo"];

/// A Claude or Codex process running outside every pane of this daemon.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Elsewhere {
    pub agent: String,
    pub pid: u32,
    /// When it started (unix seconds).
    pub started: u64,
    /// Where it runs: the folder its conversation is saved under.
    pub cwd: std::path::PathBuf,
    /// The conversation its command line names (`--resume <id>`, `codex resume <id>`); none when it
    /// started a new one.
    pub session: Option<String>,
    /// The program it runs under (`herdr`, `tmux`), when one other than a shell is found.
    pub host: Option<String>,
}

/// The conversation an agent's command line resumes, when it names one.
fn resumed_in(agent: &str, args: &[String]) -> Option<String> {
    let mut words = args.iter().skip(1);
    while let Some(word) = words.next() {
        if let Some(id) = word.strip_prefix("--resume=").or_else(|| word.strip_prefix("--session-id=")) {
            return Some(id.to_owned());
        }
        let takes_id = match agent {
            "claude" => matches!(word.as_str(), "--resume" | "-r" | "--session-id"),
            _ => word == "resume",
        };
        if takes_id {
            return words.next().filter(|id| !id.starts_with('-')).cloned();
        }
    }
    None
}

/// Whether an agent's command line is a one-off run (`claude -p`, `codex exec`), not a session a person works in.
fn one_off(agent: &str, args: &[String]) -> bool {
    args.iter().skip(1).any(|word| match agent {
        "claude" => word == "-p" || word == "--print",
        _ => word == "exec",
    })
}

/// The current process table with what an outside agent is told by: names, command lines, folders and users.
fn process_table() -> System {
    let mut sys = System::new();
    sys.refresh_processes_specifics(
        ProcessesToUpdate::All,
        true,
        ProcessRefreshKind::nothing()
            .with_cmd(UpdateKind::Always)
            .with_cwd(UpdateKind::Always)
            .with_user(UpdateKind::Always),
    );
    sys
}

/// The processes above `pid`, nearest first, at most `MAX_ANCESTORS`.
fn ancestors(sys: &System, pid: Pid) -> Vec<Pid> {
    let mut chain = Vec::new();
    let mut cur = sys.process(pid).and_then(|p| p.parent());
    while let Some(parent) = cur {
        if chain.len() >= MAX_ANCESTORS || chain.contains(&parent) || parent.as_u32() == 0 {
            break;
        }
        chain.push(parent);
        cur = sys.process(parent).and_then(|p| p.parent());
    }
    chain
}

/// The agent a process is, among those Bring in sessions can take over.
fn bringable_agent(process: &sysinfo::Process, agents: &[CompiledAgent]) -> Option<String> {
    match_agent(&stem(process.name()), process.cmd(), agents).filter(|agent| BRINGABLE.contains(&agent.as_str()))
}

/// Whether `pid` is a Claude or Codex of this daemon's user that no pane of this daemon runs (`pane_roots`), and the
/// outermost of its agent (a `node` wrapper over Codex's own binary is one agent).
fn outside_agent(sys: &System, pid: Pid, agents: &[CompiledAgent], pane_roots: &[u32], me: Option<&sysinfo::Uid>) -> Option<String> {
    let process = sys.process(pid)?;
    let agent = bringable_agent(process, agents)?;
    if me.is_none() || process.user_id() != me {
        return None;
    }
    let above = ancestors(sys, pid);
    if above.iter().any(|p| pane_roots.contains(&p.as_u32())) {
        return None;
    }
    let under_same = above.first().and_then(|p| sys.process(*p)).and_then(|p| bringable_agent(p, agents)).is_some_and(|parent| parent == agent);
    (!under_same).then_some(agent)
}

/// The Claude and Codex sessions running on this computer outside every pane of this daemon. Slow (reads the process
/// table): only off the event loop, when a person asks.
pub fn agents_elsewhere(agents: &[CompiledAgent], pane_roots: &[u32]) -> Vec<Elsewhere> {
    let sys = process_table();
    let me = sys.process(Pid::from_u32(std::process::id())).and_then(|p| p.user_id()).cloned();
    let mut found: Vec<Elsewhere> = sys
        .processes()
        .iter()
        .filter_map(|(pid, process)| {
            let agent = outside_agent(&sys, *pid, agents, pane_roots, me.as_ref())?;
            let args: Vec<String> = process.cmd().iter().map(|a| a.to_string_lossy().into_owned()).collect();
            if one_off(&agent, &args) {
                return None;
            }
            let host = ancestors(&sys, *pid).iter().filter_map(|p| sys.process(*p)).map(|p| stem(p.name())).find(|name| !is_shell(name) && !NOT_A_HOST.contains(&name.as_str()) && !BRINGABLE.contains(&name.as_str()));
            Some(Elsewhere { session: resumed_in(&agent, &args), agent, pid: pid.as_u32(), started: process.start_time(), cwd: process.cwd()?.to_path_buf(), host })
        })
        .collect();
    found.sort_by_key(|e| std::cmp::Reverse(e.started));
    found
}

/// How long a stopped agent is given to end after it was asked to, and again after it was made to.
const STOP_WAIT: Duration = Duration::from_secs(4);
const STOP_POLL: Duration = Duration::from_millis(100);

/// Whether `pid`, started at `started`, is still running.
fn still_running(pid: Pid, started: u64) -> bool {
    let mut sys = System::new();
    sys.refresh_processes_specifics(ProcessesToUpdate::Some(&[pid]), true, ProcessRefreshKind::nothing());
    sys.process(pid).is_some_and(|p| p.start_time() == started)
}

fn gone_within(pid: Pid, started: u64, wait: Duration) -> bool {
    let until = std::time::Instant::now() + wait;
    while std::time::Instant::now() < until {
        if !still_running(pid, started) {
            return true;
        }
        std::thread::sleep(STOP_POLL);
    }
    !still_running(pid, started)
}

/// Stop the Claude or Codex `pid` that runs outside every pane of this daemon, only while it is still the process that
/// started at `started` and of this daemon's user: it is asked to end first, so it can save, and made to after
/// `STOP_WAIT`. Slow: off the event loop.
pub fn stop_elsewhere(agents: &[CompiledAgent], pane_roots: &[u32], pid: u32, started: u64) -> Result<(), String> {
    let sys = process_table();
    let me = sys.process(Pid::from_u32(std::process::id())).and_then(|p| p.user_id()).cloned();
    let target = Pid::from_u32(pid);
    let Some(process) = sys.process(target).filter(|p| p.start_time() == started) else {
        // It ended already, which is what was asked.
        return Ok(());
    };
    if outside_agent(&sys, target, agents, pane_roots, me.as_ref()).is_none() {
        return Err("that process is not a Claude or Codex session of yours running outside Maiker".into());
    }
    #[cfg(unix)]
    let asked = process.kill_with(sysinfo::Signal::Term).unwrap_or(false);
    #[cfg(not(unix))]
    let asked = false;
    if asked && gone_within(target, started, STOP_WAIT) {
        return Ok(());
    }
    if !process.kill() && still_running(target, started) {
        return Err("it could not be stopped; close it where it runs, then bring it in".into());
    }
    if gone_within(target, started, STOP_WAIT) {
        Ok(())
    } else {
        Err("it is still running; close it where it runs, then bring it in".into())
    }
}

#[cfg(test)]
mod elsewhere_tests {
    use super::*;

    fn args(words: &[&str]) -> Vec<String> {
        words.iter().map(|w| (*w).to_owned()).collect()
    }

    #[test]
    fn reads_the_conversation_a_command_line_resumes() {
        assert_eq!(resumed_in("claude", &args(&["claude", "--model", "opus", "--resume", "abc-1"])), Some("abc-1".into()));
        assert_eq!(resumed_in("claude", &args(&["claude", "-r", "abc-2"])), Some("abc-2".into()));
        assert_eq!(resumed_in("claude", &args(&["claude", "--resume=abc-3"])), Some("abc-3".into()));
        assert_eq!(resumed_in("claude", &args(&["claude", "--resume"])), None);
        assert_eq!(resumed_in("codex", &args(&["codex", "resume", "t-9"])), Some("t-9".into()));
        assert_eq!(resumed_in("codex", &args(&["codex", "resume", "--last"])), None);
        assert_eq!(resumed_in("claude", &args(&["claude"])), None);
    }

    #[test]
    fn passes_over_a_one_off_run() {
        assert!(one_off("claude", &args(&["claude", "-p", "hi"])));
        assert!(one_off("codex", &args(&["codex", "exec", "hi"])));
        assert!(!one_off("claude", &args(&["claude", "--resume", "abc"])));
    }

    #[test]
    fn stopping_a_process_that_already_ended_is_done() {
        // No process has that id and started at 1, so there is nothing left to stop.
        assert_eq!(stop_elsewhere(&[], &[], u32::MAX - 1, 1), Ok(()));
    }
}
