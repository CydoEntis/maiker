# 0024. The desktop host reads a Markdown file outside a project when the person asks

- **Status:** Proposed
- **Date:** 2026-12-11

## Context

Agents write Markdown outside the project they work in (plans under `~/.claude`, notes in `/tmp`) and print
a path or link to it, and people want to open `.md` files from their file manager with the app. The daemon's
read path is confined to the project root, relative paths only, no links followed
([0014](0014-markdown-documents-on-other-machines.md)), and stays that way. Terminal output, which names
these files, is untrusted.

## Decision

The desktop host has one command, `read_markdown_file` (`markdown_file.rs`), that reads one file of this
computer. It is called only for a file the person asked to see: a Cmd/Ctrl-click in a terminal, a link
clicked inside a document opened this way, or the system opening a file with the app.

- A full local path, or one under `~/`. A Windows network or device path is refused before the disk is
  touched.
- `.md`, `.markdown` or `.mdx`, both as asked and after links are followed.
- A regular file, UTF-8, at most 2 MiB. Read only: nothing is written or listed.
- This computer only. Another machine's files stay under 0014.

A file inside the pane's project still opens through the daemon, as before. No protocol change.

The system's opened files reach the window through the host: launch arguments, a second launch forwarded by
`tauri-plugin-single-instance`, or macOS's opened event. A development build, or one with `AGENT_SOCKET` set,
does not forward, so it can run beside the installed app.

## Alternatives considered

- **A daemon query:** it would put a read outside the project on the wire, where agents, panes and other
  machines connect, and need each of them refused. The files in question are this window's own computer's.
- **Tauri's file system plugin:** a general read permission scoped by globs, for a need that is one check.
- **No single instance:** every "Open with" would start another window beside the one already running.

## Consequences

- A webview that was taken over could read any Markdown file of the user's. It can already type into their
  terminals, so this grants nothing it lacks.
- An installed release now has one window per user: starting it again brings that window forward.
- `docs/SECURITY.md` carries the boundary.
