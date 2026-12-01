# Testing

This doc covers what to test, at which level, and how to tell whether a test
proves anything. `AGENTS.md` is the operating contract; this doc holds the
testing practices in depth.

## Test levels

Use the narrowest test that proves the behaviour, then run the full suite.

| Level | Covers | Uses |
| --- | --- | --- |
| Unit | domain rules, pure functions, mappers, validators | plain inputs and outputs, no I/O |
| Service | use cases | fakes for ports (repositories, clock, mailer) |
| Integration | repositories, adapters, migrations, HTTP handlers | a real, isolated instance of the dependency |
| End-to-end | critical user journeys | the built app, driven as a user would |

Most tests should be unit and service tests. Keep end-to-end tests for the few
journeys that must never break.

## What to assert

- **Assert the outcome the user is left with**, not just that something
  changed. A test that checks "a value was written" passes while the value is
  wrong. Assert the exact output, the exact stored record, the exact response
  body, the exact error.
- Assert what was excluded as well as what was included, for filters,
  permissions, and search.
- Test behaviour through public contracts. Don't assert on private functions,
  internal call order, or implementation details that a refactor would change.
- Cover the edges: empty input, a single item, the boundary values, invalid
  input, duplicates, and concurrent or stale updates where they apply.
- A test that passes against broken code proves nothing. When you write a test
  for new behaviour, check that it fails without the change.

## Determinism

- Don't use sleeps, the real clock, randomness without a seed, live network
  calls, or shared mutable state.
- Inject the clock and the id generator. Use a fresh, isolated database or temp
  directory for each test or suite, and clean it up even when the test fails.
- Tests must pass in any order and in parallel.

## Fakes and mocks

- Prefer small in-memory fakes that implement a port over mocks that script
  call sequences.
- Mock only at the boundaries the project owns: its ports. Don't mock the code
  under test or third-party internals.
- Never let a fake drift from the real adapter's contract. Cover the real
  adapter with integration tests.

## Bugs

1. Reproduce the bug with a failing test first, whenever practical.
2. Fix it.
3. Keep the test as a regression guard, and name it after the behaviour, not the
   ticket.

## Rules

- Never delete, skip, or weaken a legitimate test to make a change pass. Change
  a test only when the intended behaviour changed, and state why.
- Keep test names as sentences describing behaviour, for example
  `rejects an expired token` rather than `test3`.
- Structure each test as arrange, act, assert. Put one behaviour in each test.
  Several assertions about that one behaviour are fine.
- Keep fixtures small and local. A shared fixture that every test tweaks is a
  hidden coupling.
- Never put real personal data or secrets in fixtures or snapshots.

## Project-specific: tools and commands

The optional desktop frontend uses the commands and tools recorded in its
stack docs. Keep those checks separate from the Rust verification gate so the
terminal-only build does not require Node or a webview.

The built-in test harness: `cargo test` runs everything (unit tests sit in
`#[cfg(test)] mod` blocks beside the code). UI tests render frames with
ratatui's `TestBackend` and assert on the text and cell styles;
`AGENT_SHOW=1 cargo test <name> -- --nocapture` prints the frames. One test:
`cargo test <name>`.

Tests run in parallel (the default threads). `scripts/test.sh` (Linux and macOS, arguments go to
`cargo test`) gives the run a temp folder of its own and fails if the tests left anything in it,
naming the first 20 leftovers; CI's Linux job runs it. Windows CI still runs one test at a time:
its machines stall when several tests start ConPTY shells at once. A test's folder is a
`maitty_test_support::TempFolder`, removed when it drops, or `.until_test_ends()` for a helper
that hands back a plain path. `TEST_TMP_ROOT` must stay short and outside any git checkout.

### Live chats against the real agents

