//! The host over a real pseudo-terminal: a pane keeps running after its daemon lets go, and the
//! next daemon gets its output and its input back.

use super::host::serve_for_test;
use super::link::{Event, Keep, Link};
use super::wire::{ToHost, write_frame};
use interprocess::local_socket::prelude::*;
use interprocess::local_socket::{ConnectOptions, ListenerOptions, Name};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Long enough for a cold PowerShell under ConPTY on a busy CI runner.
const WITHIN: Duration = Duration::from_secs(60);

pub(crate) type Seen = Arc<Mutex<Vec<Event>>>;

pub(crate) struct Host {
    id: String,
    name: Name<'static>,
    _dir: maitty_test_support::TempFolder,
}

/// This process is the daemon: it listens on the daemon's socket and keeps whoever connects, as the
/// daemon does. Windows keeps a caller waiting until the one before it is taken.
fn listen_as_the_daemon(name: Name<'static>) {
    let listener = ListenerOptions::new().name(name).create_sync().unwrap();
    std::thread::spawn(move || {
        let mut taken = Vec::new();
        for stream in listener.incoming() {
            taken.push(stream);
        }
    });
}

pub(crate) fn host() -> Host {
    let dir = maitty_test_support::TempFolder::new("pane-host");
    static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let id = format!("{}-panes-test-{}-{n}", env!("APP_COMMAND"), std::process::id());
    let name = maitty_ipc_transport::socket_name(&id, Some(dir.path())).unwrap();
    let daemon = maitty_ipc_transport::socket_name(&format!("{id}-daemon"), Some(dir.path())).unwrap();
    listen_as_the_daemon(daemon.clone());
    serve_for_test(name.clone(), daemon).unwrap();
    Host { id, name, _dir: dir }
}

pub(crate) fn attach(host: &Host) -> (Link, Vec<super::HostedPane>, Seen) {
    let stream = ConnectOptions::new()
        .name(host.name.clone())
        .connect_sync()
        .unwrap();
    let seen: Seen = Arc::default();
    let into = seen.clone();
    let (link, panes) = Link::over(stream, move |event| into.lock().unwrap().push(event)).unwrap();
    (link, panes, seen)
}

fn output_of(seen: &Seen, id: u32) -> String {
    let bytes: Vec<u8> = seen
        .lock()
        .unwrap()
        .iter()
        .filter_map(|e| match e {
            Event::Output(of, data) if *of == id => Some(data.clone()),
            _ => None,
        })
        .flatten()
        .collect();
    String::from_utf8_lossy(&bytes).into_owned()
}

