# 0023. The desktop app shows terminals only

- **Status:** Accepted
- **Date:** 2026-12-10

## Context

The desktop app had a chat view that drew each agent's conversation itself, over a structured
runtime in the daemon. Keeping it working meant following every agent's own protocol, and it
never became reliable. An agent's terminal program works with every agent as it ships.

## Decision

- The desktop app shows every session as the agent's own terminal. It starts no structured
  conversations and does not list them.
- The daemon's structured conversation code is not part of any supported feature and is to be
  removed. Parts that terminal sessions use, such as following a transcript to name a session,
  stay.

## Alternatives considered

- **Keep both views**: rejected, the chat view cost the most work and caused the most faults.

## Consequences

- An agent that has no terminal program of its own (run only over ACP) cannot be started from
  the desktop app.
- There is no New session screen and no Open a project step: a new session is a terminal, and the
  sidebar groups each one under the project of the folder it is in. Only git repositories stay
  listed once nothing is open in them. Agent, model and permission mode are typed in the terminal.
