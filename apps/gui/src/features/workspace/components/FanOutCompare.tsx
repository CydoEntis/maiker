import { Button } from '@/components/ui/button'
import { Dialog, DialogContent } from '@/components/ui/dialog'
import { ModalBody, ModalFoot, ModalHead } from '@/components/ui/modal'
import { StatusIcon } from '@/components/ui/status-icon'
import { repoDiff, type RepoDiff } from '@/features/inspect/api'
import { useRepoQuery } from '@/features/inspect/useRepoQuery'
import { membersOf, type FanOut } from '../model/fanOut'
import { agentLabel, type SessionView } from '../model/session'
import { windowRoot } from './windowRoot'

/** How often each column reads its worktree's changes again while the agents work. */
const COMPARE_REFRESH_MS = 5000
/** Files a column lists before it says how many more. */
const FILES_LISTED = 12
const MARK_PX = 14

type Props = {
  fan: FanOut
  sessions: readonly SessionView[]
  /** Keep this agent's worktree; the others go once asked. */
  onKeep: (id: string) => void
  /** Its changes beside it, to read in full. */
  onRead: (id: string) => void
  onClose: () => void
}

function Totals({ diff }: { diff: RepoDiff }) {
  const added = diff.files.reduce((sum, file) => sum + file.additions, 0)
  const removed = diff.files.reduce((sum, file) => sum + file.deletions, 0)
  return <span className="mx-fan-totals">{`${String(diff.total_files)} files · `}<span className="mx-fan-add">+{added}</span> <span className="mx-fan-del">−{removed}</span></span>
}

function Column({ session, onKeep, onRead }: { session: SessionView; onKeep: () => void; onRead: () => void }) {
  const diff = useRepoQuery(session.pane, ['diff', 'fan', session.machine], () => repoDiff(session.pane, null, session.machine), COMPARE_REFRESH_MS)
  return (
    <section className="mx-fan-col" aria-label={`${agentLabel(session.process)} on ${session.branch ?? 'its branch'}`}>
      <header className="mx-fan-col-head">
        <StatusIcon status={session.status} size={MARK_PX} />
        <span className="mx-fan-col-name">{agentLabel(session.process)}</span>
        <span className="mx-fan-col-branch">{session.branch}</span>
      </header>
      {diff.data === undefined
        ? <p className="mx-fan-col-note" role="status">{diff.isError ? 'Could not read its changes' : 'Reading its changes…'}</p>
        : (
          <>
            <Totals diff={diff.data} />
            <ul className="mx-fan-files">
              {diff.data.files.slice(0, FILES_LISTED).map((file) => (
                <li key={file.path}><span className="mx-fan-path">{file.path}</span> <span className="mx-fan-add">+{file.additions}</span> <span className="mx-fan-del">−{file.deletions}</span></li>
              ))}
              {diff.data.files.length > FILES_LISTED && <li className="mx-fan-col-note">{`and ${String(diff.data.files.length - FILES_LISTED)} more`}</li>}
            </ul>
          </>
        )}
      <footer className="mx-fan-col-foot">
        <Button type="button" variant="ghost" size="sm" onClick={onRead}>Read the changes</Button>
        <Button type="button" size="sm" onClick={onKeep}>Keep this one</Button>
      </footer>
    </section>
  )
}

/**
 * A fan-out's agents side by side (MAITTY-694): what each changed in its worktree, read again while they work. Keeping
 * one asks before the others' worktrees and sessions go.
 */
export function FanOutCompare({ fan, sessions, onKeep, onRead, onClose }: Props) {
  const members = membersOf(fan, sessions).flatMap((member) => sessions.filter((session) => session.id === member.id))
  return (
    <Dialog open onOpenChange={(open) => { if (!open) onClose() }}>
      <DialogContent unstyled asChild container={windowRoot()} aria-describedby={undefined}>
        <div aria-label="Compare the fan-out" className="mx-rename mx-modal mx-fan-compare" onKeyDown={(event) => { if (event.key === 'Escape') event.stopPropagation() }}>
          <ModalHead title={`Compare · ${fan.prompt}`} onClose={onClose} />
          <ModalBody>
            {members.length === 0
              ? <p className="mx-fan-col-note" role="status">None of its agents is open any more.</p>
              : <div className="mx-fan-cols">{members.map((session) => <Column key={session.id} session={session} onKeep={() => { onKeep(session.id) }} onRead={() => { onRead(session.id) }} />)}</div>}
          </ModalBody>
          <ModalFoot>
            <Button type="button" variant="ghost" size="lg" onClick={onClose}>Close</Button>
          </ModalFoot>
        </div>
      </DialogContent>
    </Dialog>
  )
}
