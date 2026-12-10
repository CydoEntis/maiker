import { type MachineProjects, type ProjectSessions } from './openedProjects'

/** The opened project `sessionId` is placed in, with its sessions; null for a session no machine lists. */
export function projectOfSession(machines: readonly MachineProjects[], sessionId: string): ProjectSessions | null {
  for (const machine of machines) {
    const found = machine.projects.find((entry) => entry.sessions.some((session) => session.id === sessionId))
    if (found !== undefined) return found
  }
  return null
}
