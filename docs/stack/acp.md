# Agent Client Protocol (ACP)

> **Use for:** Running an agent that has no adapter of its own as a daemon-owned chat.
> **Requires:** the provider contract ([ADR 0018](../adr/0018-one-provider-contract-with-no-io.md))
> **Fills:** ARCHITECTURE § provider adapters; SECURITY § provider permissions

## Rules

- ACP is one dialect behind the provider contract, in `crates/adapters/maitty-provider-acp`.
  Nothing outside that crate names an ACP type, and no ACP frame reaches a client
  ([ADR 0019](../adr/0019-acp-for-agents-without-an-adapter.md)).
- Codex and Claude Code keep their own adapters. ACP is only for an agent that has none.
- Speak protocol version 1 only. An agent that answers `initialize` with another version is
  refused, with its version in the message.
- The wire types are the adapter's own (`wire.rs`): only the messages it reads and writes. Do not
  add `agent-client-protocol-schema` or the SDK crate `agent-client-protocol` to the workspace.
  The schema crate turns on `serde_json`'s `preserve_order`, and cargo applies a feature to every
  crate in the build: with it, JSON objects stop sorting their keys everywhere, which changed the
  daemon's golden records and the CLI's call fingerprints when it was tried
  ([research](../research/acp-rust-package.md)).
- Route by method name, then read the payload as that method's type. A kind the adapter does not
  name (an update, a content block, a tool kind, a stop reason) reads as `Other`: it is skipped or
  shown as a plain step named by its type, never guessed at.
- A line that is no frame, an update that cannot be read and an update of another session are
  skipped. Requests and responses stay strict: one that reads two ways ends the chat, and a permission
  request that cannot be read, or that names another session, is refused and shown to nobody.
- An agent that does not open the conversation in two minutes is given up on, with a hint to sign in.
- One agent process per conversation, started and stopped by the daemon like any provider's.
  The dialect does no I/O.

## What the daemon tells the agent it can do

- `initialize` declares **no** client capabilities: no `fs/read_text_file`, no
  `fs/write_text_file`, no `terminal/*`. The agent reads and writes with its own tools under its
  own permissions, so Maiker is never the hand that writes a file an agent asked for.
- `session/new` and `session/load` send the conversation's folder and an **empty** MCP server
  list. Maiker hands an agent no servers; the agent uses the ones in its own configuration.
- A request from the agent for a method not offered (`fs/*`, `terminal/*`, `elicitation/create`,
  an extension method) is answered with JSON-RPC "method not found" and reported as
  `RequestRefused`. It never blocks the turn and is never answered as if allowed.

## Permissions

- `session/request_permission` offers a person only what the agent offered: allow once, allow
  for the session (the agent's `allow_always`) and decline (`reject_once`), each only when the
  agent listed an option of that kind. `reject_always` has no choice of ours and is not offered.
  Each choice carries the agent's own name for it (`ApprovalRequest::choice_labels`, cleaned and
  cut like every agent text; none when a name cleans to nothing). No client shows them yet
  (MAITTY-495).
- Maiker never sets an agent's mode (`session/set_mode` is never sent). A change of mode is the
  agent's to ask for, as a permission a person answers.
- A person's choice is sent back as the id of the agent's first option of that kind. Maiker never
  picks an option the person did not, and never answers from a remembered rule: the "always in this project" rule of
  [ADR 0005](../adr/0005-provider-adapters-and-permissions.md) is for command requests of the
  native adapters, whose commands Maiker can hash exactly.
- Interrupting a turn sends `session/cancel` and answers every permission request still open with
  the `cancelled` outcome, never with an option. A request that arrives outside a turn is
  answered `cancelled` and shown to nobody.
- Maiker never sends `session/set_mode` or `session/set_config_option` to move a running session
  to a wider mode. A mode is chosen by the person, and only among the modes the agent listed.

## Capabilities

- What an ACP agent can do is what it **advertised** in `initialize` and `session/new`
  (`loadSession`, its modes, its commands), reported as `Verified::Advertised` and labelled so in
  the window.
- A claim becomes `Verified::Pinned` only for an agent and version this project ran and recorded
  here; no agent version is ever a gate ([ADR 0005](../adr/0005-provider-adapters-and-permissions.md)).
  An ACP agent cannot be probed without starting it: the check is the `initialize` answer. The two agents meant to be supported are Gemini CLI and OpenCode; neither is recorded
  yet, so every ACP capability is advertised.
- Steering is never claimed: ACP has no way to add a message to a running turn.

## Mapping to the provider contract

