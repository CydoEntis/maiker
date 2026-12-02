import { useQueries } from '@tanstack/react-query'
import { useMemo } from 'react'
import { listFolders } from '@/api/folders'
import type { MachineHead } from './model/machines'
import type { SessionView } from './model/session'

/** What the window knows of other machines' home folders, where a session with no project starts there. */
export type MachineHomes = {
  /** Each machine's home folder as it reads it (`/` between folders), by the machine's name in lower case. */
  readonly homes: ReadonlyMap<string, string>
  /** Every machine with a session here has been asked: its home is known, or it could not be read. */
  readonly known: boolean
}

/** The `~` a machine's service reads as its home folder. */
const HOME = '~'

/**
 * Asks each other machine that can be reached for its home folder, once a run: the place its sessions with no project
 * start (`groupByProject`). A machine that cannot say counts as asked, and its sessions are placed as before.
 */
export function useMachineHomes(heads: readonly MachineHead[], sessions: readonly SessionView[]): MachineHomes {
  const remote = heads.filter((head): head is MachineHead & { name: string } => head.name !== null)
  // Asked once its line is up: before, the question would only wait out its time.
  const reachable = (head: MachineHead) => head.chip?.tone === 'ok'
  const answers = useQueries({
    queries: remote.map((head) => ({
      queryKey: ['machine-home', head.name.toLowerCase()],
      queryFn: async () => (await listFolders(head.machine, HOME)).path,
      enabled: reachable(head),
      staleTime: Number.POSITIVE_INFINITY,
      retry: 1,
    })),
  })
  // Only a machine being asked holds saving back; one not reached, or that did not answer, is placed as before.
  const asking = new Set(remote.flatMap((head, index) => (reachable(head) && answers[index]?.isPending === true ? [head.name.toLowerCase()] : [])))
  const known = !sessions.some((session) => session.machineName !== null && asking.has(session.machineName.toLowerCase()))
  // The answers as text, so the map is made again only when one of them changes.
  const found = JSON.stringify(remote.flatMap((head, index) => {
    const path = answers[index]?.data
    return path === undefined || path === '' ? [] : [[head.name.toLowerCase(), path]]
  }))
  const homes = useMemo(() => new Map(JSON.parse(found) as [string, string][]), [found])
  return { homes, known }
}
