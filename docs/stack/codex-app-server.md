# Codex

> **Use for:** Codex in a terminal pane, and reading the records it keeps.
> **Requires:** the Codex CLI installed on the user's machine.
> **Fills:** ARCHITECTURE § agent adapters.

## Rules

- Maiker never drives Codex itself: it runs as its own program in a terminal pane.
- Keep what is specific to Codex (its hooks, its rollout records, its limits) in `maitty-provider-codex`.
  That crate does no process I/O.
- A rollout record is untrusted input: bound it, mask secrets in it before it is shown, and skip what
  is not understood.
- Never resume a session by inference: `codex resume <SESSION_ID>` with the exact id.
- Let Codex own its sign-in. Maiker does not collect, copy, store or transmit its credentials.

## Project-specific: verified baseline

There is none: Maiker runs Codex only in a terminal pane ([ADR 0023](../adr/0023-the-desktop-app-shows-terminals-only.md)).

## Project-specific: native identity and configuration

`CODEX_HOME` selects the Codex home (default `~/.codex`). Resume with the same home the session ran in.

## Project-specific: Codex in a terminal pane

Codex 0.16x's terminal connects to one shared background server (`codex app-server`, started by
the first Codex and kept running), and that server runs the hooks. A hook then carries the
environment of the pane that started the server, not of the pane it reports for: every Codex pane's
status went to that first pane, or to a Maiker server long gone. So every pane's `codex` goes
through Maiker's launcher (`shim.rs`, also in panes started with a command), which puts
`--no-daemon` first when the installed Codex's `--help` lists it, leaving `agents`, `app-server`,
`remote-control` and `exec-server` alone. Each pane then runs its own embedded server and its hooks
report from the pane. `scripts/live-terminal-check.sh` checks the status path against the real
Codex.


## Project-specific: fixture boundary

There is none: Maiker runs Codex only in a terminal pane ([ADR 0023](../adr/0023-the-desktop-app-shows-terminals-only.md)).

## Project-specific: transport foundation

There is none: Maiker runs Codex only in a terminal pane ([ADR 0023](../adr/0023-the-desktop-app-shows-terminals-only.md)).