Every chat test in `cargo test` runs a fake agent, so the gate passes while a Claude Code or Codex
release breaks every real chat. `scripts/live-check.sh` runs the real ones installed on this computer,
through the daemon as the desktop app drives them (`daemon/conversation/tests/live.rs`, `#[ignore]`d):
a chat is started, answers, makes a file change approved through the daemon (Claude Code must ask for
it), and after a daemon restart is resumed with its history and its context. It ends with the agent
command lists below. Run it after either agent updates, after a change to the chat path, and before a
release; a failure there is a bug ticket even when the gate is green. It needs both agents signed in
and spends a few small turns of each plan; `LIVE_ONLY=claude` (or `codex`) runs one.

`scripts/live-terminal-check.sh` does the same for terminal mode: each agent runs in a pane of a
server of its own (desktop alerts off), and the check follows the pane's status. Its startup
questions must show as needs you and starting up alone must end idle, not done; a reply ends done;
a file change must show as needs you by the agent's own hook; after a server restart the pane must
come back in the same conversation without its finish announced again. Run it with the chat check.

### Agent command lists

The window pins the commands an agent will not list (`terminalCommands.ts`, `codexCommands.ts`, `geminiCommands.ts`), and each file names
the version it was checked against (`CLAUDE_COMMANDS_PINNED_FOR`, `CODEX_COMMANDS_PINNED_FOR`,
`GEMINI_COMMANDS_PINNED_FOR`). Whether they still
match the agent installed on this computer is checked by three ignored tests in `maitty-agent-ask`:

```sh
cargo test -p maitty-agent-ask -- --ignored
```

Claude Code: each pinned command is run as `claude -p "/<name>"` in an empty folder with its own empty
`CLAUDE_CONFIG_DIR` (so no real configuration or account is touched; no model is asked), and the test fails naming
every command Claude Code no longer takes. Codex lists its commands only inside its terminal, so its test fails when the
installed Codex is newer than the pinned version, and so does the Gemini CLI one. A command an agent adds cannot be found this way; run the check when
an agent updates, and bring the list and its pinned version up to date. Each test says it was skipped when its agent is
not installed.

### The built desktop package

`scripts/start-package.sh` (a `.deb`, `.rpm` or AppImage) and `scripts/start-package.ps1` (an `.msi` or
`-setup.exe`) take a built package, unpack it without installing it (a `-setup.exe` is installed and uninstalled, on
a CI machine only), start the app with data, config, socket and installed command of its own, and
stop everything they started. A release runs them on every package before anything is published (`release.yml`),
and `test-build.yml` runs them on a branch.

They prove that the packaged app is still running after 15 seconds and that the service it ships was installed and
runs. With `-Over`, the Windows one also proves that the `-setup.exe` updates the last released app in its own folder,
started as the updater starts it. They do not prove that the window drew anything, that an agent or a pane works, or
that a package manager accepts the package.

`apps/gui/src-tauri/tests/release_update.rs` (ignored; `RELEASE_FILES=<folder>`) asks the updater the app ships whether
an older app would take the release's files: every installer in `latest.json` is offered, downloaded and verified with
the app's own key, a changed one is refused, and the AppImage is replaced. `release.yml` publishes nothing until it
passes. It does not install an `.msi`, `.deb` or `.rpm`, and it does not click the app's own update button.

## Project-specific: layout and fixtures

Tests live next to the code they test. Client UI tests build a fake snapshot
with `design_tests::render_with(w, h)` (projects, worktrees, agents in
each state) and drive it with `app.on_key` / `app.act`. Layout tests use
`client/reference_fixture.rs`: `world(stage)` is the reference sample world (affiliate-site,
pixls, maiker) with fix-footer's check at one of its stages, on a pinned clock
(`screen::FIXED_NOW`), and `frame(app, layout, w, h, glyphs)` draws it as text.

