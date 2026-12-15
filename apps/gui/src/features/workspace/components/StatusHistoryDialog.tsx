import { useRef } from 'react'
import { Button } from '@/components/ui/button'
import { Dialog, DialogContent } from '@/components/ui/dialog'
import { ModalBody, ModalFoot, ModalHead } from '@/components/ui/modal'
import { StatusIcon } from '@/components/ui/status-icon'
import { stateWord, whyWords } from '../model/hoverCard'
import { agentLabel, type SessionView } from '../model/session'
import { rowTitle } from '../model/sidebar'
import { statusHistory } from '../model/statusHistory'
import { windowRoot } from './windowRoot'

const MS_PER_SECOND = 1000
const MARK_PX = 14

/** A time of day on this computer's clock, to the second. */
function clockOf(ms: number): string {
  return new Date(ms).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit', second: '2-digit' })
}

/**
 * Why a session has the status it has (MAITTY-696): the status now with what set it and since when, then every change
 * the daemon made with its source, the shell's commands, and the reports it refused, shown as ignored. It only tells:
 * the daemon decides every status (ADR 0003).
 */
export function StatusHistoryDialog({ session, onClose }: { session: SessionView; onClose: () => void }) {
  const dialog = useRef<HTMLDivElement>(null)
  const lines = statusHistory(session.timeline, session.ignoredReports)
  const why = session.statusWhy === '' ? 'No reason recorded' : whyWords(session.statusWhy, agentLabel(session.process)).replace(/^Why: /, '')
  return (
    <Dialog open onOpenChange={(open) => { if (!open) onClose() }}>
      <DialogContent unstyled asChild container={windowRoot()} aria-describedby={undefined} onOpenAutoFocus={(event) => { event.preventDefault(); dialog.current?.focus() }}>
        <div
          ref={dialog}
          tabIndex={-1}
          aria-label="Status history"
          className="mx-rename mx-modal mx-history"
          onKeyDown={(event) => {
            // Radix closes on Escape; this keeps the key from reaching the app's own handlers.
            if (event.key === 'Escape') event.stopPropagation()
          }}
        >
          <ModalHead title={`Status history · ${rowTitle(session)}`} onClose={onClose} />
          <ModalBody>
            <p className="mx-history-now">
              <StatusIcon status={session.status} size={MARK_PX} />
              <b>{stateWord(session)}</b>
              {session.statusSince !== null && <span> since {clockOf(session.statusSince)}</span>}
              <span>: {why}</span>
            </p>
            {lines.length === 0
              ? <p role="status">Nothing yet. Each change shows here with what set it as the agent reports it.</p>
              : (
                <ol className="mx-recent-list mx-history-list" aria-label="Status changes, newest first">
                  {lines.map((line, index) => (
                    <li key={`${String(line.at)}-${String(index)}`} className={`mx-history-line is-${line.tone}`}>
                      <span className="mx-history-at">{clockOf(line.at * MS_PER_SECOND)}</span>
                      <span className="mx-history-label">{line.label}</span>
                      {line.detail !== '' && <span className="mx-history-detail">{line.detail}</span>}
                    </li>
                  ))}
                </ol>
              )}
          </ModalBody>
          <ModalFoot>
            <Button type="button" variant="ghost" size="lg" onClick={onClose}>Close</Button>
          </ModalFoot>
        </div>
      </DialogContent>
    </Dialog>
  )
}
