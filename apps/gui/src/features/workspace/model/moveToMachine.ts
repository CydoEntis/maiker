import { LOCAL_MACHINE } from '@/api/machines'
import { abilitiesOf } from './agentAbilities'
import type { MachineHead } from './machines'
import type { SessionView } from './session'
import { isShell } from './sidebar'

/** A machine an agent can move to: connected, and not this computer. */
export type MoveTarget = { machine: number; name: string; label: string }

/** How long the machine gets to list the moved agent's session once it has started it. */
export const MOVED_LISTED_WAIT_MS = 20_000
export const MOVED_LISTED_POLL_MS = 250

/** The machines an agent can move to, in the sidebar's order. A machine not yet connected has a negative number. */
export function moveTargets(heads: readonly MachineHead[]): MoveTarget[] {
  return heads.flatMap((head) => (head.machine > LOCAL_MACHINE && !head.down && head.name !== null ? [{ machine: head.machine, name: head.name, label: head.label }] : []))
}

/** Why `session` cannot move to another machine now, or null when it can (ADR 0026). The daemons check again. */
export function moveToMachineRefusal(session: SessionView, targets: readonly MoveTarget[]): string | null {
  if (session.machine !== LOCAL_MACHINE) return 'For now an agent moves from this computer to another machine, not back'
  if (isShell(session)) return 'There is no agent running in it to move'
  if (!abilitiesOf(session.process).moveToWorktree) return 'Moving this agent is not supported yet: Claude Code and Codex can move'
  if (session.repoRoot === null) return 'It is not in a git repository, so its work has no branch to travel on'
  if (session.agentSession == null) return 'Its conversation is not known yet: send it a message first'
  if (session.status === 'working' || session.status === 'needs') return 'It is in the middle of a turn: wait for it to finish, then move it'
  if (targets.length === 0) return 'No other machine is connected'
  return null
}
