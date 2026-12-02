import type { MachineProjects } from './openedProjects'
import type { SessionView } from './session'

/**
 * The ids of the sessions listed under No project (`machines`' loose groups), with those kept before (`kept`) that are
 * still listed: a session that moves out of its loose folder stays loose while it runs. `kept` itself when nothing
 * changed, so a caller stores it only when it differs. A session no longer in `sessions` is let go; with `sessions` null
 * (not read yet) none is.
 */
export function looseSessionIds(machines: readonly MachineProjects[], sessions: readonly SessionView[] | null, kept: ReadonlySet<string>): ReadonlySet<string> {
  const listed = sessions === null ? null : new Set(sessions.map((session) => session.id))
  const next = new Set(listed === null ? kept : [...kept].filter((id) => listed.has(id)))
  for (const machine of machines) {
    for (const entry of machine.projects) {
      if (entry.loose === true) for (const session of entry.sessions) next.add(session.id)
    }
  }
  return next.size === kept.size && [...next].every((id) => kept.has(id)) ? kept : next
}