`client/screen/flat_tests.rs` holds the flat sidebar, the collapsed column, the status glyphs and the
workspace frames to the v26 TUI design: it draws the sample world at 140×36, 100×30 or 200×40 with a
`TestBackend` and asserts on what a person relies on: the right row, status mark or state, a click
target, nothing cut or overlapping at small sizes (`AGENT_SHOW=1 cargo test <name> -- --nocapture`
prints a frame). No test compares a layout with a saved frame; a new test asserts the behaviour, not
the look (see *what earns a test*).

The website's screenshots are real frames: `client/site_frames.rs` draws made-up app states
(hero, grid, changes, files, inbox, the four looks, shortcut mode, the splash) in `night` and
`day` through the real draw code, on a pinned clock with motion off, and writes each as an HTML
`<pre>` (inline colours, no Nerd Font needed) plus `frames.json`. Its regular test checks every
frame draws; the export runs only on demand, from the repo root on `origin/dev` or later.
Glyphs the site's font may lack come wrapped in `.g` / `.g2` spans; the page needs the CSS in
`client/site_frames/html.rs` to hold them to their cells.

```sh
AGENT_SITE_FRAMES=../maitty-site/site/frames cargo test export_site_frames -- --ignored
```

```powershell
$env:AGENT_SITE_FRAMES='../maitty-site/site/frames'; cargo test export_site_frames -- --ignored
```

Live checks use a nested
server: `AGENT_SOCKET=test maiker`, then `maiker send` / `maiker read` against it.
Tests never touch the user's real config (`AGENT_CONFIG` or in-memory configs).

A test in `maitty-core` that writes or copies a program and then runs it uses `test_support::write_program` or
`copy_program`, never `std::fs::write` or `std::fs::copy`: a file this process holds open for writing can be
inherited by a program another test thread starts at that moment, and running the new one then fails with
"text file busy" on Unix.

A daemon test that finds a pane by its folder names that folder canonically
(`clean_path(root.canonicalize())`). The pane's shell reports the folder's real name at its first
prompt, and the temp folder can be spelled another way (an 8.3 name such as `RUNNER~1` on Windows).

The desktop sidebar's list code is replayed against
`apps/gui/src/features/workspace/listReplay.fixture.json` by `listReplay.test.ts` beside it: the
daemon's list at the window's first read (`list_sessions`), then over 200 `sessions-changed` payloads
with a close that is undone, a lost update (a revision gap, then the whole list), a pane running ssh,
and a daemon restart (revision back to 1, every restored pane renumbered from 1, so an old number
comes back as another program and one is not listed again). The test emits each payload into the
real `useSessionSync`, conversations query and `useSessionList` on fake timers, with the daemon
answering `list_sessions`, and fails if a row leaves without a removal reason before a full read, at
least 10 seconds after the miss, confirms it gone. The fixture is built, not recorded: `node
scripts/build-list-replay.ts` in `apps/gui` writes it, so change the script, not the JSON. To record
one from a real daemon instead, run the app from source (`pnpm desktop:dev`), temporarily make
`loadConversations` in `api/daemon.ts` (its first answer) and `applySnapshot` in `useSessionSync.ts`
push `{ after, event, payload }` (milliseconds since the last step, `list_sessions` or
`sessions-changed`, the raw snapshot) onto an array on `window`, copy it out from the devtools console with
`copy(JSON.stringify({ source: 'recorded …', steps }))`, and drop the edits. Set `source` to say
where and when it was recorded, and update the pane numbers the test names for its scenario.

### Chat turn records

`crates/maitty-core/src/daemon/conversation/tests/golden.rs` runs whole turns (a message, tools,
an approval, a cancel) against the fake Codex and Claude programs and compares what a person
would see (history, open and answered requests, status) with a saved record in `tests/golden/`.
The records are what a provider adapter must keep producing while the code behind it changes.
Clock readings and identities the daemon makes up are replaced by placeholders. When behaviour
is meant to change, rewrite the records with `GOLDEN_UPDATE=1 cargo test -p maitty-core golden`
and review the diff like code. Never rewrite one only to make a test pass.