fn wait_until(what: &str, mut done: impl FnMut() -> bool) {
    let started = Instant::now();
    while !done() {
        assert!(started.elapsed() < WITHIN, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Wait for `text` in the pane's output, answering its cursor queries as the daemon does:
/// ConPTY asks where the cursor is when it starts and waits for the answer.
fn wait_for_output(link: &Link, seen: &Seen, id: u32, text: &str) {
    let mut answered = 0;
    wait_until(text, || {
        let output = output_of(seen, id);
        let asked = output.matches("\x1b[6n").count();
        for _ in answered..asked {
            link.send(ToHost::Write { id, data: b"\x1b[1;1R".to_vec() });
        }
        answered = asked;
        output.contains(text)
    });
}

/// Prints `first`, reads a line, prints `got-<line>`, and ends.
fn echo_back() -> portable_pty::CommandBuilder {
    #[cfg(windows)]
    // Not -NonInteractive: it turns reading a line into an error.
    let argv = ["powershell.exe", "-NoProfile", "-Command", "Write-Output first; $l = [Console]::In.ReadLine(); Write-Output \"got-$l\""];
    #[cfg(not(windows))]
    let argv = ["sh", "-c", "echo first; read l; echo got-$l"];
    portable_pty::CommandBuilder::from_argv(argv.iter().map(Into::into).collect())
}

fn keep() -> Keep {
    Keep { token: "secret".into(), process: "sh".into() }
}

#[test]
fn a_pane_outlives_its_daemon_and_the_next_one_gets_its_output_and_input() {
    let host = host();
    let (first, panes, seen_first) = attach(&host);
    assert!(panes.is_empty());
    first.spawn(7, &echo_back(), 24, 80, 64 * 1024, &keep()).unwrap();
    wait_for_output(&first, &seen_first, 7, "first");
    // The daemon goes; the host keeps the pane and hands it to the next one.
    drop(first);
    let (next, panes, seen_next) = attach(&host);
    let pane = panes.iter().find(|p| p.id == 7).expect("the host still has the pane");
    assert_eq!(pane.exited, None, "the pane is still running");
    assert!(String::from_utf8_lossy(&pane.output).contains("first"), "its output was kept");
    let kept: Keep = rmp_serde::from_slice(&pane.keep).unwrap();
    assert_eq!(kept, keep());
    next.send(ToHost::Write { id: 7, data: b"yes\r".to_vec() });
    wait_for_output(&next, &seen_next, 7, "got-yes");
    wait_until("the exit", || {
        seen_next.lock().unwrap().contains(&Event::Exited(7, false))
    });
    assert!(!output_of(&seen_first, 7).contains("got-yes"), "only the daemon that took over is told");
}

#[test]
fn a_forgotten_pane_is_ended_and_gone_from_the_list() {
    let host = host();
    let (link, _, seen) = attach(&host);
    link.spawn(3, &echo_back(), 24, 80, 1024, &keep()).unwrap();
    wait_for_output(&link, &seen, 3, "first");
    link.send(ToHost::Forget { id: 3 });
    drop(link);
    let started = Instant::now();
    loop {
        let (_, panes, _) = attach(&host);
        if panes.is_empty() {
            break;
        }
        assert!(started.elapsed() < WITHIN, "the forgotten pane is still listed");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// The daemon's loop takes nothing while it waits for the answer, so a pane that prints without
/// end must not stand between them.
#[test]
fn a_pane_starts_while_another_floods_a_daemon_that_takes_no_output() {
    let host = host();
    let stream = ConnectOptions::new().name(host.name.clone()).connect_sync().unwrap();
    let (taken, take) = std::sync::mpsc::sync_channel::<Event>(1);
    let (link, _) = Link::over(stream, move |event| {
        let _ = taken.send(event);
    })
    .unwrap();
    link.spawn(1, &flood(), 24, 80, 1024, &keep()).unwrap();
    // Long enough for the flood to fill everything between the two that holds a limit.
    std::thread::sleep(Duration::from_secs(1));
    let started = Instant::now();
    link.spawn(2, &echo_back(), 24, 80, 1024, &keep()).expect("the second pane starts");
    assert!(started.elapsed() < Duration::from_secs(9), "it was not waited out: {:?}", started.elapsed());
    for id in [1, 2] {
        link.send(ToHost::Forget { id });
    }
    drop(take);
}

/// Prints without end.
fn flood() -> portable_pty::CommandBuilder {
    #[cfg(windows)]
    let argv = ["powershell.exe", "-NoProfile", "-Command", "while ($true) { 'x' * 4000 }"];
    #[cfg(not(windows))]
    let argv = ["yes", "a line that is printed over and over again, faster than it is read"];
    portable_pty::CommandBuilder::from_argv(argv.iter().map(Into::into).collect())
}

#[test]
fn a_program_that_cannot_start_is_an_error_and_no_pane() {
    let host = host();
    let (link, _, _) = attach(&host);
    let missing = portable_pty::CommandBuilder::new("no-such-program-anywhere-at-all");
    assert!(link.spawn(5, &missing, 24, 80, 1024, &keep()).is_err());
    let (_, panes, _) = attach(&host);
    assert!(panes.is_empty());
}

#[test]
fn a_pane_id_already_running_is_refused() {
    let host = host();
    let (link, _, seen) = attach(&host);
    link.spawn(9, &echo_back(), 24, 80, 1024, &keep()).unwrap();
    wait_for_output(&link, &seen, 9, "first");
    assert!(link.spawn(9, &echo_back(), 24, 80, 1024, &keep()).is_err());
    link.send(ToHost::Forget { id: 9 });
}

/// What the pane's program of the test below is given.
const INTRUDER_ID: &str = "PANE_HOST_TEST_INTRUDER_ID";
const INTRUDER_DIR: &str = "PANE_HOST_TEST_INTRUDER_DIR";
/// The other pane, which the intruder writes to.
const VICTIM: u32 = 11;
const INTRUDER: u32 = 12;

/// Not a test of its own: run in a pane by the test below, where it plays a program that connects
/// to the host and writes to another pane. It says whether the host kept the connection.
#[test]
fn a_program_in_a_pane_writing_to_another_pane() {
    let (Ok(id), Ok(dir)) = (std::env::var(INTRUDER_ID), std::env::var(INTRUDER_DIR)) else { return };
    let name = maitty_ipc_transport::socket_name(&id, Some(std::path::Path::new(&dir))).unwrap();
    let stream = ConnectOptions::new().name(name).connect_sync().unwrap();
    let (mut input, mut output) = stream.split();
    write_frame(&mut output, &ToHost::Hello { version: super::wire::HOST_VERSION }).unwrap();
    super::wire::read_frame::<super::wire::FromHost>(&mut input).unwrap().expect("anyone may say hello");
    // The host may already have closed the connection when the next ones are written.
    let _ = write_frame(&mut output, &ToHost::Write { id: VICTIM, data: b"intruder\r".to_vec() });
    let _ = write_frame(&mut output, &ToHost::List);
    match super::wire::read_frame::<super::wire::FromHost>(&mut input) {
        Ok(Some(_)) => println!("host-obeyed"),
        Ok(None) | Err(_) => println!("host-refused"),
    }
}

#[test]
fn a_program_in_a_pane_cannot_write_to_another_pane_through_the_host() {
    let host = host();
    let (link, _, seen) = attach(&host);
    link.spawn(VICTIM, &echo_back(), 24, 80, 64 * 1024, &keep()).unwrap();
    wait_for_output(&link, &seen, VICTIM, "first");
    let exe = std::env::current_exe().unwrap().into_os_string();
    let mut intruder = portable_pty::CommandBuilder::from_argv(vec![
        exe,
        "--exact".into(),
        "pane_host::tests::a_program_in_a_pane_writing_to_another_pane".into(),
        "--nocapture".into(),
    ]);
    intruder.env(INTRUDER_ID, &host.id);
    intruder.env(INTRUDER_DIR, host._dir.path());
    link.spawn(INTRUDER, &intruder, 24, 80, 64 * 1024, &keep()).unwrap();
    // macOS does not say which process is at the other end, so the host can't tell there.
    let answer = if cfg!(target_os = "macos") { "host-obeyed" } else { "host-refused" };
    wait_for_output(&link, &seen, INTRUDER, answer);
    if cfg!(target_os = "macos") {
        link.send(ToHost::Forget { id: VICTIM });
        return;
    }
    // The daemon's own writing still arrives, and is the first the pane reads.
    link.send(ToHost::Write { id: VICTIM, data: b"daemon\r".to_vec() });
    wait_for_output(&link, &seen, VICTIM, "got-daemon");
    assert!(!output_of(&seen, VICTIM).contains("intruder"));
}

#[test]
fn only_the_daemon_gives_orders_and_anyone_may_end_a_host_no_daemon_runs() {
    let dir = maitty_test_support::TempFolder::new("pane-host-orders");
    let name = maitty_ipc_transport::socket_name(&format!("{}-orders-{}", env!("APP_COMMAND"), std::process::id()), Some(dir.path())).unwrap();
    let (me, other) = (std::process::id(), std::process::id() + 1);
    let write = ToHost::Write { id: 1, data: Vec::new() };
    let may = |order: &ToHost, peer| super::host::may_order(order, peer, &name);
    assert!(!may(&write, Some(me)) && may(&ToHost::Shutdown, Some(other)), "no daemon runs");
    listen_as_the_daemon(name.clone());
    if cfg!(target_os = "macos") {
        return;
    }
    assert!(may(&write, Some(me)) && may(&ToHost::Shutdown, Some(me)), "the daemon may");
    assert!(!may(&write, Some(other)) && !may(&ToHost::Shutdown, Some(other)) && !may(&ToHost::List, Some(other)));
    assert!(may(&write, None), "a peer the system does not name is let in");
}

/// A chat's agent is spoken to in lines on pipes: it too outlives its daemon, which then gets
/// what it said and can answer it.
#[test]
fn a_program_on_pipes_outlives_its_daemon_and_takes_the_next_ones_line() {
    let host = host();
    let (first, _, seen_first) = attach(&host);
    assert!(first.runs_pipes());
    let command = echo_back();
    let env = std::env::vars_os().collect();
    first.spawn_piped(21, command.get_argv().clone(), None, env, 64 * 1024, b"note".to_vec()).unwrap();
    wait_until("the first line", || output_of(&seen_first, 21).contains("first"));
    drop(first);
    let (next, panes, _) = attach(&host);
    let pane = panes.iter().find(|p| p.id == 21).expect("the host still has it");
    assert!(pane.piped && !pane.trimmed && pane.exited.is_none());
    assert!(String::from_utf8_lossy(&pane.output).contains("first"));
    assert_eq!(pane.keep, b"note");
    next.send(ToHost::Mark { id: 21, keep: b"turn two".to_vec() });
    let (after, panes, _) = attach(&host);
    let pane = panes.iter().find(|p| p.id == 21).expect("still there");
    assert!(pane.output.is_empty() && !pane.trimmed, "the kept output starts at the mark");
    assert_eq!(pane.keep, b"turn two");
    drop((after, next));
    let (next, _, seen_after) = attach(&host);
    next.send(ToHost::Write { id: 21, data: b"yes\n".to_vec() });
    wait_until("the answer", || output_of(&seen_after, 21).contains("got-yes"));
    wait_until("the exit", || seen_after.lock().unwrap().contains(&Event::Exited(21, false)));
    next.send(ToHost::Forget { id: 21 });
}
