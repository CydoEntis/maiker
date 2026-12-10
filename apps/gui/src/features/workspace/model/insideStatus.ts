import type { SessionView } from './session'

/**
 * A session's row as the sidebar shows it when it has agents in its own splits: they have no row, so one that needs the
 * person, or else is working, shows on the session's.
 */
export function withInsideStatus(session: SessionView, inside: readonly SessionView[]): SessionView {
  const agents = inside.filter((other) => other.conversation.agent && !other.ended)
  const urgent = agents.find((other) => other.status === 'needs') ?? agents.find((other) => other.status === 'working')
  if (urgent === undefined || session.status === 'needs') return session
  if (urgent.status === 'working' && session.status === 'working') return session
  return { ...session, status: urgent.status }
}
