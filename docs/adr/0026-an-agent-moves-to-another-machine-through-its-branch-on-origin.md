# 0026. An agent moves to another machine through its branch on origin

- **Status:** Accepted; amends [0007](0007-multiple-machines.md) for this one move
- **Date:** 2026-12-15

## Context

People start an agent on a laptop and want it to carry on on a server before they close the lid
(MAITTY-693). A move has to carry three things: the branch, the work not yet committed, and the
agent's conversation, which the agent keeps in a file on the machine it runs on. [0007](0007-multiple-machines.md)
allows one change on another machine (a new worktree) and keeps conversations on their machine.

## Decision

- **The work travels through the branch on `origin`.** At a turn boundary this computer's daemon
  commits what is not committed yet as one commit of its own (`Maiker: work in progress, moved to
  <machine>`) and pushes the branch to `origin` (`push -u` when it has no upstream; never forced).
  The other machine's daemon fetches that branch from its own `origin`, which must be the same
  repository (the two `origin` addresses are compared), and makes a new worktree of it, with the
  same checks as any new worktree.
- **The conversation travels as a file.** This computer's daemon names the agent's own conversation
  file (it already reads it, [0003](0003-status-and-conversation-trust.md)); the window uploads it
  over the hardened ssh line into the other machine's private paste folder, as any sent file. The
  other machine's daemon copies it from that folder, and only from there, to where its agent looks
  for it (Claude: under its projects folder for the new worktree; Codex: under its sessions folder),
  never over a file already there. Nothing is read from the other machine.
- **The other machine starts the agent's own resume** in the new worktree (`claude --resume <id>`,
  `codex resume <id>`), the session id checked as a plain id first.
- **The original closes only once the new session runs.** Any failure before that leaves it
  running where it was, and says which step failed and why. A commit already pushed stays: it
  is the person's work, on their branch.
- Claude Code and Codex move; other agents say they cannot yet. In this version an agent moves from
  this computer to another machine. Moving back, and between two other machines, come later.
- Two messages, at protocol 145: `Command::PrepareMove` to this computer's daemon (refused while
  the agent is mid-turn) and `Command::TakeMove` to the other machine's, taken only from a person's
  window. The window only talks to a machine on its own version or newer ([0007](0007-multiple-machines.md)),
  so the other machine always reads them.

## Alternatives considered

- **A git bundle over ssh:** no `origin` needed, but the other machine would run git on a file sent
  from here, a new kind of change there beyond a worktree. Rejected while `origin` works for both.
- **Reading or writing the transcript over ssh with a script of its own:** rejected for the reason
  in 0007; the upload uses the one mechanism already there, and the daemon that owns the agent
  places the file.

## Consequences

- Both machines need to reach the same `origin`; a move says so when they do not.
- A moved branch has one more commit, the work that was not committed; the agent and the person
  see it in the log.
- The other machine's paste folder briefly holds the conversation file; the paste script's own
  clean-up removes it after seven days.
