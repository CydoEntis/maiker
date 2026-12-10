# Claude Code CLI

> **Use for:** Claude Code in a terminal pane, and reading the records it keeps.
> **Requires:** the Claude Code CLI installed on the user's machine.
> **Fills:** ARCHITECTURE § agent adapters.

## Rules

- Maiker never drives Claude Code itself: it runs as its own program in a terminal pane.
- Keep what is specific to Claude Code (its hooks, its status line, how a tool result reads) in
  `maitty-provider-claude`. That crate does no process I/O.
- A transcript is untrusted input: bound it, mask secrets in it before it is shown, and skip what is
  not understood.
- Never resume a session by inference: `claude --resume <session id>` with the exact id.
- Let Claude Code own its sign-in. Maiker does not collect, copy, store or transmit its credentials.

## Project-specific: Claude Code CLI

Claude Code passes its whole environment to the stdio MCP servers it starts, so a Maiker tool server
started from a pane holds that pane's variables. With `CLAUDE_CONFIG_DIR` set, even to the default
folder, it reads the user's MCP servers from `<config root>/.claude.json`, not from `~/.claude.json`.
Seen on Linux with Claude Code 2.1.330 on 2026-11-21.
