# Database

> **Not applicable:** Maiker has no database. Its state is small files: `config.toml`
> (settings), a JSON session snapshot written by the daemon (`daemon/persist.rs`), and
> the client's saved projects list. Add a pack if a database ever arrives.

This doc covers how data is stored, queried, migrated, and protected.
`AGENTS.md` is the operating contract; this doc holds the persistence practices
in depth.

## Principles

- The database is the durable source of truth. Caches and UI stores only
  reflect it.
- Only repositories and adapters touch the database. UI, handlers, and domain
  logic contain no queries.
- Repositories return domain types. Row shapes, ORM entities, and driver types
  stay inside the data layer.
- Validate or map records when they cross from the database into application
  code. Never assume stored data matches the current schema.
- Never silently drop or rewrite user data.

## Queries

- Parameterize every dynamic value. Never build SQL from input by string
  concatenation, including for identifiers such as sort columns. Use an
  allowlist for those.
- Wrap multi-step changes that must succeed or fail together in a single
  transaction, owned by the service or repository method that knows the
  invariant.
- Select only the columns you need. Avoid N+1 queries by batching or joining
  deliberately.
- Paginate or bound every list query. No query returns an unbounded result set.
- Map database errors, such as unique violations and foreign key failures, into
  typed domain errors at the repository.

## Schema design

- Every table has a primary key. Choose one ID strategy and use it everywhere.
- Every table has `created_at` and `updated_at`, stored in UTC.
- Enforce integrity in the database as well as in code: `NOT NULL`, foreign
  keys, unique constraints, and check constraints where they express a real
  rule.
- Store money as integer minor units or a fixed-point decimal, never as float.
- Soft-delete user-owned content by default, with a `deleted_at` column.
  Permanent deletion needs explicit product behaviour and a recovery plan.
- Justify each index by a real query. Index foreign keys used in joins.
- Don't create tables for features that are not being built.

## Migrations

- Migrations are committed, ordered, and deterministic. Once a migration has
  been applied anywhere shared, it is append-only.
- Never edit an applied migration. Write a new one.
- Every migration runs cleanly on a blank database and on the previous released
  schema.
- Destructive changes need a written plan and explicit approval before they are
  written. That covers dropping a column or table, narrowing a type, and
  rewriting data. Prefer expand-then-contract: add the new column, migrate
  reads and writes, backfill, then remove the old column in a later release.
- Long-running or locking migrations on large tables must say how they avoid
  downtime.

## Data safety

- Never run tests against a developer's real database or any shared
  environment.
- Never commit database files, dumps, or connection strings containing
  credentials.
- Stale writes must not overwrite newer data. Use a revision or version column,
  or an equivalent check, wherever concurrent edits are possible.
- Keep backups and a tested restore path in place before any destructive
  migration or sync feature ships.

## Testing

- Test repositories and migrations against a real, isolated instance of the same
  engine: a temp file, a container, or a per-test schema.
- Cover clean install, upgrade from the previous schema, constraint violations,
  transaction rollback, concurrency conflicts, and soft delete and restore where
  they exist.

## Project-specific: engine and access

`daemon/persist.rs` owns the session JSON snapshot. Conversation metadata and
pane associations share one private, synced temporary file renamed over the
snapshot; there is no separate registry file or database.

The client's own saved state is `maitty-ui.json` (`client/screen/mod.rs` `Saved`). Project
keys (`order`, `closed`, `names`, `open_branches`) and the top-level `session_order` and
`placed` describe this machine, so a file written before machines reads as it always did.
`machines` holds the same `session_order` and `placed` for each other machine by its
configured name, and a project on another machine is keyed `<machine>\u{1f}<folder>`. A machine
that is not connected, or no longer configured, keeps its entries; they are never pruned.
`machines` is left out of the file while it is empty. `side_group` (`project`, `status`, `machine`; absent is by
project, or by machine in a file whose older `group_machine` is set), `project_sort`, `colours` (`project:<name>` or
`machine:<name in lower case>` to a name of `theme::IDENTITY_COLOURS` or `none`) and `pane_colour` are left out while
empty, so an older build reads the file as before.

