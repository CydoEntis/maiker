import { useState } from 'react'
import { Button } from '@/components/ui/button'
import { Dialog, DialogContent } from '@/components/ui/dialog'
import { ModalBody, ModalFoot, ModalHead } from '@/components/ui/modal'
import { Segmented, SegmentedItem } from '@/components/ui/radio-group'
import { errorMessage } from '@/lib/error-message'
import { moveToMachineRefusal, type MoveTarget } from '../model/moveToMachine'
import type { SessionView } from '../model/session'
import { rowTitle } from '../model/sidebar'
import { windowRoot } from './windowRoot'

type Props = {
  session: SessionView
  targets: readonly MoveTarget[]
  onMove: (target: MoveTarget) => Promise<void>
  onClose: () => void
}

/**
 * Move an agent to another machine (MAITTY-693): pick the machine, and say what will happen before it does. The
 * dialog stays open while the move runs and shows why one failed; the session keeps running here until it is done.
 */
export function MoveToMachineDialog({ session, targets, onMove, onClose }: Props) {
  const [picked, setPicked] = useState(targets[0]?.machine ?? null)
  const [moving, setMoving] = useState(false)
  const [failed, setFailed] = useState<string | null>(null)
  const target = targets.find((item) => item.machine === picked) ?? null
  const refusal = moveToMachineRefusal(session, targets)
  const move = () => {
    if (target === null || refusal !== null || moving) return
    setMoving(true)
    setFailed(null)
    onMove(target).then(onClose, (error: unknown) => {
      setFailed(errorMessage(error, 'The move failed'))
      setMoving(false)
    })
  }
  return (
    <Dialog open onOpenChange={(open) => { if (!open && !moving) onClose() }}>
      <DialogContent unstyled asChild container={windowRoot()} aria-describedby={undefined}>
        <div aria-label="Move to another machine" className="mx-rename mx-modal mx-move" onKeyDown={(event) => { if (event.key === 'Escape') event.stopPropagation() }}>
          <ModalHead title={`Move ${rowTitle(session)} to another machine`} onClose={onClose} />
          <ModalBody>
            <p className="mx-fan-lead">Work not yet committed is committed, and its branch{session.branch === null ? '' : ` ${session.branch}`} is pushed to origin. The other machine fetches it into a new worktree, and the conversation carries on there. This session closes once the new one runs; if anything fails, it keeps running here.</p>
            {targets.length > 0 && (
              <Segmented aria-label="Machine" value={picked === null ? '' : String(picked)} onValueChange={(next) => { setPicked(Number(next)) }}>
                {targets.map((item) => <SegmentedItem key={item.machine} value={String(item.machine)}>{item.label}</SegmentedItem>)}
              </Segmented>
            )}
            {refusal !== null && <p className="mx-fan-where" role="status">{refusal}</p>}
            {moving && <p className="mx-fan-where" role="status">{`Moving to ${target?.label ?? 'the machine'}…`}</p>}
            {failed !== null && <p className="mx-move-failed" role="alert">{failed}</p>}
          </ModalBody>
          <ModalFoot>
            <Button type="button" variant="ghost" size="lg" disabled={moving} onClick={onClose}>Cancel</Button>
            <Button type="button" size="lg" disabled={target === null || refusal !== null || moving} onClick={move}>{moving ? 'Moving…' : 'Move'}</Button>
          </ModalFoot>
        </div>
      </DialogContent>
    </Dialog>
  )
}
