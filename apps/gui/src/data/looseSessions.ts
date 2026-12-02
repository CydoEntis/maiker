import { z } from 'zod'

const STORAGE_KEY = 'maiker.gui.loose-sessions.v1'

const StoredSchema = z.array(z.string())

/**
 * The sessions listed under No project, by id, so one that moved into a repository since stays there after the window
 * restarts (`groupByProject`'s `keptLoose`). An empty set when nothing is kept or it cannot be read. Never throws.
 */
export function readLooseSessions(): ReadonlySet<string> {
  try {
    const stored = localStorage.getItem(STORAGE_KEY)
    if (stored === null) return new Set()
    const parsed = StoredSchema.safeParse(JSON.parse(stored))
    if (parsed.success) return new Set(parsed.data)
    console.warn('Ignoring unsupported Maiker loose sessions', parsed.error)
  } catch (error) {
    console.warn('Ignoring invalid Maiker loose sessions', error)
  }
  return new Set()
}

/** Keeps the sessions listed under No project; a failure to write is logged, never thrown. */
export function writeLooseSessions(ids: ReadonlySet<string>): void {
  try {
    localStorage.setItem(STORAGE_KEY, JSON.stringify([...ids]))
  } catch (error) {
    console.warn('Could not keep the sessions with no project', error)
  }
}