| Contract | ACP |
| --- | --- |
| `Command::Open` | spawn, `initialize`, then `session/new` or (resume, when advertised) `session/load` |
| `Command::Send` | `session/prompt`; its response ends the turn with its `stopReason` |
| `Command::Interrupt` | `session/cancel` (a notification); the turn ends when the prompt answers `cancelled` |
| `Command::Answer` | the response to `session/request_permission` |
| `Command::Steer`, `Command::ReadHistory` | refused |
| `ProviderEvent::Item`, `TextDelta` | `session/update`: message and thought chunks, tool calls and their updates, plans |
| `ProviderEvent::ApprovalRequested` | `session/request_permission` |

Stop reasons: `end_turn` completes the turn; `cancelled` interrupts it; `refusal`,
`max_tokens`, `max_turn_requests` and any other fail it with the reason as the error. A prompt
the agent answers with an error fails the turn with the agent's message, cleaned and cut, and
the conversation goes on.

A saved session's replayed updates (`session/load`) are dropped: the daemon does not rebuild
history from them yet, so `history_replay` is never claimed. The history of an ACP conversation
is what the daemon recorded while it ran (`HistorySource::Recorded`); the agent is never asked
for it. A conversation is continued only when the agent says it loads sessions and the daemon
still holds its record; otherwise it is blocked with the reason, and nothing is sent.

## Limits

- A frame is one line of UTF-8 JSON, bounded like every provider's (1 MiB to the agent, 32 MiB from it). An agent's text,
  titles and tool input are cleaned, bounded and masked by the contract's shared code before they
  are kept or shown ([SECURITY](../SECURITY.md)).
- The agent's stderr is drained; only its last lines are kept, masked
  ([SECURITY](../SECURITY.md#conversation-history-and-secrets)).

## Project-specific: configuration

An ACP agent is an `[[agents]]` entry with `acp = true`, or an agent installed from the ACP
registry. A config entry names the program and its arguments; Maiker does not guess an agent's
ACP flag. The keys and their checks are in
[ENVIRONMENT](../ENVIRONMENT.md#project-specific-agents-run-over-acp).

## Project-specific: the registry

`maiker agents list`, `install <id>` and `remove <id>` (`maitty-core/src/acp_registry.rs`,
[ADR 0021](../adr/0021-acp-agents-are-installed-from-the-registry.md)) install agents from
`https://cdn.agentclientprotocol.com/registry/v1/latest/registry.json`.

- An agent lands in `<data folder>/acp-agents/<id>/<version>/`, and
  `<data folder>/acp-agents/installed.json` records its program, arguments and variables as the
  registry gave them. The last index fetched is kept beside it for a time with no network.
- A config entry wins over an installed agent of the same name.
- A binary download needs the registry's SHA-256. An npm agent needs Node.js and npm on this
  computer and runs as `node <the package's program>`. A Python (`uvx`) agent is not installed.
- The registry's `claude-acp` and `codex-acp` are not listed (ADR 0020).
- The checks on an entry and a download are in
  [SECURITY](../SECURITY.md#project-specific-installing-an-agent-from-the-acp-registry).
- Run by hand on Linux x86_64 (2026-11-21): `agents install opencode` (binary, 2.3.2) followed by
  a chat through the daemon that answered, and `agents install pi-acp` (npm, 0.0.35). Not yet
  run on Windows or macOS.

## Project-specific: how the daemon runs it

`StartTarget::Acp { agent, cwd }` names an `[[agents]]` entry; the daemon resolves the program,
arguments and variables from its own config (`commands/start.rs`) and refuses a start that
names a program for the `Acp` provider. The registry entry (`daemon/providers.rs`) runs the
dialect on the generic runner (`conversation/dialect_runtime.rs`), one process per
conversation, owned and stopped as a process tree like every provider's. The daemon sets no
sandbox for the agent: the agent asks before it acts, and its own limits apply. The summary's
capabilities claim nothing yet: what one agent advertised stays inside its running dialect.

## Project-specific: what is verified

The dialect is tested against lines written by hand from the protocol's version 1 schema
(`maitty-provider-acp/src/fixtures/`), not recorded. Two real ACP programs were run by hand on
Linux through the daemon, each from an `[[agents]]` entry, and each answered a message and
showed its tool calls: `@agentclientprotocol/claude-agent-acp` 0.109.1 and
`@agentclientprotocol/codex-acp` 2.9.0. That shows the dialect speaks to real agents; it is not
how Claude Code and Codex are run. OpenCode 2.3.2, installed from the registry, answered a chat on
Linux too, but its output was not recorded, so nothing of it is pinned (MAITTY-497). Gemini CLI has
not been run here (MAITTY-469, MAITTY-496).
