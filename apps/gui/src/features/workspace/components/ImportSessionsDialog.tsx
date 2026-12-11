import { useRef, useState } from 'react'
import type { ImportableChat } from '@/api/daemon'
import { Dialog, DialogContent, DialogTitle } from '@/components/ui/dialog'
import { RestartServiceButton } from '@/features/updates/RestartServiceButton'
import { baseName, shortPath } from '../model/folderPick'
import { LOCAL_HEAD, machineTitle } from '../model/machines'
import { importKey, maybeOpenElsewhere, savedName, tickedAtFirst, type ImportRead } from '../model/importSessions'
import { ageOf } from '../model/newChatHost'
import { agentLabel } from '../model/session'
import { PickMachines, type PickGroup, type PickMachine, type PickRow } from './SessionPicker'
import { projectColor } from '../model/sidebar'
import { windowRoot } from './windowRoot'
import './resume.css'

const TITLE = 'Bring in sessions'

type Props = {
  read: ImportRead
  /** When the list was opened (unix seconds): ages and the open-elsewhere mark count from it. */
  now: number
  /** This computer's home folder, so paths under it are written short; empty until known. */
  home: string
  /** A start is under way, so bringing sessions in would be refused. */
  locked: boolean
  onImport: (sessions: readonly ImportableChat[]) => void
  onCancel: () => void
}

const sessionsWord = (count: number): string => `${String(count)} session${count === 1 ? '' : 's'}`

/** This computer, then its folders, the folder used last first; each keeps the newest-first order the service gave. */
function grouped(list: readonly ImportableChat[], now: number, home: string): PickMachine[] {
  const groups = new Map<string, PickGroup & { rows: PickRow[] }>()
  for (const chat of list) {
    const name = baseName(chat.folder)
    const group = groups.get(chat.folder) ?? { key: chat.folder, name, colour: projectColor(name), path: shortPath(chat.folder, home), rows: [] }
    const title = savedName(chat.saved)
    group.rows.push({
      key: importKey(chat),
      name: title,
      agent: agentLabel(chat.agent),
      branch: null,
      age: ageOf(chat.saved.last_active, now),
      // The first thing typed, under a name its agent gave it; a session with no name is called by it already.
      lastPrompt: title === chat.saved.first_message ? '' : chat.saved.first_message,
      note: maybeOpenElsewhere(chat, now) ? 'May be open elsewhere: close it there first' : undefined,
    })
    groups.set(chat.folder, group)
  }
  return [{ key: LOCAL_HEAD.key, name: machineTitle(LOCAL_HEAD), head: LOCAL_HEAD, groups: [...groups.values()] }]
}

function statusWords(read: ImportRead): string {
  if (read.kind === 'loading') return 'Looking for sessions on this computer…'
  if (read.kind === 'failed') return 'Could not read the sessions on this computer.'
  if (read.kind === 'older') return 'The Maiker service needs a restart to look for sessions to bring in.'
  return 'No Claude or Codex session on this computer to bring in. Every one is already here.'
}

/**
 * The Claude and Codex conversations saved on this computer that Maiker does not run, from any tool or terminal (herdr,
 * tmux, a plain shell), drawn as Resume sessions is: by project, the recent ones ticked. Each ticked one opens as a
 * terminal in its folder running its agent's own resume. One written to a moment ago may still be open in the other tool,
 * so it starts unticked and says to close it there first: two copies would write to one file. Unlike Resume sessions it
 * can be put off: Not now, Escape or a click outside closes it and starts nothing.
 */
export function ImportSessionsDialog({ read, now, home, locked, onImport, onCancel }: Props) {
  const go = useRef<HTMLButtonElement>(null)
  const list = read.kind === 'listed' ? read.list : []
  const [ticked, setTicked] = useState<ReadonlySet<string>>(() => tickedAtFirst(list, now))
  // The list arrives after the window opens: its first picks are taken once, when it does.
  const [seeded, setSeeded] = useState(read.kind === 'listed')
  if (!seeded && read.kind === 'listed') {
    setSeeded(true)
    setTicked(tickedAtFirst(read.list, now))
  }
  const set = (keys: readonly string[], on: boolean) => {
    setTicked((current) => {
      const next = new Set(current)
      for (const key of keys) {
        if (on) next.add(key)
        else next.delete(key)
      }
      return next
    })
  }
  const chosen = list.filter((chat) => ticked.has(importKey(chat)))
  const all = list.length > 0 && chosen.length === list.length
  return (
    <Dialog open onOpenChange={(open) => { if (!open) onCancel() }}>
      <DialogContent unstyled asChild overlayClassName="mx-resume-scrim" container={windowRoot()} aria-describedby={undefined} onOpenAutoFocus={(event) => { event.preventDefault(); go.current?.focus() }}>
        <div
          className="mx-resume"
          onKeyDown={(event) => {
            // Radix closes on Escape; this keeps the key from reaching the app's own handlers.
            if (event.key === 'Escape') event.stopPropagation()
            // Enter brings the picked ones in from anywhere but a control that takes it itself.
            if (event.key === 'Enter' && chosen.length > 0 && !locked && !(event.target instanceof HTMLButtonElement || event.target instanceof HTMLInputElement)) {
              event.preventDefault()
              onImport(chosen)
            }
          }}
        >
          <header className="mx-resume-head">
            <DialogTitle className="mx-resume-title">{TITLE}</DialogTitle>
            {list.length > 0 && (
              <>
                <span className="mx-resume-selected" role="status">{`${String(chosen.length)} of ${String(list.length)} selected`}</span>
                <button type="button" className="mx-resume-link" onClick={() => { set(list.map(importKey), !all) }}>{all ? 'Select none' : 'Select all'}</button>
              </>
            )}
          </header>
          {list.length > 0
            ? (
                <>
                  <p className="mx-resume-lead">Claude and Codex sessions on this computer that Maiker is not running, started in any tool or terminal. Each one you tick opens here as a terminal in its folder, picking up where it left off.</p>
                  <PickMachines machines={grouped(list, now, home)} ticked={(key) => ticked.has(key)} set={set} />
                </>
              )
            : <p className="mx-resume-lead" role="status">{statusWords(read)}{read.kind === 'older' && <> <RestartServiceButton /></>}</p>}
          <footer className="mx-resume-foot">
            <span className="mx-resume-always" />
            <button type="button" className="mx-resume-later" onClick={onCancel}>{list.length > 0 ? 'Not now' : 'Close'}</button>
            {list.length > 0 && (
              <button ref={go} type="button" className="mx-resume-go" disabled={chosen.length === 0 || locked} onClick={() => { onImport(chosen) }}>
                {`Bring in ${sessionsWord(chosen.length)}`}
                <kbd className="mx-resume-key" aria-hidden="true">Enter</kbd>
              </button>
            )}
          </footer>
        </div>
      </DialogContent>
    </Dialog>
  )
}