The TUI's opened projects are `<app>-projects.json` (`maiker-projects.json`; `<app>-projects-<socket>.json` for a
test server) in the data folder, apart from the desktop app's list: `{"version": 1, "projects": [{"machine": null, "folder": "..."}]}`, in the
order they were opened, `machine` the other machine's configured name (`client/screen/opened_projects.rs`). It is
written atomically, only when the list changed; unknown fields are ignored and missing ones default. A file that does
not parse, or whose `version` is newer, is kept as `<file>.bak` and the list starts empty.

## Project-specific: conventions

The top-level `conversations` list defaults empty for legacy snapshots. Optional
pane `conversation_id` links never establish identity from legacy hook metadata.
The registry validates nonzero IDs/generations, complete absolute bindings and
unique conversation/native-session identities before saving or restoring.
A saved conversation with `worktree_origin` is unreadable to a daemon built before it (`Conversation` denies unknown
fields), which then sets the whole session file aside and starts empty; do not run an older daemon on a newer file.


## Project-specific: migrations workflow


## Project-specific: entities

A conversation stores provider, exact native session ID, optional account label
and profile, config root, executable, cwd, optional worktree, execution kind,
generation and recovery state. It stores no conversation content, credentials,
provider connection or approval authority, including when restore.output=false.
Running/transferring records restore with a checked generation increment and
recovery-required state; linked panes never use legacy most-recent resume.
Recovered metadata remains due for saving until an atomic write succeeds.
A retained registry prevents empty-daemon auto-exit from deleting its snapshot.
Profile persistence does not establish verified native/app-server launch parity;
see [the Codex contract](stack/codex-app-server.md).


Two small files in the data folder name machines. `daemon-id` holds the daemon's own random
128-bit id as hex, made on first start and replaced (with a warning) if unreadable, so a bad
file never stops the daemon. `machine-ids.json` is the window's `{"ids": {name: daemon id}}`,
per user and never synced, written atomically; unknown fields are ignored and a file that does
not parse is kept as `.bak` and starts empty. Neither has a version: a new field is added with a
default.

`<socket id>.providers` (Linux and macOS) holds `{"groups": [{"group": pid, "started": unix seconds}]}`:
the process group of each structured provider the daemon has running and when its leader started,
written atomically. A group is added when its provider starts and struck when it is stopped. A
daemon that dies without stopping its providers leaves its entries, and the next daemon to hold the
socket stops every recorded group that still has processes, then empties the file; a group whose
leader's start time no longer matches (the id belongs to another process) is left alone. A file that
does not parse is an empty record. It holds no pid of anything but a provider and is never in the
saved session.

## Project-specific: usage store

`daemon/usage_store.rs` keeps provider-reported usage per session per day in
`usage-<socket>.json` in the data folder ([ADR 0009](adr/0009-usage-is-provider-reported-never-estimated.md)).
It is a small versioned JSON file (`version`, `rows`, `cursors`), not a database. A row is
(UTC day, session) with agent, folder name, input and output tokens, cost, turns and seconds
working; a cursor is the last running total seen for a session, so only the growth is added and a
restart does not count a session twice. Only what Claude Code and Codex report is stored; a figure
nobody reported is absent, never estimated, and a subscription session stores no cost.

Rows and cursors older than 90 days are pruned on load and on every save. The file is written
private (0600 in a 0700 folder on Unix), synced, then renamed over the old one, off the loop at
most every 30 seconds while something changed and once more when the daemon exits. A file that
does not parse, or whose `version` is newer than the build reads, is renamed to `<file>.bak` and
the store starts empty with a logged warning; it never stops the daemon. Unknown fields are
ignored and missing ones default, so a field can be added without a version bump.

## Project-specific: leftover ticket files

`ticket-keys/` and `ticket-links.json` in the data folder belonged to the removed Tickets feature
([ADR 0013](adr/0013-no-in-app-tickets.md)). Nothing reads them. The daemon deletes exactly those two
names on start (`daemon/leftover_tickets.rs`); not finding them is success, so the removal is
idempotent and needs no marker. Nothing else in the data folder is removed by it.

## Project-specific: saved workspaces