## Project-specific: testing over ssh (fake-ssh)

Anything that reaches another machine is tested through a stand-in for `ssh`, never a real
server. `apps/tui/examples/fake-ssh.rs` is a small program (no `sh`, except in `remote-sh` mode, so it runs the same on
Windows, Linux and macOS): point `AGENT_SSH` at it and it ignores the host and every option,
then runs the real `maiker proxy` against the socket the test chose. `cargo test` builds it
with the tests (`apps/tui/tests/fake_ssh.rs` builds it itself when run with `--test`). The code that
builds and locates the shim (`fake_ssh()`) and runs a command with a time limit (`output_within()`)
is in `crates/maitty-test-support`, a dev-dependency any crate's tests can use, with `Sandbox`: a
private daemon's environment, the shim's per-machine arguments (`--mode`, `--maiker`, `--env`,
`--calls`, which let one process hold several machines), and killing the last connection. The
desktop host's `hub` tests use it.
The host also has an end-to-end test without a window (`hub/tests/end_to_end.rs`): a real daemon for
this computer and two behind the shim, the hub and the same `react` the window's glue runs; it checks
snapshots per machine, typing, a pane's replay, and a pane replayed again after one machine's link is
killed while the others are never touched.

| `AGENT_FAKE_SSH_MODE` | The shim |
| --- | --- |
| `proxy` (default) | runs `$AGENT_FAKE_SSH_MAITTY proxy`; the connection works |
| `noise` | prints login text on stdout, then behaves as `proxy` (which writes the stream marker, so the client skips the text) |
| `noise-only` | prints login text and exits, with no marker |
| `noise-flood` | prints more login text than the client skips (over 64 KiB), with no marker |
| `old` | behaves as a `proxy` from before the stream marker: the real proxy, minus the marker |
| `auth-fail` | prints `Permission denied (publickey).` on stderr, exits 255 (a refused key) |
| `needs-person` | prints `Permission denied (password,keyboard-interactive).` on stderr, exits 255 (a login that needs a person) |
| `hang` | says nothing and never exits |
| `mismatch` | answers the handshake with a protocol version older than this build accepts (`COMPATIBLE_SINCE - 1`) |
| `mismatch-newer` | answers the handshake with a protocol version one ahead (`PROTOCOL_VERSION + 1`) |
| `exit` | exits 0 at once, before any frame |
| `unreachable` | prints `ssh: connect to host box port 22: Connection refused` on stderr, exits 255 |
| `not-installed` | prints `bash: maiker: command not found` on stderr, exits 127 |
| `remote-sh` | runs the remote command through the host's `sh -c` in a fake remote home (`--home=`); see below |
| `require-pipes` | behaves as `proxy`, but exits 3 if its stdin or stdout is a terminal (a custom transport must get plain pipes) |
| `capture-argv` | appends each argument it was called with, one per line then `--`, to `--argv-log=<file>`, then behaves as `proxy` |
| `capture-hello` | writes the client's first frame to the file `AGENT_FAKE_SSH_HELLO` names, answers a Welcome, exits |

