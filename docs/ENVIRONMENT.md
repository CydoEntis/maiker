# Environment and configuration

This doc covers how the project is configured, how a new machine gets it
running, and how environments differ. `AGENTS.md` is the operating contract;
this doc holds the environment practices in depth.

## Configuration rules

- Configuration comes from the environment. Code is identical across local, CI,
  staging, and production. Only config changes between them.
- **Load once, validate once.** A single config module reads the environment at
  startup, validates it with a schema, and exports a typed object. The app
  fails fast with a clear message when a required value is missing or invalid.
- Nothing else reads environment variables directly (`process.env`,
  `import.meta.env`, `os.environ`). Everything imports the typed config.
- Give optional values their defaults in the config module, not at the call
  site.
- Name variables in `UPPER_SNAKE_CASE`, grouped by prefix (`DATABASE_URL`,
  `STRIPE_SECRET_KEY`, `FEATURE_EXPORT_ENABLED`).
- Variables exposed to a client bundle (`VITE_*`, `NEXT_PUBLIC_*`, and similar)
  are public. Only non-secret values get the public prefix. See
  [SECURITY](SECURITY.md).

## `.env` files

- Commit `.env.example`. It lists every variable the app reads, each with a
  placeholder value and a one-line comment.
- Never commit real `.env` files. They are listed in `.gitignore`.
- Adding, renaming, or removing a variable updates the config schema,
  `.env.example`, and this doc's variable table in the same change.

```bash
# .env.example
# Postgres connection string for the app role (not the admin role).
DATABASE_URL=postgres://user:password@localhost:5432/app
# Public: base URL the client uses for API calls.
VITE_API_URL=http://localhost:3000
```

## Local setup

A new contributor or agent gets from a fresh clone to a running app and a green
test suite by following *Project-specific: setup*, and nothing else. When setup
changes, update those steps in the same change. If a step can be scripted,
script it.

## Project-specific: prerequisites

The optional Tauri desktop build requires the platform tools and webview
runtime listed in `docs/stack/tauri.md`. These are not prerequisites for the
Rust CLI/TUI build or `cargo install --path apps/tui`.

Rust stable (edition 2024, so 1.85+) with `cargo`; for the cross-checks, the
`x86_64-unknown-linux-gnu` and `aarch64-apple-darwin` targets
(`rustup target add …`). Optional at runtime: `git`, `gh` (opening a PR from Changes), the
agent CLIs you want to run, a Nerd Font for icons.

CI installs the current stable toolchain on every run, so a new Rust release can bring a clippy
lint that an older local toolchain never shows. When CI fails the clippy step on code the gate
passed locally, run `rustup update stable` and the gate again before changing anything.
`scripts/release.sh` needs `cargo`, `git` and `gh` on `PATH` for its own steps, so run it where
they are: on a host that keeps Rust in a container, from inside that container.

## Project-specific: setup

```sh
git clone https://github.com/CydoEntis/maiker && cd maiker
cargo build
cargo test
cargo install --path apps/tui   # then run: maiker
```

To work on the optional desktop preview, from `apps/gui/` run:

```sh
pnpm install --frozen-lockfile
pnpm desktop:dev       # run the Tauri desktop shell (same as `pnpm tauri dev`)
pnpm desktop:build     # create platform installer packages
```

