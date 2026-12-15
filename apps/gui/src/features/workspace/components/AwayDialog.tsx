import { useRef } from 'react'
import { Button } from '@/components/ui/button'
import { Dialog, DialogContent } from '@/components/ui/dialog'
import { ModalBody, ModalFoot, ModalHead } from '@/components/ui/modal'
import { StatusIcon } from '@/components/ui/status-icon'
import { awayFor, didWords, type AwayRow } from '../model/away'
import type { SessionView } from '../model/session'
import { rowTitle } from '../model/sidebar'
import { windowRoot } from './windowRoot'

const MARK_PX = 14
/** Rows with a number key of their own. */
const NUMBERED = 9

type Props = {
  rows: AwayRow[]
  /** How long you were away, in seconds. */
  gone: number
  sessions: ReadonlyMap<string, SessionView>
  onJump: (id: string) => void
  onClose: () => void
}

function Row({ row, session, index, onJump }: { row: AwayRow; session: SessionView; index: number; onJump: (id: string) => void }) {
  const place = session.machineName ?? 'this computer'
  return (
    <li>
      <button type="button" className="mx-recent-row mx-away-row" onClick={() => { onJump(row.id) }}>
        {index < NUMBERED && <kbd className="mx-keycap">{index + 1}</kbd>}
        <StatusIcon status={session.status} size={MARK_PX} />
        <span className="mx-recent-text">
          <span className="mx-recent-title">{rowTitle(session)}<span className="mx-away-place"> · {place}</span></span>
          {row.needs !== null && <span className="mx-away-needs">{row.needs === '' ? 'Needs you' : `Needs you: ${row.needs}`}</span>}
          <span className="mx-recent-where">{didWords(row)}</span>
        </span>
      </button>
    </li>
  )
}

/**
 * What each agent did while you were away, on every machine (MAITTY-691): turns finished, files those turns changed, what they
 * cost, and why it needs you now; those that need you first. A row, or its number, goes to that session.
 */
export function AwayDialog({ rows, gone, sessions, onJump, onClose }: Props) {
  const dialog = useRef<HTMLDivElement>(null)
  const listed = rows.flatMap((row) => {
    const session = sessions.get(row.id)
    return session === undefined ? [] : [{ row, session }]
  })
  const jump = (id: string) => { onClose(); onJump(id) }
  return (
    <Dialog open onOpenChange={(open) => { if (!open) onClose() }}>
      <DialogContent unstyled asChild container={windowRoot()} aria-describedby={undefined} onOpenAutoFocus={(event) => { event.preventDefault(); dialog.current?.focus() }}>
        <div
          ref={dialog}
          tabIndex={-1}
          aria-label="While you were away"
          className="mx-rename mx-modal mx-away"
          onKeyDown={(event) => {
            // Radix closes on Escape; this keeps the key from reaching the app's own handlers.
            if (event.key === 'Escape') event.stopPropagation()
            const picked = /^[1-9]$/.test(event.key) ? listed[Number(event.key) - 1] : undefined
            if (picked !== undefined && !event.ctrlKey && !event.metaKey && !event.altKey) {
              event.preventDefault()
              jump(picked.row.id)
            }
          }}
        >
          <ModalHead title={`While you were away · ${awayFor(gone)}`} onClose={onClose} />
          <ModalBody>
            <ul className="mx-recent-list" aria-label="What each agent did, those that need you first">
              {listed.map(({ row, session }, index) => <Row key={row.id} row={row} session={session} index={index} onJump={jump} />)}
            </ul>
          </ModalBody>
          <ModalFoot>
            <Button type="button" variant="ghost" size="lg" onClick={onClose}>Close</Button>
          </ModalFoot>
        </div>
      </DialogContent>
    </Dialog>
  )
}
