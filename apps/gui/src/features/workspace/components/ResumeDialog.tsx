import { useEffect, useRef, useState } from 'react'
import { Dialog, DialogContent, DialogTitle } from '@/components/ui/dialog'
import { agentLabel, type SessionView } from '../model/session'
import { projectColor, projectOf, rowTitle, worktreeName } from '../model/sidebar'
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

type Group = { key: string; name: string; path: string; rows: SessionView[] }

const shortPath = (path: string, home: string): string => (home !== '' && (path === home || path.startsWith(`${home}/`)) ? `~${path.slice(home.length)}` : path)

/** By project, in the order first met; the same name on two machines is two projects. */
function grouped(sessions: readonly SessionView[], home: string): Group[] {
  const groups = new Map<string, Group>()
  for (const session of sessions) {
    const name = projectOf(session)
    const root = session.repoRoot ?? session.cwd
    const key = `${String(session.machine)}:${root}`
    const group = groups.get(key) ?? { key, name, path: session.machineName === null ? shortPath(root, home) : `${session.machineName}: ${root}`, rows: [] }
    group.rows.push(session)
    groups.set(key, group)
  }
  return [...groups.values()]
}

/** What the footer says is picked; once some are left out, that those close. */
const selectedLine = (picked: number, total: number): string =>
  picked === total ? `${String(picked)} of ${String(total)} selected` : `${String(picked)} of ${String(total)} selected, ${String(total - picked)} will close`

/** A checkbox that can also show a part of its rows picked. */
function Box({ checked, partial = false, label, onChange }: { checked: boolean; partial?: boolean; label?: string; onChange: () => void }) {
  const box = useRef<HTMLInputElement>(null)
  // The dash has no attribute: only the element's own property draws it and says "mixed".
  useEffect(() => { if (box.current) box.current.indeterminate = partial })
  return <input ref={box} type="checkbox" data-bare className="mx-resume-box" checked={checked} aria-label={label} onChange={onChange} />
}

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
  const set = (rows: readonly SessionView[], on: boolean) => {
    setLeft((current) => {
      const next = new Set(current)
      for (const row of rows) {
        if (on) next.delete(row.id)
        else next.add(row.id)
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
          </header>
          <div className="mx-resume-body">
            {groups.map((group) => {
              const count = group.rows.filter((row) => !left.has(row.id)).length
              const whole = count === group.rows.length
              return (
                <section key={group.key} aria-label={group.name}>
                  <div className="mx-resume-band">
                    <Box checked={whole} partial={count > 0 && !whole} label={`All in ${group.name}`} onChange={() => { set(group.rows, !whole) }} />
                    <span className="mx-resume-swatch" style={{ background: projectColor(group.name) }} aria-hidden="true" />
                    <span className="mx-resume-project">{group.name}</span>
                    <span className="mx-resume-path">{group.path}</span>
                    <span className="mx-resume-count">{`${String(count)} of ${String(group.rows.length)}`}</span>
                  </div>
                  <ul>
                    {group.rows.map((row) => (
                      <li key={row.id}>
                        <label className="mx-resume-row" data-off={left.has(row.id)}>
                          <Box checked={!left.has(row.id)} onChange={() => { set([row], left.has(row.id)) }} />
                          <span className="mx-resume-name">{rowTitle(row)}</span>
                          <span className="mx-resume-agent">{row.interrupted === null ? 'Terminal' : agentLabel(row.interrupted.agent)}</span>
                          <span className="mx-resume-tree">{worktreeName(row) ?? ''}</span>
                        </label>
                      </li>
                    ))}
                  </ul>
                </section>
              )
            })}
          </div>
          <footer className="mx-resume-foot">
            <label className="mx-resume-always">
              <input type="checkbox" data-bare className="mx-resume-box" checked={always} onChange={() => { setAlways(!always) }} />
              Always resume after a restart
            </label>
            <span className="mx-resume-selected" role="status">{selectedLine(picked.length, sessions.length)}</span>
            <button type="button" className="mx-resume-link" onClick={() => { set(sessions, !all) }}>{all ? 'Select none' : 'Select all'}</button>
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
