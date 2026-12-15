import { type RefObject, useCallback, useMemo, useState } from 'react'
import { closeSession } from '@/api/daemon'
import { moveAgentToMachine } from '@/api/machines'
import { toast } from '@/lib/toast'
import type { MachineHead, RemoteMachine } from './model/machines'
import { MOVED_LISTED_POLL_MS, MOVED_LISTED_WAIT_MS, moveTargets, type MoveTarget } from './model/moveToMachine'
import type { SessionView } from './model/session'

const pause = (ms: number) => new Promise<void>((resolve) => { window.setTimeout(resolve, ms) })

/**
 * Moving an agent to another machine (MAITTY-693, ADR 0026): which session's move is being chosen, and the move. The
 * original is closed only once the other machine lists the new session; any failure before that leaves it running,
 * and the error says why.
 */
export function useMoveToMachine({ heads, machinesRef, open }: {
  heads: readonly MachineHead[]
  machinesRef: RefObject<ReadonlyMap<number, RemoteMachine>>
  /** Shows a session in the window. */
  open: (id: string) => void
}) {
  const [movingId, setMovingId] = useState<string | null>(null)
  const targets = useMemo(() => moveTargets(heads), [heads])

  const move = useCallback(async (session: SessionView, target: MoveTarget): Promise<void> => {
    const listed = () => machinesRef.current.get(target.machine)?.conversations ?? []
    const known = new Set(listed().map((item) => item.id))
    const moved = await moveAgentToMachine(session.pane, target.machine)
    const deadline = Date.now() + MOVED_LISTED_WAIT_MS
    for (;;) {
      const fresh = listed().find((item) => item.kind === 'terminal' && !known.has(item.id))
      if (fresh !== undefined) {
        await closeSession({ id: session.id })
        open(fresh.id)
        toast.success(`Moved to ${target.label}${moved.committed ? `. Work not yet committed was committed on ${moved.branch} first` : ''}`)
        return
      }
      if (Date.now() > deadline) throw new Error(`${target.label} started it in ${moved.folder} but did not list the session, so this one keeps running. Close one of the two yourself.`)
      await pause(MOVED_LISTED_POLL_MS)
    }
  }, [machinesRef, open])

  return useMemo(() => ({ movingId, setMovingId, targets, move }), [movingId, targets, move])
}