Desktop commands build the Rust CLI sidecar for the current host platform. In dev,
Tauri's `beforeDevCommand` rebuilds it (`pnpm bundle:daemon:dev`) on every start, so
`pnpm tauri dev` never runs a stale service copy. On Linux and macOS it renames the new copy
over the old one, so a service still running from an earlier start keeps its old code until it
is restarted (Settings › Daemon). A packaged app instead installs that
file as the shared `maiker` on first start and after each update (see
[ADR 0004](adr/0004-client-split-and-desktop-host.md)).
The packaged GUI uses that sidecar to start the separate daemon when needed;
closing the GUI leaves the daemon and its sessions running. `pnpm dev` in a browser
opens the primitives gallery (see [DESIGN](DESIGN.md)); it does not start or connect to a daemon.
On Arch Linux, including Omarchy, install the packages listed in
[`docs/stack/tauri.md`](stack/tauri.md#platform-prerequisites) before running
`pnpm desktop:build`. Build on the target Linux host because the desktop shell
links to its installed WebKitGTK.

The dev server and the window use port 1420 (`server.port` in `vite.config.ts`, `devUrl` in
`tauri.conf.json`) with `strictPort`: if something else holds 1420, `pnpm desktop:dev` stops with
an error instead of letting the window load that other server. To try a build without touching
the sessions of a running daemon, give it its own server, as for any nested test:
`AGENT_INSTALL_DIR=/tmp/maitty-try-bin AGENT_DATA_DIR=/tmp/maitty-try-data AGENT_SOCKET=try pnpm desktop:dev`. `scripts/dev.ps1 gui` (Windows) and `scripts/dev.sh` (Linux, macOS) do this for you: they set a socket, data folder, config file and install folder named after the worktree, keep any you set yourself, and the window starts empty and shares nothing with the installed app. The install folder matters: the app runs the one shared `maiker` file (ADR 0004) and keeps an installed file that is newer than the app, so without its own `AGENT_INSTALL_DIR` a build from a checkout runs the daemon you installed, a release behind it, and asks to restart it. On NVIDIA under
Wayland, WebKitGTK can die with `Error 71 (Protocol error) dispatching to Wayland display`; start
with `WEBKIT_DISABLE_DMABUF_RENDERER=1` (verified on Hyprland, RTX 4060, WebKitGTK 2.52.6).

Two things to know when building on Windows while a desktop daemon is running:

- `cargo build` fails with "Access is denied" if a `maikerd.exe` that
  was started from `target\debug` is still running, because Windows will not let
  cargo replace the running file. Don't kill it (it owns your sessions); build into
  another folder instead: `CARGO_TARGET_DIR=C:/dev/maitty-gate-target cargo build`.
- `cargo check --target x86_64-unknown-linux-gnu` (or `aarch64-apple-darwin`) cannot
  build the Tauri crate `maitty-gui` from Windows, because its `libdbus-sys` needs a
  Linux sysroot. Cross-check the rest with `--workspace --exclude maitty-gui`.

Two more, on Linux:

- A fresh checkout or worktree has no `apps/gui/src-tauri/binaries/` sidecar, and `cargo build`
  fails in `maitty-gui`'s build script until there is one. `node apps/gui/scripts/bundle-daemon.ts`
  builds `maiker` and copies it there (the desktop commands do this themselves).
- `cargo check --target aarch64-apple-darwin` cannot build `maitty-gui` without a macOS C compiler
  (its Objective-C does not compile). Cross-check the rest with `--workspace --exclude maitty-gui`.

The release workflow signs the desktop update bundles with a Tauri updater key. Generate one once
with `pnpm exec tauri signer generate -w <path outside the repo>`, put its public half in
`plugins.updater.pubkey` in `apps/gui/src-tauri/tauri.conf.json`, and store the private half as the
repository secret `TAURI_SIGNING_PRIVATE_KEY`: in bash `gh secret set TAURI_SIGNING_PRIVATE_KEY < <key file>`, in
PowerShell `Get-Content -Raw <key file> | gh secret set TAURI_SIGNING_PRIVATE_KEY`.
Keep a backup of the private key: if it is lost, installed apps cannot verify a new key and users
reinstall by hand once. To rotate it, publish a release signed by the old key that carries the new
public key, then switch the secret. Local `pnpm desktop:build` does not need the key; only releases
do. See [`docs/stack/tauri-updater.md`](stack/tauri-updater.md).

Settings live in `config.toml` (`%APPDATA%\maiker\` on Windows,
`~/.config/maiker/` elsewhere), with `config.local.toml` beside it for
machine-only values. `config.example.toml` documents every key.

Your Always / Never answers to a repo's `.maiker/checks.toml` commands live in
`check-approvals.json` in Maiker's data folder (`%LOCALAPPDATA%\maiker\data\` on
Windows, `~/.local/share/maiker/` on Linux, `~/Library/Application Support/maiker/`
on macOS), never in the repo and never synced. The daemon reads it once when it
starts; Settings › Check forgets an answer.

`ui.spinner` is an array of up to 64 single-column frame strings; an empty array
uses `icons.working` without animation. The terminal app's Settings offers presets and a custom editor; the desktop app has no spinner setting. Preserve explicit custom frames on reload.

## Project-specific: machines

`[[machines]]` names other computers reached over ssh. It is read only from
`config.local.toml` (beside `config.toml`), which is per computer and never synced. A
`[[machines]]` entry in `config.toml`, the file sync shares, is a load error that says where
to move it; the file is left as it was. With `AGENT_CONFIG` set, that file stands in for
`config.toml` and its `config.local.toml` is still the one beside it (an isolated dev run keeps its
machines there); both are held to the same rule.

| Key | Meaning |
| --- | --- |
| `name` | required; 1-32 of letters, digits, `-`, `_`, `.`, starting with a letter or digit; unique ignoring case; not `local`; not only digits (those are pane ids) |
| `target` | required; the ssh destination; may not start with `-` or contain whitespace or control characters |
| `ssh_args` | list of extra ssh arguments, one per entry; none empty, none with control characters; never split on spaces |
| `remote_cmd` | the app's command on the far side; unset, `maiker`; not empty, no control characters |
| `via` | optional custom transport: a list, the program then its arguments, run in place of ssh (`["fly", "ssh", "console", "-C", "{command}"]`). It must carry stdin and stdout unchanged, allocate no pty and not prompt. The element `{command}` (alone, at most once) is replaced by the remote command `'<remote_cmd>' proxy --attach-only`; without it the command is the last argument. Not empty; the program is not empty, not `{command}` and does not start with `-`; no control characters; `{command}` inside a longer entry is refused. `ssh_args` beside `via` is refused (it would be ignored). Refused on Windows. It is a program this app runs, so it is read only from `config.local.toml`. `target` stays required: it is the machine's label |
| `clipboard`, `notices`, `sounds` | `notices` and `sounds` default `false` (clipboard is on); in the terminal app the Machines dialog turns `notices` and `sounds` on or off with `n` and `s`, and in the desktop app Settings › Machines does. They let that machine's panes write the clipboard, raise notices (and bring the window to the front) or play sounds. A machine's own worktree prompts, replies and workspace announcements are never acted on. See [SECURITY](SECURITY.md) |
| `mcp` | default `false`; lets an agent in a pane on this computer reach this machine through its MCP tools (`machine` argument or a `machine/id` id): list, read, send, wait. Off, a call naming the machine is refused with `machine_not_enabled` and the machine is not dialled. On, the agent's own pane still needs the `read` or `write` grant. Starting, answering and interrupting stay local-only. See [SECURITY](SECURITY.md) |

Validation runs when the config loads. `--remote host` is an ad-hoc machine named after the
host, with no table entry: `AGENT_SSH` is its ssh program and leading arguments (split on
whitespace), `AGENT_REMOTE_CMD` its remote command. A `[[machines]]` entry uses `ssh_args` and
`remote_cmd` instead, and does not read those two variables.

A machine with a `via` is connected, redialled and checked like any other, with these differences.
`maiker machine update <name>` is refused (`installing over a custom transport is not supported;
install maiker on <name> yourself`) and nothing is run. The Machines dialog only adds ssh machines, so
it has no probe or first-login step for a `via` entry; the entry connects when the app starts. `maiker
doctor` shows `custom transport` with the program's name (never its arguments), runs the protocol
check, and marks the steps that need ssh `not available over a custom transport`. `--on <name>` works.
A failure is `NeedsInstall` on exit 127, `Unreachable` with the program's last stderr line otherwise,
never `NeedsLogin` (that reads ssh's words).

Each `[[machines]]` entry is connected when the app starts, and kept connected: a line that
drops is redialled at once and then at growing intervals (states and timings:
[API_PATTERNS](API_PATTERNS.md#project-specific-connections-to-other-machines)). The machine's daemon must
already be running only after the first connection: maiker starts it there on a machine's first
connection, when you retry, and when it comes back after a lost connection, because it exits when nothing
is attached; a redial of one you stopped while connected only attaches and never starts it (`--remote host` always starts it). The window says, in a toast, when a machine
is reconnecting, connected again, unreachable (with why), needs a login (make plain `ssh` to it
work without a prompt) or needs maiker updated or installed there. Typing sent to a machine while
it was down is dropped, and the toast on reconnect says how much. A machine added or removed in the
Machines dialog (leader `w`) takes effect at once: the dialog appends or deletes the `[[machines]]` entry
in `config.local.toml` (`name` and `target` only, comments and the rest kept, written atomically) and
starts or stops that machine's connection. A change made by hand to a `[[machines]]` entry takes effect
after a restart; only a refusal (a different machine answering at the name) is re-checked when the
config reloads.

### The command line on a machine

`--on <machine>` (global, before or after the subcommand) runs a one-shot command on a configured
machine, and a pane there is written `machine/id` (`--pane build/4`, `read build/4`). `local`, in any
case, is this computer. Names compare ignoring case, as the config check does. `--on` works with `ls`,
`read`, `send`, `wait`, `split`, `handoff`, `new`, `focus`, `close`, `grant`, `teach`, `popup` and
`kill-server`; any other command refuses it rather than act here. The machine of a command is the
address's, else `--on`, else `--remote` (and `AGENT_REMOTE`), else this computer. `--on X` with
`--pane Y/4` for another machine, `--on` with `--remote`, and an address with `--remote` are usage
errors (exit 2), as are `ls --all` beside `--on`, `--remote` or a pane address, and an unknown name, which lists the names that work. `--remote host` is the ad-hoc
route and behaves as it always did; a configured machine is only attached to by `--on` (it never starts a remote daemon).

`$AGENT_TERM_ID` and `$AGENT_PANE_TOKEN` name a pane of the daemon on this computer. They stay the
default pane and the identity of a command that talks to this computer (`--on local` included). A
command given `--on build` or `build/..` never takes them: it needs `--pane build/<id>`, and the other
machine is told no pane id or token. `kill-server --on build` stops every session on that machine and
needs `--yes`.

### Installing the app on a machine

`maiker machine update <name> [--install] [--yes] [--force]` puts this version on a configured machine
(see the guide). The destination is `remote_cmd` when it is an absolute path or begins with `~/` (the `~`
is expanded on the far side, from its `$HOME`, never here); a `remote_cmd` that is only a name (the
default, `maiker`) installs to `~/.local/bin/maiker`, and the default name is run on the far side with
`~/.local/bin` first on its PATH (`FIND_INSTALLED_SCRIPT`), so a fresh install is found whatever PATH a
non-interactive ssh gets. Only Linux and macOS on x86_64 or aarch64 are
supported as a remote; a Windows machine is refused. The release assets are named
`maitty-<target>.tar.gz` (see `cli/update.rs`) and the fetch uses the same `gh` or `curl` path as
`maiker update`, on this computer only.

## Project-specific: PATH on the daemon's host

On unix the daemon resolves a login shell's PATH once, at start, before it takes its first
pane (`crates/maitty-core/src/login_path.rs`). A daemon started by a non-interactive ssh
session keeps a minimal PATH, and a plain pane is not a login shell, so an agent installed
through `.profile` or `.zprofile` would otherwise be missing. The client never resolves it.

- It runs `$SHELL -ilc` with a printed PATH between two marker words; what the rc files print
  around them is ignored. Fish prints `string join : $PATH`. `$SHELL` must be an absolute path
  to an existing bash, zsh, sh, dash, ksh or fish; anything else (unset, relative, nu, ...)
  uses `/bin/sh`.
- The probe has a fixed timeout (5 seconds, not configurable). On a timeout, a failure to
  start, or output without the markers it logs one warning (shell name and reason, never the
  PATH) and the daemon keeps its inherited PATH. Start never fails because of it.
- The result is the login entries first, then any inherited entries it lacks, without empty
  or repeated entries. The daemon's own lookups (`proc::on_path`, `proc::resolve_executable_path`,
  `gh`), every pane's `PATH` and the environment handed to conversation providers use it. The
  agent launchers stay first on a plain shell pane's `PATH`; the resolved PATH replaces only the
  inherited part after them. `[env]` in `config.toml` still overrides a pane's `PATH`.
- Windows keeps today's behaviour; the Windows remote is out of v1 (ADR 0007).

## Project-specific: putting away merged sessions

`sessions.put_away_merged` (default `false`) lets the daemon put away a session (the same flag as
`Command::ArchivePane`) whose status is done or idle once the pull request watcher reads its pull
request as merged and its branch has no commits after the merged one (work going on after a merge keeps the session).
It is checked after each watcher pass (every 2 minutes), so a session that
finishes after the merge goes at the next pass. The session keeps running; it is never closed.
Each session remembers the merged pull request it was put away for, in the session file beside
its put-away flag, so one brought back is not put away again for that merge, across restarts too. This holds
once the watcher has read the pull request; a session brought back before that first read (just
after a daemon start, or while `gh` is unavailable) is put away again when the merge is read.
The pull request is found by branch, so a new session on a branch whose earlier pull request
merged is put away once it goes idle; leave the option off if you reuse branch names.
Only the config file sets it; it adds no environment variable and is not in the desktop app's
shared settings.

## Project-specific: worktree folder

`worktree.dir` is where new worktrees go (ADR 0015). Its default is
`{home}/.<command>/worktrees/{project}/{branch}`, the app's folder in the home directory
(`.maiker`, from the brand constants) with one folder per project. `{project}` is the repository's
folder name, with six hex digits of a hash of its path added when another repository already uses
that name; `{repo}`, `{repo_parent}` and `{branch}` still work, and a `dir` you set is used as
written. The first worktree of a repository leaves a `.repo` note in its project folder; it goes
when the last worktree is removed. Worktrees made before this stay where they are.

## Project-specific: inactive worktrees

`worktree.inactive_days` (default `14`; `0` turns it off) flags a worktree inactive in its
standing (`tidy::Standing::inactive_days`) when its last commit and its newest file change are
both at least that many days old. Only a clean, merged worktree is ever removed automatically;
an inactive one is only listed, for the person to remove. Both worktree lists lead its reason with
"inactive N days"; the TUI clean-up list also comes with it ticked unless it has uncommitted
changes or is on no branch (its commits would go with its folder), and Remove still asks first,
naming one whose commits are not merged and saying when commits on no branch will be lost.

The newest file change is the latest modified time among the files `git ls-files --cached
--others --exclude-standard` lists, so `.gitignore`d folders such as `node_modules` and `target`
are never walked. The files are looked at only when the last commit is already old enough, and
at most 20,000 of them: a worktree with more, or one git can't list, is not flagged. A
checkout, pull or rebase resets file times, so such a worktree reads as active: the check errs
toward not flagging. The standing is read off the UI thread and off the daemon's loop; the
daemon's automatic clean-up does not read inactivity at all.

## Project-specific: variables

No `.env` file: Maiker is configured through `config.toml`. Environment variables
it reads.

**The prefix is `AGENT_`, and it is not the product's name** ([ADR 0012](adr/0012-brand-names-live-in-one-place-and-env-has-a-generic-prefix.md)).
It is `env_prefix` in `apps/tui/Cargo.toml`; Rust code reads and sets a variable by its key
without the prefix through `maitty_shared::brand` (`env_var("SOCKET")`, `env_name("SOCKET")`),
the desktop app and `scripts/dev.ps1` read `ENV_PREFIX` from `apps/gui/src/brand.ts`, and the
installers and the release workflow name it once. A rename of the product leaves every variable
alone. The prefix the app used before, `MAITTY_`, is still read when the `AGENT_` name is not set
(the new name wins), and what the app starts (a pane's id and token, socket, remote routing,
worktree hook variables) carries both, so sessions open before an update, installed hooks and your
own scripts keep working. `env_previous` in `Cargo.toml` lists the old prefixes; remove one
when nothing supported uses it.

| Variable | Purpose | Set by |
| --- | --- | --- |
| `AGENT_INSTALL_DIR`, `AGENT_NO_PATH`, `AGENT_VERSION`, `AGENT_FROM` | the installers' settings (folder, leave PATH alone, a release tag, a folder of release files); `install.ps1` and `install.sh` read them under the old prefix too | user / CI |
| `AGENT_LOG` | log filter for the daemon and the desktop app (`tracing` directives, default `info`; the app's libraries only warnings). Logs in the data folder: `daemon.log` (a new one from 8 MiB at a start) and `app.log` (a new one from 1 MiB), each with the one before as `.1` | developer |
| `AGENT_CONFIG` | use this config file instead of the default | user |
| `AGENT_DATA_DIR` | absolute directory for saved state, logs and approval settings; validated and captured at startup | developer / user |
| `AGENT_SOCKET` | name of a separate server (like `tmux -L`); used for nested test servers | user |
| `AGENT_REMOTE` | the SSH host this client works on (from `--remote`) | maiker |
| `AGENT_SSH`, `AGENT_REMOTE_CMD` | replace `ssh` / the remote `maiker` command (`AGENT_REMOTE_CMD` is one program path); removed from every pane's environment, like `AGENT_REMOTE` | user |
| `AGENT_UPDATE_PROGRESS` | `1` makes `maiker machine update` print a `progress: N` line on stderr as each stage ends (the desktop app sets it; a person at a terminal never sees it) | desktop app |
| `AGENT_TERM_ID`, `AGENT_PANE_TOKEN` | the pane's id and secret, set inside every pane | daemon |
| `AGENT_SHOW` | tests print rendered frames | developer |
| `AGENT_NO_INTEGRATE` | `1`: the installers and `maiker update` leave agents' config alone instead of running `maiker integrate`, and `maiker uninstall` leaves it alone too | user |
| `AGENT_NO_GPU_FORCE` | `1`: the desktop app on Linux leaves the web view's drawing variables alone (it otherwise sets `WEBKIT_FORCE_DMABUF_RENDERER=1` and `__NV_DISABLE_EXPLICIT_SYNC=1` for NVIDIA under Wayland; see [PERFORMANCE](PERFORMANCE.md#the-page-was-drawn-on-the-cpu-2026-11-10)) | user |
| `PI_CODING_AGENT_DIR` | Pi/OMP native agent configuration directory; do not share between the two apps | user / agent app |
| `PI_CONFIG_DIR` | OMP config folder below the user's home, default `.omp` | user / OMP |
| `KIMI_CODE_HOME` | Kimi config directory, default `~/.kimi-code` | user / Kimi |
| `XDG_CONFIG_HOME`, `XDG_STATE_HOME` | native OpenCode configuration/state roots; Kilo's config also uses the config root | user / OS |
| `EDITOR`, `VISUAL`, `SHELL`, `COMSPEC` | editor and shell defaults | OS / user |

For isolated tests, set `AGENT_DATA_DIR`, `AGENT_CONFIG` and a unique
`AGENT_SOCKET` together. Keep the data directory outside the test repository:
it contains approval decisions that repository files must not control. The data
override skips legacy-name migration; it does not redirect config files or
provider-native history. Empty or relative paths and existing non-directories
fail startup. A missing absolute directory is created by the private state writers.

## Project-specific: settings both apps share

The terminal app and the desktop app read and write the same `config.toml`. The desktop app
reaches it only through the daemon (`Query::Settings`, `Command::SetSetting`; ADR 0004), and
only for these keys. Secrets, `[[machines]]` and `[keys]` are not reachable that way.

| Setting | On disk (written) | Also read as | Values |
| --- | --- | --- | --- |
| default agent | `sessions.agent` | | `last used`, `claude`, `codex`, `gemini` |
| new session view | `ui.new_session_view` | | `chat` (default), `terminal` |
| sidebar side | `ui.sidebar_position` | `ui.sidebar_side` | `left`, `right` |
| dark / light theme | `theme_dark`, `theme_light` | | a theme name (letters, digits, `-`, `_`, `.`; at most 64) |
| appearance | `appearance` | | `dark`, `light` |
| spinner | `ui.spinner` | | frames, as in the terminal app (at most 64) |
| start folder | `ui.start_dir` | | a path or `~...`; at most 4096 bytes, no control characters |
| reduce motion | `ui.motion` (inverted) | `ui.reduce_motion` | true when `motion = false`; `motion` wins if both are set |
| window style | `ui.window_style` | | `flat` (default), `glass` |
| Bypass Permissions | `permissions.bypass.<agent>` | | the agents switched off (`claude`, `codex`, `gemini`); each is written as `true` or `false`, and an agent not listed is on |
| update remote machines | `updates.machines` | | `true` (default) or `false`: after this computer updates, each machine is updated once its agents are idle |
| when an agent wants helpers | `sessions.helpers` | | `ask` (default), `always`, `never` |
| (what of the file could not be used) | | | read-only `config_problem`: not empty when `config.toml` or `config.local.toml` does not parse or cannot be read. What can be used stands (`config/salvage.rs`): a wrong setting is its default, a section that does not parse goes whole. Where the lost part may have held agents or machines back, or is not known, every agent asks before it acts, nothing is granted and no machine is updated. The desktop app says so in a toast, the TUI in its notice line |
| helpers working at once | `sessions.helpers_at_once` | `[mcp] helpers_at_once` (a number, read only while the `[sessions]` key is unset) | `"2"`, `"4"` (default), `"8"`; more wait for a free slot. A stored `"3"`, offered before, reads as `"4"` (the file is not rewritten); an old `[mcp]` number reads as the nearest choice (the smaller on a tie; `0`, once no limit, as `"8"`) |

A change edits the one key in place (comments and other keys stay), swaps the file in
atomically, reloads, and sends `ServerMsg::SettingsChanged` to attached windows. A write
removes the alias spelling of the same key, so the file keeps loading. A value outside the
table is refused before the file is opened. A key set in `config.local.toml` still overrides
what is written to `config.toml`.

## Project-specific: agents run over ACP

An `[[agents]]` entry with `acp = true` names an agent that can be run as a chat over the Agent
Client Protocol ([stack/acp.md](stack/acp.md)). The keys are read when the config loads
(`validate_agents`), and a bad entry refuses the whole file with a message that names the entry
and the reason. The daemon starts the agent by its name (`StartTarget::Acp`): it finds `command`
on the login PATH, passes `args`, and sets `env` over what it inherited. A client never names the
program. A conversation that is continued runs what the config says at that moment; an agent no
longer in the config cannot be continued.

| Key | Meaning and checks |
| --- | --- |
| `name` | the agent's name: lowercase letters, digits, `-` or `_`, at most 32. Not `claude` or `codex`, which have their own chat support. Two ACP entries may not share a name |
| `acp` | `true` to offer the agent as an ACP chat |
| `command` | the program to run, alone. Required; not empty; does not start with `-` (flags go in `args`) |
| `args` | the arguments that put the program in ACP mode, each passed as written, with no shell. At most 32 |
| `env` | variables set for the process, over the ones it inherits. Names are letters, digits and `_`; at most 32. A name that is this app's own identity is refused. Values are never logged |

`command`, `args` and `env` values are plain text: no control characters, at most 4096 bytes
each. `command`, `args` or `env` on an entry without `acp = true` is refused, so a missing
`acp = true` shows. `enabled = false` switches the entry off. The entry's other keys (`process`,
patterns, `resume`) still describe the same agent in a terminal.

An agent can also be installed from the ACP registry instead of written here
([stack/acp.md](stack/acp.md#project-specific-the-registry)): `maiker agents list` shows the
registry's agents and which are installed, `maiker agents install <id>` installs one under
`<data folder>/acp-agents/`, and `maiker agents remove <id>` takes it off. The daemon starts a
name from this file first and from the installed ones second. Installing needs `curl` and `tar`
(and `unzip` for a zip outside Windows); an npm agent needs Node.js and npm.

## Project-specific: removed config keys

Removed `[ui]` keys. `pane_colors`, `tab_gap` and `tool_rail` no longer exist: the TUI draws one accent focus border,
the tabs follow the v27 tab row and the tools open from the Project chip. A `config.toml` that still names them
loads without error and the keys are ignored (the file is not rewritten). `layout = "grid"` now reads as Floating
without pane colours.

## Project-specific: environments

Local only: Maiker is a desktop tool. Development builds use `cargo install --path apps/tui`;
release archives and installers are published through the GitHub release workflow.
`dev` is the working branch.

## Project-specific: usage store

The daemon keeps `usage-<socket>.json` in the data folder beside `session-<socket>.json`: 90 days
of provider-reported usage per session per day ([DATABASE](DATABASE.md#project-specific-usage-store),
[ADR 0009](adr/0009-usage-is-provider-reported-never-estimated.md)). It adds no setting or variable.
Deleting the file starts the history over; nothing else depends on it.

The daemon also keeps `closed-sessions-<socket>.json` there: the last 50 agent sessions that closed
or crashed ([DATABASE](DATABASE.md#project-specific-closed-sessions)). It adds no setting or variable;
deleting the file empties the list.

It keeps `workspaces-<socket>.json` there too: each project's sessions that were open when it was parked or closed
([DATABASE](DATABASE.md#project-specific-saved-workspaces)). It adds no setting or variable; deleting the file
forgets every saved set.

## Project-specific: continuing a chat turn after a restart

After a restart no chat starts by itself: each waits, asleep, and starts on its own provider
session the first time a client reads it (`restore.conversations`). A chat that was mid-turn when
the daemon stopped waits for a person instead, listed `interrupted` (`ConversationSummary`), and
the desktop app offers to continue it.

`restore.continue_turn` (default `false`; Settings › Sessions › *Continue chat turns*) makes the
daemon resume such a mid-turn chat as soon as it starts and send it `Continue where you left off.`
It needs `restore.enabled` and `restore.conversations`, and applies only to a structured
conversation that was in a turn when the daemon stopped; an idle chat (its last turn had ended), a
conversation a person resumes, one that was mid-transfer, and every terminal agent get nothing.
The message is sent once per daemon start, after the resume has succeeded, and at most 3 times in
5 minutes per conversation. That count is kept in the session file
([DATABASE](DATABASE.md#project-specific-entities)), so it holds across restarts. It adds no
environment variable.

## Project-specific: keeping panes running through a restart

`restore.keep_running` (default `false`; Settings › Sessions › *Keep panes running*) starts panes
in a pane host (ADR 0022) instead of the daemon, so a server that stops (an update, a crash,
`kill-server`) leaves them running and the next server takes them up with their id, secret, screen
and output. It takes effect when the server next starts. The host is `<app> pane-host`, run from a
copy of the build in `<data_dir>/pane-host/` (one file per release, so an update can replace the
installed binary), listens on `<socket_id>-panes` beside the daemon's socket, and logs to
`<data_dir>/pane-host.log`. It ends 30 s after it holds no pane and no server is attached.
`kill-server --forget` ends it and its panes, with or without a server running. A server of another
release replaces the host only while it holds no pane; a build changed without a version change
keeps the running host until `kill-server --forget`. Without a host (it could not start, or it went
away) panes start in the daemon as with the option off. It adds no environment variable.

## Project-specific: structured history retention foundation

The structured cache derives `session-<socket>.history/` beside the
existing private session file, with numeric conversation/page directories. It adds
no settings, environment variables or dependencies. Its cache owner accepts the
existing `restore.enabled` and `restore.output` policy at initialization and
reload: either false removes/prevents all Maiker structured history content.
Cleanup errors surface; native provider history is untouched. Attachment-scoped
memory hydration remains available while disk retention is disabled.
Structured mutations require `restore.enabled=true` so delivery metadata can be
durably recorded. `restore.output=false` still permits content-free identity and
operation receipts. A selected executable and existing absolute Codex home/cwd
are explicit CLI launch inputs; the actor sets `CODEX_HOME` to that root. No new
provider credential setting is introduced.

Structured provider children receive four internal, runtime-scoped variables:
`AGENT_CONVERSATION_ID`, `AGENT_CONVERSATION_GENERATION`,
`AGENT_CONVERSATION_CONNECTION`, and secret `AGENT_CONVERSATION_AUTH`.
The daemon owns these values; do not set or log them. All four are required when
any is present. They identify a live runtime without a terminal pane. Provider
launch strips inherited pane/structured claims, and configured MCP subprocess
allowlists receive only the variable names through transient request overrides.
