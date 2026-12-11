import { useRef, useState } from 'react'
import { Dialog, DialogContent, DialogTitle } from '@/components/ui/dialog'
import { shortPath } from '../model/folderPick'
import { agentLabel, type SessionView } from '../model/session'
import { projectOf, rowTitle, worktreeName } from '../model/sidebar'
import { PickBox, PickGroups, type PickGroup, type PickRow } from './SessionPicker'
import { windowRoot } from './windowRoot'
import './resume.css'

type Props = {
  /** The paused sessions: agents a restart stopped, on every machine. Never empty. */
  sessions: readonly SessionView[]
  /** This computer's home folder, so paths under it are written short; empty until known. */
  home: string
  /** Resume the picked ones and close the rest. `always` is not to be asked again. */
  onResume: (picked: readonly SessionView[], always: boolean) => void
  /** Close all: none is resumed, every one closes. */
  onCloseAll: () => void
}

/** By project, in the order first met; the same name on two machines is two projects. */
function grouped(sessions: readonly SessionView[], home: string): PickGroup[] {
  const groups = new Map<string, { key: string; name: string; path: string; rows: PickRow[] }>()
  for (const session of sessions) {
    const name = projectOf(session)
    const root = session.repoRoot ?? session.cwd
    const key = `${String(session.machine)}:${root}`
    const group = groups.get(key) ?? { key, name, path: session.machineName === null ? shortPath(root, home) : `${session.machineName}: ${root}`, rows: [] }
    group.rows.push({ key: session.id, name: rowTitle(session), agent: session.interrupted === null ? 'Terminal' : agentLabel(session.interrupted.agent), detail: worktreeName(session) ?? '' })
    groups.set(key, group)
  }
  return [...groups.values()]
}

/** What the header says is picked; once some are left out, that those close. */
const selectedLine = (picked: number, total: number): string =>
  picked === total ? `${String(picked)} of ${String(total)} selected` : `${String(picked)} of ${String(total)} selected, ${String(total - picked)} will close`

/**
 * The one window after Maiker closed with agents running, whatever closed it: every paused session by project, all
 * picked. A session that joins while it is up (another machine coming back) joins picked.
 */
export function ResumeDialog({ sessions, home, onResume, onCloseAll }: Props) {
  const [left, setLeft] = useState<ReadonlySet<string>>(new Set())
  const [always, setAlways] = useState(false)
  const go = useRef<HTMLButtonElement>(null)
  const groups = grouped(sessions, home)
  const picked = sessions.filter((session) => !left.has(session.id))
  const set = (keys: readonly string[], on: boolean) => {
    setLeft((current) => {
      const next = new Set(current)
      for (const key of keys) {
        if (on) next.delete(key)
        else next.add(key)
      }
      return next
    })
  }
  const all = picked.length === sessions.length
  return (
    // It has no cross and Escape or a click outside does nothing: a session is resumed or closed here, never left
    // half-way, so the window waits for one of its two answers.
    <Dialog open>
      <DialogContent unstyled asChild overlayClassName="mx-resume-scrim" container={windowRoot()} aria-describedby={undefined} onOpenAutoFocus={(event) => { event.preventDefault(); go.current?.focus() }} onEscapeKeyDown={(event) => { event.preventDefault() }} onPointerDownOutside={(event) => { event.preventDefault() }} onInteractOutside={(event) => { event.preventDefault() }}>
        <div
          className="mx-resume"
          onKeyDown={(event) => {
            // Escape does nothing here; this keeps the key from reaching the app's own handlers.
            if (event.key === 'Escape') event.stopPropagation()
          }}
        >
          <header className="mx-resume-head">
            <DialogTitle className="mx-resume-title">Resume sessions</DialogTitle>
            <span className="mx-resume-selected" role="status">{selectedLine(picked.length, sessions.length)}</span>
            <button type="button" className="mx-resume-link" onClick={() => { set(sessions.map((session) => session.id), !all) }}>{all ? 'Select none' : 'Select all'}</button>
          </header>
          <PickGroups groups={groups} ticked={(key) => !left.has(key)} set={set} />
          <footer className="mx-resume-foot">
            <label className="mx-resume-always">
              <PickBox checked={always} onChange={() => { setAlways(!always) }} />
              Always resume after a restart
            </label>
            <button type="button" className="mx-resume-later" onClick={onCloseAll}>Close all</button>
            <button ref={go} type="button" className="mx-resume-go" disabled={picked.length === 0} onClick={() => { onResume(picked, always) }}>
              {picked.length === 0 ? 'Resume' : `Resume ${String(picked.length)}`}
            </button>
          </footer>
        </div>
      </DialogContent>
    </Dialog>
  )
}