In `proxy`, `noise` and `old` modes a call whose remote command ends in ` --version` (the Machines
dialog's probe and first login) answers `maiker 0.0.0-fake` and exits 0; the other modes fail or hang
for it as they do for a proxy.

The shim is also a machine's custom transport: put its path first in `via`, with `--mode=` and the rest in
the later entries, and the remote command arrives as its last argument. The tests that run it
(`custom_transport` in `apps/tui/tests/fake_ssh.rs`: end to end through a local pipe, no marker,
`Permission denied` with 255, exit 127, a hang dropped by a timeout with its process gone, plain pipes, the
argv the transport is given) are `cfg(unix)`: a transport is unsupported on Windows, so there they only
compile. Validation, argv construction, classification and the Windows refusal are pure tests that run on
every host. The daemon's login-PATH probe (`login_path.rs`) is split the same way: its parsing and merging
run everywhere, and the tests that start a shell are `cfg(unix)`.

`AGENT_FAKE_SSH_LOG` names a file that receives the arguments the shim was called with, one
per line, to assert how the client builds its ssh command.

Several machines in one process put each machine's settings in the shim's arguments, which win
over the environment: `--mode=`, `--maiker=`, `--env=KEY=value` (repeatable), and `--calls=<file>`,
which appends a line `<shim pid> <proxy pid>` per call (the proxy's is 0 when none ran). A test
counts dials from it, and kills both pids to cut a live line the way a dead link does. Like ssh,
the shim passes `--attach-only` on to `maiker proxy` when the remote command ends with it.
`--argv-log=<file>` also records the arguments of each `proxy` call, so a test can tell a dial that
may start the daemon from an attach-only one. On Windows a daemon that a proxy starts keeps the shim's
pipe open, so a test that cuts the line starts the daemon apart first.

`remote-sh` is for the install script: the shim runs the remote command (the last argument) through the
host's POSIX `sh -c` with `HOME` set to the folder `--home=<dir>` names (its `bin` first on `PATH`, where a
test puts a fake `uname` and fake installed apps) and stdin passed through, so the real script runs against
a temporary filesystem. `--argv-log=<file>` appends each remote command (newlines as `\n`), so a test can
assert what was or was not sent (the install script is the only thing that runs `mktemp`).
`client/machine_update_tests.rs` drives `machine update` with it in-process: missing, too old, matching and
newer, the prompt, a short upload, a file that will not run, a destination that cannot be made, a
destination with spaces and a quote, a Windows-like and an unsupported `uname`, and a bad checksum on a
fetched release (a fake `Releases`, so no test touches the network). They need a POSIX `sh` with `wc mv
chmod mktemp cat dirname tr cut` on `PATH` (any Linux or macOS host; Git for Windows' `sh` on Windows) and
print `skipped:` and pass when there is none. The rest of the machine-update logic (the `uname` parser,
version compare, the decision table, the exit-code table, archive listing checks, checksums, asset names)
is pure and runs everywhere. The one unix-only assertion (the `0755` mode) is `#[cfg(unix)]`.
`client/remote_image_tests.rs` sends a pasted image the same way (ADR 0007): the real paste script
runs in the fake home, and the tests check that the file arrives whole and private, that two pastes are two
files, that an image over 25 MB never starts ssh, that a machine reached by a custom transport is told it
needs ssh, and that a failed login says so and keeps nothing. The script itself is also run directly
(`maitty-machines`' `remote_paste` tests: a short upload is not kept, a bad name writes nothing, old pastes are
cleared, only pastes are cleared). They need `sh` with `wc mv mktemp cat tr printf rm mkdir find` and print
`skipped:` and pass when there is none.

`client/cli_machine_tests.rs` runs the one-shot commands in-process against a real daemon behind the shim, the
way `--on build` reaches it: a `[[machines]]` entry whose `ssh_args` carry `--mode=`, `--maiker=`, `--env=`
and `--calls=` is resolved with `resolve_machine`, and the shim program is passed in. It covers new, split,
focus, popup, close, send, `wait --regex`, read, the `ls` text and JSON tags, `ls --all` with a machine that
answers and one that is down or locked, the one-line fixes (`needs a login`, `has no app`, `is not running`),
`kill-server`, and the rule that a named machine needs an explicit pane (the shim's call count proves nothing
was dialled). A configured machine cannot be named through the binary on Windows, because the config
directory there is not taken from the environment and `AGENT_CONFIG` ignores `config.local.toml`; the
binary-level tests in `fake_ssh.rs` cover what needs no machine (an unknown name is exit 2 with the
`[[machines]]` hint, `--on` with `--remote`, `--on` on a command that ignores it) and that `--remote ls`
is unchanged. The pane-token rule is `a_local_pane_token_never_reaches_another_machine_s_daemon`. Tests never
dial this computer's own daemon and never set `AGENT_TERM_ID` on the shared test process.

`client/doctor_machine_tests.rs` runs `doctor`'s machine checks (`cli/doctor_machines.rs`) against the shim: a good
machine gets five passing lines (the shim answers `--version` as `0.0.0-fake` and the login-PATH script as
`/fake/bin/maiker`; the test passes `0.0.0` as this computer's version), `mismatch` fails the protocol line with
the update hint, `auth-fail` gives one failed line, the skip and the options, and `hang` finishes within a small
budget passed to `check_all` with the shim process gone afterwards. Three hanging machines checked in parallel
must finish in well under the sum of their budgets. The line texts and the skip rule are pure tests in the module.

`client/mcp_machine_tests.rs` runs the MCP tools (`Server::call`) against the same kind of daemon: list, read,
send and wait on a machine's panes with `machine/id` ids, ids round-tripping, a machine that is not opened
(`machine_not_enabled`, call count unchanged), an unknown machine, start/answer/interrupt
(`unsupported_for_remote`), and `machine = "all"` with one machine down. This computer's daemon is not dialled:
`Reach::new` takes the stand-in that answers the calling pane's grant probes, so a read-only caller is tested
without touching a real daemon (the call count proves nothing was dialled), and the probes' answers are pinned
against the real grant check in `daemon/logic_tests.rs`. The routing table and the cleaning are pure tests in
`cli/mcp/machines.rs`.

The `supervised` tests in `fake_ssh.rs` drive `link::Links` and a `Connections` registry the
way the event loop does, against real daemons: a killed line shows reconnecting then connected
and the pane replays with the same pane id; one machine dying leaves another answering; the
`auth-fail`, `mismatch` and `hang` shims give needs-login, needs-update and an unreachable
machine that is dialled again with its hung ssh killed; no daemon means unreachable and no daemon
started; a refused machine stays parked until a retry. They use tiny backoff and no sleeps for
correctness; a timeout only turns a hang into a failure. The watchdog and the state machine are
unit tests (`connections.rs`, `link/state.rs` in `maitty-machines`) with durations of tens of
milliseconds and no clock.

`client/remote_status_tests.rs` is the same pattern from inside the client: a real daemon behind the
shim, a pane that reports through `maiker hook`, and the window's model of that machine checked
against the daemon's status for the first report and the next. It builds the `maiker` binary and
the shim itself, as `fake_ssh.rs` does.

`client/machine_flow/tests.rs` drives the Machines dialog with its keys against the shim and real
daemons: adding from the picker (one `[[machines]]` entry in a sandbox's `config.local.toml`, the synced
file byte for byte as it was, a duplicate name numbered, a hostile target refused before anything runs),
the probe (a bad host shows ssh's error, a hung ssh is ended by the limit and by `Esc` and the child is
gone, a host that logs in is added with no popup), the first login (`Command::Popup` to this computer with
the interactive line, the machine dialled when the popup pane closes, `needs login` with the fix when the
login still fails), removing (config, supervisor, sidebar, daemon id, saved layout lane, and the remote
daemon's pane still alive over a second connection), that what a removed machine's daemon or supervisor
says afterwards does not bring it back (handed to the window directly, with no daemon), and retrying a
refusal. Its one frame test (`AGENT_SHOW=1 cargo test -p maitty-terminal-client machine_flow -- --nocapture`
prints it at 80x24 and 100x30) draws an unreachable machine: the typed target stays in the field, nothing
is added, and no step or `MACHINE ADDED` is drawn. The other frames of the dialog are
`client/screen/machines_tests.rs` (`AGENT_SHOW=1 cargo test machines_tests -- --nocapture` prints them
at 80x24, 100x30 and 160x45).

### The Machines dialog by hand

No test drives a real terminal, so look once with a nested server and the shim:

1. `cargo build --bin maiker --example fake-ssh`. Make a folder `lookat` and put a copy of
   `target/debug/examples/fake-ssh` (`.exe` on Windows) in it named `ssh` (`ssh.exe`).
2. In a scratch shell, point everything at a private daemon and put the shim first on the path:
   `AGENT_SOCKET=lookat`, `AGENT_DATA_DIR=<lookat>/data`, `AGENT_CONFIG=<lookat>/config.toml`,
   `AGENT_FAKE_SSH_MAITTY=<path to target/debug/maiker>`, `PATH=<lookat>:$PATH` (PowerShell:
   `$env:NAME = ...`). A machine added in the dialog is reached with plain `ssh`, which is now the
   shim, and the shim runs `maiker proxy` against that same private daemon.
3. Run `target/debug/maiker`, press the leader, then `w`. Type `box` and Enter: the field keeps `box`,
   one line under it says `Connecting to box…` with the working spinner turning (no steps, no
   `MACHINE ADDED` screen), then the dialog is back on its list with `box` chosen under `YOUR MACHINES`
   as `connecting` and then `connected`, the input empty and `Added box. … Connecting.` at its foot,
   and its group is in the sidebar. `<lookat>/config.local.toml` holds one `[[machines]]` entry (`name = "box"`,
   `target = "box"`) and `config.toml` is untouched.
4. `Tab`, `x`, Enter removes it: its group leaves the sidebar and the entry leaves the file, and the
   daemon's sessions are still there.
5. Popup path: quit, set `AGENT_FAKE_SSH_MODE=needs-person`, start `maiker`, add `box` again. The probe
   fails with a login that needs a person, the dialog closes with the toast `Added box. Sign in in the popup.`
   and the shared sentence (`box asks for a password or a second code, …`), and a popup runs the interactive line
   (the shim prints `Permission denied` and the popup closes). The machine then shows `needs login`
   with its fix. With `auth-fail` (a refused key) no popup opens: the dialog is back on its list with
   `box` chosen and says "Added box. box refused your key: run `ssh-copy-id box` in a terminal, then try again."; `r` tries again. With `not-installed` it is added and chosen the same way with the
   `Maiker isn't installed on box` sentence, and `u install` in the bar once its state says so. Set `AGENT_FAKE_SSH_MODE=unreachable` instead and nothing is added: `box` stays in the field and
   the shared `Can't reach box` sentence (with ssh's `Connection refused` line) stands right under it in red, where the
   `user`/`host` line was; typing or Backspace brings that line back. `hang` shows `Connecting to box…` until `Esc` (or 12 s).
6. With a real host (no shim): leader `w`, pick a host from your `~/.ssh/config`, answer ssh's
   prompts in the popup if it opens one.

`Sandbox` in `fake_ssh.rs` gives each test its own socket, data folder and config, removes
`AGENT_TERM_ID` and `AGENT_PANE_TOKEN` (so a suite run inside a pane does not speak as that
pane), stops its daemon on drop, and captures output to files, not pipes: a daemon started by
the command keeps a pipe open on Windows. Copy that pattern for a new remote test.

## Project-specific: what earns a test

A test earns its place when breaking the behaviour it guards would hurt someone and no other test
would notice. The suite is kept small enough that a design change rewrites a handful of tests, not
hundreds.

Keep a test that guards:

- an agent's status and the one writer that decides it (ADR 0003);
- sessions surviving a client closing, crashing or detaching, and the daemon restarting;
- the protocol: every message's round trip, and which versions talk to each other;
- security: ssh arguments, host keys, secrets kept out of output, paths from outside;
- saved data loading, including old shapes, and never being lost;
- Windows behaviour (paths, short names, pipes, shells);
- a bug that once shipped, named after the behaviour;
- anything in *required coverage* below.

Don't keep, and don't write:

- a test that pins wording, a CSS class, a colour or a pixel or cell position, unless the text is a
  contract another program reads (the wire, a CLI's output, a file format) or the test guards a
  design token rule (`corners.test.ts`);
- a second test of a behaviour another test already proves, at another level or through another
  path; keep the one closest to the user;
- near-identical cases written out one by one; fold them into one table test;
- a test of code with no logic of its own: a constructor, a getter, a re-export, a type alias;
- a test that scripts the order of calls on a mock;
- a test of a screen, flag or path that no longer exists.

Deleting a test this section rules out is not weakening the suite, as long as the behaviour it
named is still guarded or is not worth guarding. Say which in the commit.

## Project-specific: required coverage

- Status detection (`daemon/scan.rs`, hook handling): every agent's
  working / needs-you / done transitions.
- Protocol: round-trip of every message through msgpack.
- Checks: exit code, timeout and spawn failure map to one `CheckState` (table test in
  `daemon/check.rs`); the output cap cuts on a character boundary; a saved pane without the
  check fields still loads.
  The runner (`run_check`) is tested with real shells: pass, fail, timeout (and no child left
  running), missing command, a scrubbed environment; the daemon hook-in in `daemon/logic_tests.rs`.
  Several checkpoints run there too, with a stand-in resolver (`Daemon::resolver`) for the
  approval and never gates. Stale passes use a real temporary git repo and call the git
  poll's probe directly (`stale_probes` then `check_stale::probe`), with no sleeps.
- Key handling: every default binding resolves to an action, and new keys don't
  collide.
- Every popup: a render test that it opens, fits at 100×30, and closes on Esc.
- Themes: the contrast audit test covers every built-in theme.
- Daemon logic: `crates/maitty-core/src/daemon/logic_tests.rs` drives a real `Daemon` (`Daemon::new`) with real
  shell panes; new daemon logic comes with a test there.

## Project-specific: interaction performance

Native Pi/OMP/OpenCode/Kilo adapters also run without an installed agent, network, or real
status socket: `node --experimental-vm-modules --test crates/maitty-terminal-client/src/cli/integrations.test.mjs`.
The VM supplies the process-launch boundary and executes the bundled adapters.
Cover nested dialogs, event ordering, helper versus parent completion, unrelated
sessions, reporting failures/recovery and inert behavior outside Maiker. CI runs
these adapter tests on Windows and Linux; Node's VM flag is test-only.
Cover OpenCode TUI V1/V2 selection, initial idle, shared-backend isolation and
disposal. Exercise OMP retry/continuation timers deterministically. Rust tests
validate Kimi/Mastracode config shapes, OpenCode JSONC retention/migration, all
29 process identities, all 22 bundled screen manifests and Codex's wrapped footer
with/without completion hooks. Use the exact screenshot footer as a regression.

Run `cargo test --release session_interactions_under_heavy_output -- --ignored --nocapture`
for the opt-in interaction benchmark. It feeds eight panes with output while
interleaving acknowledged session switches, scrollback and resize/rewrap. It
checks focus, pane bounds, scrollback and retained output. Ordinary CI excludes
this timing measurement; there is no machine-dependent pass threshold.

Windows TestBackend measurement on 2026-10-15: 960 output messages, 4,300,800 bytes.

| Operation | p50 | p95 | Maximum |
| --- | --- | --- | --- |
| Session switch and draw | 3.896 ms | 7.881 ms | 8.405 ms |
| Scroll and draw | 0.212 ms | 0.529 ms | 0.547 ms |
| Resize, rewrap and draw | 3.799 ms | 6.644 ms | 7.404 ms |
| Eight-pane output burst | 0.484 ms | 0.733 ms | 1.027 ms |

These are optimized app/TestBackend timings with simulated daemon acknowledgements,
not native terminal presentation, IPC latency or live-agent measurements. Check
subjective smoothness separately in the normal terminal with real sessions.
