import type { AgentTerminals } from '@/data/agentTerminals'
import { withInsideStatus } from './insideStatus'
import type { SessionView } from './session'

/**
 * The sessions the sidebar lists, in `ordered`'s order. A shell a session owns (an agent's own terminal, or a split) is
 * that session's, not a row of its own, but only while the owner is a row itself: ownership is remembered by pane number,
 * which a restarted daemon hands out again, so a stale record can make two shells own each other, or hang a shell from
 * an owner that is not listed. Hidden then, a live shell stayed on screen with no row, and closing its project never
 * reached it. While a start is placing its pane (`startedFrom`), a session it did not know about stays off until its
 * pane is open (`openIds`), so the new row does not jump.
 */
export function listedInSidebar(ordered: readonly SessionView[], owned: AgentTerminals, startedFrom: ReadonlySet<string> | null, openIds: ReadonlySet<string>): SessionView[] {
  const byId = new Map(ordered.map((session) => [session.id, session]))
  const ownersOf = new Map<string, string[]>()
  for (const [owner, shells] of owned) for (const shell of shells) ownersOf.set(shell, [...(ownersOf.get(shell) ?? []), owner])
  const placed = (id: string) => startedFrom === null || startedFrom.has(id) || openIds.has(id)
  // An owner that is owned in turn is not taken as a row here, so a cycle lists every shell in it.
  const isRow = (id: string) => byId.has(id) && placed(id) && !ownersOf.has(id)
  return ordered
    .filter((session) => placed(session.id) && !(ownersOf.get(session.id) ?? []).some(isRow))
    .map((session) => withInsideStatus(session, (owned.get(session.id) ?? []).flatMap((id) => byId.get(id) ?? [])))
}
