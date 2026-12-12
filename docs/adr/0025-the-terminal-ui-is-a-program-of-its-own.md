# 0025. The terminal UI is a program of its own

- **Status:** Accepted
- **Date:** 2026-12-12

## Context

One program, `maiker`, held three things: the service (the daemon, its pane host and the SSH
proxy), the command-line tools that agents and their hooks run (`maiker send`, `maiker hook`, …),
and the full-screen terminal UI. The desktop app is now the main way to use Maiker and needs only
the service and the tools. The terminal UI stays available but is no longer the main client.

## Decision

- `maiker` is the service plus the command-line tools. `maiker` and `maiker attach` with no other
  command open the terminal UI by running `maiker-tui` from the same folder, and say how to get it
  when it is missing.
- `maiker-tui` is the terminal UI. It is a second binary of the same package (`apps/tui`), so
  the brand names still come from one place (0008, 0012). It takes a folder to open and
  `--remote`, and nothing else.
- Whatever starts the daemon, writes an agent hook, sends the program to another machine or
  updates the install names the service, never the running program: `service_executable`
  (`maitty-core`) is the running program unless that is `maiker-tui`, and then the `maiker` beside
  it.
- A release archive holds both programs. `install.sh`, `install.ps1`, `maiker update` and
  `maiker uninstall` install, replace and remove them together, so the two never run different
  versions. The desktop app installs only `maiker`.

## Alternatives considered

- **Keep one program**: the desktop app would go on installing a full-screen UI nobody opens
  from it, and the terminal UI could never be left out of an install.
- **Move the terminal UI to another repository**: it shares the protocol, the settings and much
  of the client code, so the two would drift; it can still leave later.
- **Delete the terminal UI**: terminal-only use is still supported (0004).

## Consequences

- Running the UI from source is `cargo build -p maiker`, then `target/debug/maiker-tui`
  (`scripts/dev.ps1 tui` does both).
- Both binaries still link the same client crate today, so `maiker` is no smaller yet. Moving the
  command line and the UI into crates of their own, so `maiker` no longer links the UI, is a later
  step that changes no behaviour.
- A program that runs from `maiker-tui` and needs the service must go through
  `service_executable`.
