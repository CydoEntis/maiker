import { useRef, useState } from 'react'
import { Dialog, DialogContent, DialogTitle } from '@/components/ui/dialog'
import { Switch } from '@/components/ui/switch'
import { shortPath } from '../model/folderPick'
import { LOCAL_HEAD, machineTitle, type MachineHead } from '../model/machines'
import { ageOf } from '../model/newChatHost'
import { agentLabel, type SessionView } from '../model/session'
import { projectColor, projectOf, rowTitle } from '../model/sidebar'
import { PickMachines, type PickGroup, type PickMachine, type PickRow } from './SessionPicker'
import { windowRoot } from './windowRoot'
import './resume.css'

type Props = {
  /** The paused sessions: agents a restart stopped, on every machine. Never empty. */
  sessions: readonly SessionView[]
  /** This computer's home folder, so paths under it are written short; empty until known. */
  home: string
  /** Every machine's header, for its name, its dot and, while it is down, Reconnect. */
  machines: readonly MachineHead[]
  /** Resume the picked ones and close the rest. `always` is not to be asked again. */
  onResume: (picked: readonly SessionView[], always: boolean) => void
  /** Start fresh: none is resumed, every one closes. */
  onCloseAll: () => void
  /** Dials a machine that is down again. */
  onReconnect: (name: string) => void
}

const MS_PER_SECOND = 1000

/** How long a session has been as it is, in the sidebar's words; empty when not known. */
const ageWords = (session: SessionView, now: number): string => (session.statusSince === null ? '' : ageOf(Math.floor(session.statusSince / MS_PER_SECOND), now))

/** The header of a machine the window has none for (one whose sessions came before its state). */
const headFor = (session: SessionView): MachineHead => ({ ...LOCAL_HEAD, key: `machine-${String(session.machine)}`, machine: session.machine, name: session.machineName, label: session.machineName ?? LOCAL_HEAD.label })

type Building = { head: MachineHead; groups: Map<string, PickGroup & { rows: PickRow[] }> }

/** By machine, then by project, each in the order first met; the same name on two machines is two projects. */
function grouped(sessions: readonly SessionView[], machines: readonly MachineHead[], home: string, now: number): PickMachine[] {
  const byMachine = new Map<number, Building>()
  for (const session of sessions) {
    const head = machines.find((candidate) => candidate.machine === session.machine) ?? (session.machine === LOCAL_HEAD.machine ? LOCAL_HEAD : headFor(session))
    const machine: Building = byMachine.get(session.machine) ?? { head, groups: new Map() }
    const name = projectOf(session)
    const root = session.repoRoot ?? session.cwd
    const key = `${String(session.machine)}:${root}`
    const group = machine.groups.get(key) ?? { key, name, colour: projectColor(name), path: session.machineName === null ? shortPath(root, home) : root, rows: [] }
    group.rows.push({ key: session.id, name: rowTitle(session), agent: session.interrupted === null ? 'Terminal' : agentLabel(session.interrupted.agent), agentKey: session.interrupted?.agent.toLowerCase() ?? null, branch: session.branch, age: ageWords(session, now), lastPrompt: session.lastPrompt })
    machine.groups.set(key, group)
    byMachine.set(session.machine, machine)
  }
  return [...byMachine.values()].map(({ head, groups }) => ({ key: head.key, name: machineTitle(head), head, groups: [...groups.values()] }))
}

/** What the header says is picked; once some are left out, that those close. */
const selectedLine = (picked: number, total: number): string =>
  picked === total ? `${String(picked)} of ${String(total)} selected` : `${String(picked)} of ${String(total)} selected, ${String(total - picked)} will close`

/**
 * The one window after Maiker closed with agents running, whatever closed it: every paused session by machine and
 * project, all picked. A session that joins while it is up (another machine coming back) joins picked. It is answered,
 * never left half-way: Enter resumes the picked ones, Escape is Start fresh, and it has no cross.
 */
export function ResumeDialog({ sessions, home, machines, onResume, onCloseAll, onReconnect }: Props) {
  const [left, setLeft] = useState<ReadonlySet<string>>(new Set())
  const [always, setAlways] = useState(false)
  const [now] = useState(() => Math.floor(Date.now() / MS_PER_SECOND))
  const go = useRef<HTMLButtonElement>(null)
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
  const resume = () => { if (picked.length > 0) onResume(picked, always) }
  return (
    <Dialog open>
      <DialogContent unstyled asChild overlayClassName="mx-resume-scrim" container={windowRoot()} aria-describedby={undefined} onOpenAutoFocus={(event) => { event.preventDefault(); go.current?.focus() }} onEscapeKeyDown={(event) => { event.preventDefault(); onCloseAll() }} onPointerDownOutside={(event) => { event.preventDefault() }} onInteractOutside={(event) => { event.preventDefault() }}>
        <div
          className="mx-resume"
          onKeyDown={(event) => {
            // Escape is Start fresh (above); this keeps the key from reaching the app's own handlers.
            if (event.key === 'Escape') event.stopPropagation()
            // Enter resumes from anywhere but a control that takes it itself.
            if (event.key === 'Enter' && !(event.target instanceof HTMLButtonElement || event.target instanceof HTMLInputElement)) {
              event.preventDefault()
              resume()
            }
          }}
        >
          <header className="mx-resume-head">
            <DialogTitle className="mx-resume-title">Resume sessions</DialogTitle>
            <span className="mx-resume-selected" role="status">{selectedLine(picked.length, sessions.length)}</span>
            <button type="button" className="mx-resume-link" onClick={() => { set(sessions.map((session) => session.id), !all) }}>{all ? 'Select none' : 'Select all'}</button>
          </header>
          <PickMachines machines={grouped(sessions, machines, home, now)} ticked={(key) => !left.has(key)} set={set} onReconnect={onReconnect} />
          <footer className="mx-resume-foot">
            <label className="mx-resume-always">
              <Switch checked={always} onCheckedChange={setAlways} aria-label="Always resume after a restart" />
              Always resume after a restart
            </label>
            <button type="button" className="mx-resume-later" onClick={onCloseAll}>Start fresh</button>
            <button ref={go} type="button" className="mx-resume-go" disabled={picked.length === 0} onClick={resume}>
              {picked.length === 0 ? 'Resume' : `Resume ${String(picked.length)}`}
              <kbd className="mx-resume-key" aria-hidden="true">Enter</kbd>
            </button>
          </footer>
        </div>
      </DialogContent>
    </Dialog>
  )
}