`daemon/workspaces.rs` keeps, per project, the agent sessions that were open when the project was
parked or closed, in `workspaces-<socket>.json` in the data folder: `{"version": 1, "projects":
[{"path": ..., "sessions": [...]}]}`, the project saved last first, at most 50 projects
(`WORKSPACE_PROJECTS_MAX`) and 50 sessions each (`WORKSPACE_SESSIONS_MAX`); the oldest drop off. A
session is the same record as a closed session and is cleaned the same way (`closed_sessions::cleaned`), and
its folder must be absolute, with no control character, at most 4096 bytes; a project path must be too, else the save is
refused. One entry per conversation. `Command::SaveWorkspace` replaces a project's set, and an empty set removes the
project. It holds no message, prompt or terminal output. It is separate from the closed-sessions list, which keeps
its own cap and file, so a saved set is never evicted by sessions closing elsewhere.

Writing and reading are as for closed sessions: private, synced and renamed over the old file off the loop, once more
at exit; a file that does not parse or is from a newer version is renamed to `<file>.bak` and the store starts empty
with a logged warning; every stored entry is checked as a new one is.

## Project-specific: closed sessions

`daemon/closed_sessions.rs` keeps the agent sessions that closed for good or whose agent exited
with an error, in `closed-sessions-<socket>.json` in the data folder: `{"version": 1, "sessions":
[...]}`, newest first, at most 50 (`CLOSED_SESSIONS_MAX`); the oldest drop off. An entry is the
agent, its own conversation id, the folder, the branch, the name and the time (unix seconds), and,
for a session in a linked worktree, that worktree's top folder and its repository's main checkout
(`worktree`, `repo`; absent from entries written before them). It
holds no message, prompt or terminal output; the name is the one you or the agent gave it, cleaned
and cut as a conversation's title is (`clean_title`), and the agent, id and branch are one clean
line each, cut short. A session with no agent or conversation id leaves no entry, and the same
conversation closing again replaces its older entry.

A pane is recorded when a person closes it for good (`close_term`: a closed session once its undo
window has passed, a closed pane, tab or workspace), never while Undo can bring it back, and when
its own process exits with a failure status (`portable-pty`'s exit status, not screen text) while
the daemon did not stop it on purpose (`kill_tree`, an asleep agent, or the daemon stopping). A
hidden spare is never recorded. A conversation's terminal closes at once, with no undo window, and
is recorded then like any pane; what its hooks never reported (agent, conversation id, name) comes
from its conversation's binding and title. An agent running inside a pane's shell is not the pane's
process, so its own exit code is not seen; that pane is recorded when it is closed while the agent
still runs.

The file is written private, synced and renamed over the old one, off the loop each time the list
changes, and once more when the daemon exits; a failed write is tried again with the next one. It
is read at start: a file that does not parse, or whose `version` is newer than the build reads, is
renamed to `<file>.bak` and the list starts empty with a logged warning. Every stored entry is
checked as a new one is, unknown fields are ignored and missing ones default.

Reopening an entry (`daemon/reopen.rs`, `Command::ReopenClosedSession`; the entry is looked up in
this list first, then in the saved workspaces) whose folder is gone makes
its worktree again: only at the recorded `worktree` path, only in the recorded `repo` (which must
still be a main checkout), only from the recorded branch as it exists there now. It never
overwrites or deletes: anything at that path (a folder that is not that worktree, a file, a link)
is refused and left alone, and the folder is made with a create that fails if one appeared since it
was looked at, so git only fills a new empty folder; a failed `git worktree add` removes only that
empty folder and the parent folders that reopen made for it. A branch that is gone, or checked out
in another worktree that is still there, fails with a message naming it and makes nothing. A git
registration in the way, one at that path or holding that branch whose folder is gone, is removed
first, that one only (`git worktree remove <its path>`, without `--force`, so a folder that came
back with changes or untracked files is refused); other registrations whose folder is missing, such
as a worktree on an unplugged drive, are left as they are. When the branch itself is held by a
registration whose folder is missing (say a worktree on an unplugged drive), reopening on that branch
removes that registration, and that worktree is no longer linked to the repository when the drive
returns. An entry with no
`worktree` and `repo` (outside a worktree, or written before them) cannot be made again. Both are
kept only when both are absolute and the entry's folder is inside `worktree`; otherwise both are
dropped.

## Project-specific: structured history cache foundation

Removed with the chat view ([ADR 0023](adr/0023-the-desktop-app-shows-terminals-only.md)). History caches an older version wrote are no longer read.
