import { useRef, useState, type KeyboardEvent } from 'react'
import { Button } from '@/components/ui/button'
import { Dialog, DialogContent } from '@/components/ui/dialog'
import { ModalBody, ModalFoot, ModalHead } from '@/components/ui/modal'
import { StatusIcon } from '@/components/ui/status-icon'
import type { TurnSpan } from '@/features/inspect/turnRange'
import type { ReviewItem } from '../model/reviewQueue'
import type { SessionView } from '../model/session'
import { rowTitle } from '../model/sidebar'
import { windowRoot } from './windowRoot'

const MARK_PX = 14

export type ReviewActions = {
  /** Its turn's changes beside it (the whole worktree's when the turn is not known). */
  onRead: (id: string, turn: TurnSpan | null) => void
  /** Looked at: off the list (the daemon's Done becomes seen). */
  onApprove: (id: string) => void
  /** Its worktree's branch into the main checkout's. */
  onMerge: (id: string) => void
  /** Typed into its agent, which starts its next turn. */
  onFeedback: (id: string, text: string) => void
}

type Props = ReviewActions & {
  items: ReviewItem[]
  sessions: ReadonlyMap<string, SessionView>
  onClose: () => void
}

const KEYS = [['Enter', 'read'], ['A', 'approve'], ['M', 'merge'], ['F', 'feedback']] as const

function filesWords(item: ReviewItem): string {
  if (item.files === null) return 'files changed: not known'
  return item.files === 1 ? '1 file changed' : `${String(item.files)} files changed`
}

/**
 * The review queue (MAITTY-694): every finished turn not yet looked at, on every machine, the newest last, to step
 * through from the keyboard: read its changes, approve it, merge its worktree, or tell its agent what to change.
 */
export function ReviewQueueDialog({ items, sessions, onRead, onApprove, onMerge, onFeedback, onClose }: Props) {
  const dialog = useRef<HTMLDivElement>(null)
  const listed = items.flatMap((item) => {
    const session = sessions.get(item.id)
    return session === undefined ? [] : [{ item, session }]
  })
  const [sel, setSel] = useState(0)
  const [writing, setWriting] = useState<{ id: string; text: string } | null>(null)
  const at = Math.min(sel, Math.max(0, listed.length - 1))
  const current = listed[at]

  const act = (pressed: string, item: ReviewItem) => {
    const key = pressed.length === 1 ? pressed.toLowerCase() : pressed
    if (key === 'Enter' || key === 'd') {
      onClose()
      onRead(item.id, item.turn)
    } else if (key === 'a') onApprove(item.id)
    else if (key === 'm' && item.mergeable) onMerge(item.id)
    else if (key === 'f') setWriting({ id: item.id, text: '' })
    else return false
    return true
  }

  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    // Radix closes on Escape; this keeps the key from reaching the app's own handlers.
    if (event.key === 'Escape') event.stopPropagation()
    if (writing !== null || event.ctrlKey || event.metaKey || event.altKey) return
    if (event.key === 'ArrowDown' || event.key === 'j') setSel(Math.min(at + 1, listed.length - 1))
    else if (event.key === 'ArrowUp' || event.key === 'k') setSel(Math.max(at - 1, 0))
    else if (current === undefined || !act(event.key, current.item)) return
    event.preventDefault()
  }

  const send = () => {
    if (writing === null || writing.text.trim() === '') return
    onFeedback(writing.id, writing.text.trim())
    setWriting(null)
    dialog.current?.focus()
  }

  return (
    <Dialog open onOpenChange={(open) => { if (!open) onClose() }}>
      <DialogContent unstyled asChild container={windowRoot()} aria-describedby={undefined} onOpenAutoFocus={(event) => { event.preventDefault(); dialog.current?.focus() }}>
        <div ref={dialog} tabIndex={-1} aria-label="Review queue" className="mx-rename mx-modal mx-review" onKeyDown={onKeyDown}>
          <ModalHead title={`Review · ${String(listed.length)} finished`} onClose={onClose} />
          <ModalBody>
            {listed.length === 0
              ? <p className="mx-review-empty" role="status">Nothing to review: every finished turn has been looked at.</p>
              : (
                <ul className="mx-recent-list" aria-label="Finished turns, the newest last">
                  {listed.map(({ item, session }, index) => (
                    <li key={item.id}>
                      <div className={`mx-recent-row mx-review-row${index === at ? ' is-current' : ''}`} aria-current={index === at} onClick={() => { setSel(index) }}>
                        <StatusIcon status={session.status} size={MARK_PX} />
                        <span className="mx-recent-text">
                          <span className="mx-recent-title">{rowTitle(session)}<span className="mx-away-place"> · {session.machineName ?? 'this computer'}</span></span>
                          <span className="mx-recent-where">{filesWords(item)}{session.branch === null ? '' : ` · ${session.branch}`}</span>
                        </span>
                        <span className="mx-review-acts">
                          <Button type="button" variant="ghost" size="sm" onClick={() => { act('Enter', item) }}>Read</Button>
                          <Button type="button" variant="ghost" size="sm" onClick={() => { act('a', item) }}>Approve</Button>
                          <Button type="button" variant="ghost" size="sm" disabled={!item.mergeable} title={item.mergeable ? 'Merge its branch into the main checkout’s' : 'Only a worktree on this computer merges from here'} onClick={() => { act('m', item) }}>Merge</Button>
                          <Button type="button" variant="ghost" size="sm" onClick={() => { act('f', item) }}>Feedback</Button>
                        </span>
                      </div>
                      {writing?.id === item.id && (
                        <textarea
                          className="mx-review-feedback"
                          aria-label={`What ${rowTitle(session)} should change`}
                          placeholder="What should it change? Enter sends it, Esc puts it away"
                          autoFocus
                          value={writing.text}
                          onChange={(event) => { setWriting({ id: item.id, text: event.target.value }) }}
                          onKeyDown={(event) => {
                            if (event.key === 'Enter' && !event.shiftKey) { event.preventDefault(); send() }
                            if (event.key === 'Escape') { event.preventDefault(); event.stopPropagation(); setWriting(null); dialog.current?.focus() }
                          }}
                        />
                      )}
                    </li>
                  ))}
                </ul>
              )}
          </ModalBody>
          <ModalFoot>
            <span className="mx-review-keys">{KEYS.map(([key, word]) => <span key={key}><kbd className="mx-keycap">{key}</kbd> {word}</span>)}</span>
            <Button type="button" variant="ghost" size="lg" onClick={onClose}>Close</Button>
          </ModalFoot>
        </div>
      </DialogContent>
    </Dialog>
  )
}
