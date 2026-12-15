import { useRef, useState } from 'react'
import { useQueryClient } from '@tanstack/react-query'
import { Button } from '@/components/ui/button'
import { Dialog, DialogContent } from '@/components/ui/dialog'
import { ModalBody, ModalFoot, ModalHead } from '@/components/ui/modal'
import { LOCAL_MACHINE } from '@/api/machines'
import { PickBox } from '@/features/workspace/components/SessionPicker'
import { windowRoot } from '@/features/workspace/components/windowRoot'
import { repoRestoreFiles, repoSnapshots, restoreSnapshot, type RepoSnapshot } from './api'
import { rewindPoints, type RewindPoint } from './rewindPoints'
import { messageOf, useRepoQuery } from './useRepoQuery'

const MS_PER_SECOND = 1000

type Props = {
  term: number
  /** The machine the pane is on (0: this computer), whose daemon keeps the snapshots and rewinds. */
  machine?: number
  /** Says how the rewind went, once it is done. */
  onNotice: (text: string) => void
  onClose: () => void
}

/** A time of day on this computer's clock, to the second. */
function clockOf(seconds: number): string {
  return new Date(seconds * MS_PER_SECOND).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit', second: '2-digit' })
}

function FileList({ term, machine, point }: { term: number; machine: number; point: RewindPoint }) {
  const files = useRepoQuery(term, ['rewind', point.commit, machine], () => repoRestoreFiles(term, point.commit, machine))
  if (files.isPending) return <p role="status">Reading what it would change…</p>
  if (files.isError) return <p role="alert">Could not read what it would change: {messageOf(files.error)}</p>
  if (files.data.total === 0) return <p role="status">The files are already as they were then; nothing would change.</p>
  const more = files.data.total - files.data.paths.length
  return (
    <>
      <p>{files.data.total === 1 ? '1 file changes back:' : `${String(files.data.total)} files change back:`}</p>
      <ul className="mx-recent-list mx-rewind-files" aria-label="Files the rewind changes">
        {files.data.paths.map((path) => <li key={path} className="mx-rewind-file">{path}</li>)}
        {more > 0 && <li className="mx-rewind-file is-more">and {more} more</li>}
      </ul>
    </>
  )
}

/**
 * Rewinds a session's checkout to before one of its agent's turns, from the snapshots its daemon took (MAITTY-695): pick a turn,
 * read which files change back, then rewind. The daemon keeps what is there first, so the newest "Undo the rewind" row takes it
 * back; it refuses while an agent works in the checkout, and that refusal is shown here in its words.
 */
export function RewindDialog({ term, machine = LOCAL_MACHINE, onNotice, onClose }: Props) {
  const dialog = useRef<HTMLDivElement>(null)
  const queryClient = useQueryClient()
  const snapshots = useRepoQuery<RepoSnapshot[]>(term, ['snapshots', 'rewind', machine], () => repoSnapshots(term, machine))
  const [picked, setPicked] = useState<RewindPoint | null>(null)
  const [tell, setTell] = useState(true)
  const [state, setState] = useState<{ kind: 'idle' } | { kind: 'working' } | { kind: 'failed'; message: string }>({ kind: 'idle' })
  const points = snapshots.data ? rewindPoints(snapshots.data) : []
  const rewind = async (point: RewindPoint) => {
    setState({ kind: 'working' })
    try {
      const changed = await restoreSnapshot(term, point.commit, tell, machine)
      await queryClient.invalidateQueries({ queryKey: ['repo', term] })
      const files = changed === 1 ? '1 file' : `${String(changed)} files`
      onNotice(point.undo ? `Undid the rewind: ${files} changed back.` : `Rewound ${files}. Rewind… has an Undo row to take it back.`)
      onClose()
    } catch (error) {
      setState({ kind: 'failed', message: messageOf(error) })
    }
  }
  return (
    <Dialog open onOpenChange={(open) => { if (!open) onClose() }}>
      <DialogContent unstyled asChild container={windowRoot()} aria-describedby={undefined} onOpenAutoFocus={(event) => { event.preventDefault(); dialog.current?.focus() }}>
        <div
          ref={dialog}
          tabIndex={-1}
          aria-label="Rewind"
          className="mx-rename mx-modal mx-rewind"
          onKeyDown={(event) => {
            // Radix closes on Escape; this keeps the key from reaching the app's own handlers.
            if (event.key === 'Escape') event.stopPropagation()
          }}
        >
          <ModalHead title="Rewind to before a turn" onClose={onClose} />
          <ModalBody>
            <p>The files go back to how they were before the turn you pick; later turns' changes go too. What is there now is kept first, so it can be undone.</p>
            {snapshots.isPending && <p role="status">Reading the turns kept…</p>}
            {snapshots.isError && <p role="alert">Could not read the turns kept: {messageOf(snapshots.error)}</p>}
            {snapshots.data && points.length === 0 && <p role="status">No turn is kept yet: Maiker keeps the files each time an agent's turn begins.</p>}
            {points.length > 0 && (
              <ul className="mx-recent-list" aria-label="Turns kept, newest first">
                {points.map((point) => (
                  <li key={point.commit}>
                    <button type="button" className={`mx-recent-row${picked?.commit === point.commit ? ' is-current' : ''}`} aria-pressed={picked?.commit === point.commit} onClick={() => { setPicked(point); setState({ kind: 'idle' }) }}>
                      <span className="mx-recent-text"><span className="mx-recent-title">{point.label}</span></span>
                      <span className="mx-recent-when">{clockOf(point.at)}</span>
                    </button>
                  </li>
                ))}
              </ul>
            )}
            {picked !== null && <FileList term={term} machine={machine} point={picked} />}
            {picked !== null && (
              <label className="mx-rewind-tell">
                <PickBox checked={tell} label="Tell the agent its files were rewound" onChange={() => { setTell(!tell) }} />
                <span>Tell the agent its files were rewound</span>
              </label>
            )}
            {state.kind === 'failed' && <p role="alert">{state.message}</p>}
          </ModalBody>
          <ModalFoot left={<Button type="button" variant="ghost" size="lg" onClick={onClose}>Cancel</Button>}>
            <Button type="button" variant="danger" size="lg" disabled={picked === null || state.kind === 'working'} onClick={() => { if (picked !== null) void rewind(picked) }}>
              {state.kind === 'working' ? 'Rewinding…' : picked?.undo === true ? 'Undo the rewind' : 'Rewind'}
            </Button>
          </ModalFoot>
        </div>
      </DialogContent>
    </Dialog>
  )
}
