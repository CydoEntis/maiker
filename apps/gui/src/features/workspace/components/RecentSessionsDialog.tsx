import { useRef } from 'react'
import { windowRoot } from './windowRoot'
import { Button } from '@/components/ui/button'
import { Dialog, DialogContent } from '@/components/ui/dialog'
import { ModalBody, ModalFoot, ModalHead } from '@/components/ui/modal'
import type { ClosedSession } from '@/api/daemon'
import { RestartServiceButton } from '@/features/updates/RestartServiceButton'
import { agentName } from '../model/agentMessage'
import { ageOf, nowSeconds } from '../model/newChatHost'
import { reopenRefusal, RESTART_TO_REOPEN, useClosedSessions, useReopenRemoved, type RecentRead, type RemakeState } from '../model/recentSessions'
import { tildePath } from '../model/session'
import { AppIcon } from './glyphs'
import type { NewChatRequest } from '../model/startRequest'

type Props = {
  /** The home folder, so a folder under it reads as `~/…`. */
  home: string
  /** Reopens a session whose folder is still there. */
  onPick: (closed: ClosedSession) => void
  /** Starts a session in the folder the service made again (`startNewChat`), so it opens in the view Settings picks. */
  onStart: (request: NewChatRequest) => Promise<void>
  /** The service made a removed folder again and its session started. */
  onReopened: () => void
  onCancel: () => void
}

function Row({ closed, home, now, locked, onPick }: { closed: ClosedSession; home: string; now: number; locked: boolean; onPick: Props['onPick'] }) {
  const refusal = reopenRefusal(closed)
  const off = refusal !== null || locked
  const agent = agentName(closed.agent)
  const where = [agent, tildePath(closed.cwd, home), closed.branch].filter((part): part is string => part !== null && part !== '').join(' · ')
  return (
    <li>
      <button type="button" className="mx-recent-row" aria-disabled={off} title={closed.cwd} onClick={() => { if (!off) onPick(closed) }}>
        <AppIcon process={closed.agent} size={20} />
        <span className="mx-recent-text">
          <span className="mx-recent-title">{closed.title ?? `${agent} session`}</span>
          <span className="mx-recent-where">{where}</span>
        </span>
        <span className="mx-recent-when">{refusal ?? `${closed.folder_present ? '' : 'folder removed · '}closed ${ageOf(closed.at, now)} ago`}</span>
      </button>
    </li>
  )
}

function RemakeLine({ state }: { state: RemakeState }) {
  if (state.kind === 'working') return <p role="status">Making the folder again and starting the session…</p>
  if (state.kind === 'failed') return <p role="alert">{state.message}{state.message === RESTART_TO_REOPEN && <> <RestartServiceButton /></>}</p>
  return null
}

function Body({ read, home, locked, onPick, onRetry }: { read: RecentRead; home: string; locked: boolean; onPick: Props['onPick']; onRetry: () => void }) {
  if (read.kind === 'loading') return <p role="status">Looking for closed sessions…</p>
  if (read.kind === 'older') return <p role="status">The Maiker service needs a restart to see closed sessions. <RestartServiceButton /></p>
  if (read.kind === 'failed') {
    return (
      <p role="status">
        Could not read the closed sessions.{' '}
        <button type="button" className="mx-text-button" onClick={onRetry}>Try again</button>
      </p>
    )
  }
  if (read.list.length === 0) return <p role="status">No closed sessions yet. A session you close shows here a few seconds later.</p>
  const now = nowSeconds()
  return (
    <ul className="mx-recent-list" aria-label="Closed sessions">
      {read.list.map((closed) => <Row key={`${closed.agent}:${closed.session}:${String(closed.at)}`} closed={closed} home={home} now={now} locked={locked} onPick={onPick} />)}
    </ul>
  )
}

/** The agent sessions closed on this computer, newest first; picking one starts its agent in its folder with its conversation. */
export function RecentSessionsDialog({ home, onPick, onStart, onReopened, onCancel }: Props) {
  const { read, retry } = useClosedSessions()
  const remake = useReopenRemoved(onStart, onReopened)
  const pick = (closed: ClosedSession) => {
    if (closed.folder_present) onPick(closed)
    else remake.reopen(closed)
  }
  const dialog = useRef<HTMLDivElement>(null)
  return (
    <Dialog open onOpenChange={(open) => { if (!open) onCancel() }}>
      <DialogContent unstyled asChild container={windowRoot()} aria-describedby={undefined} onOpenAutoFocus={(event) => { event.preventDefault(); dialog.current?.focus() }}>
        <div
          ref={dialog}
          tabIndex={-1}
          aria-label="Recent sessions"
          className="mx-rename mx-modal mx-recent"
          onKeyDown={(event) => {
            // Radix closes on Escape; this keeps the key from reaching the app's own handlers.
            if (event.key === 'Escape') event.stopPropagation()
          }}
        >
          <ModalHead title="Recent sessions" onClose={onCancel} />
          <ModalBody>
          <p>Agent sessions closed on this computer, newest first. Picking one starts its agent in that folder with its conversation; a worktree whose folder was removed is made again first.</p>
          <RemakeLine state={remake.state} />
          <Body read={read} home={home} locked={remake.state.kind === 'working'} onPick={pick} onRetry={retry} />
          </ModalBody>
          <ModalFoot>
            <Button type="button" variant="ghost" size="lg" onClick={onCancel}>Close</Button>
          </ModalFoot>
        </div>
      </DialogContent>
    </Dialog>
  )
}
