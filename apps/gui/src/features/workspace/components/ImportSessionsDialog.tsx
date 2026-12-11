import { useRef, useState } from 'react'
import type { ImportableChat } from '@/api/daemon'
import { Dialog, DialogContent, DialogTitle } from '@/components/ui/dialog'
import { RestartServiceButton } from '@/features/updates/RestartServiceButton'
import { baseName, shortPath } from '../model/folderPick'
import { importKey, maybeOpenElsewhere, savedName, tickedAtFirst, type ImportRead } from '../model/importSessions'
import { ageOf } from '../model/newChatHost'
import { agentLabel } from '../model/session'
import { PickGroups, type PickGroup, type PickRow } from './SessionPicker'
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

/** By folder, the folder used last first; each keeps the newest-first order the service gave. */
function grouped(list: readonly ImportableChat[], now: number, home: string): PickGroup[] {
  const groups = new Map<string, { key: string; name: string; path: string; rows: PickRow[] }>()
  for (const chat of list) {
    const group = groups.get(chat.folder) ?? { key: chat.folder, name: baseName(chat.folder), path: shortPath(chat.folder, home), rows: [] }
    group.rows.push({
      key: importKey(chat),
      name: savedName(chat.saved),
      agent: agentLabel(chat.agent),
      detail: ageOf(chat.saved.last_active, now),
      note: maybeOpenElsewhere(chat, now) ? 'May be open elsewhere: close it there first' : undefined,
    })
    groups.set(chat.folder, group)
  }
  return [...groups.values()]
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
                  <PickGroups groups={grouped(list, now, home)} ticked={(key) => ticked.has(key)} set={set} />
                </>
              )
            : <p className="mx-resume-lead" role="status">{statusWords(read)}{read.kind === 'older' && <> <RestartServiceButton /></>}</p>}
          <footer className="mx-resume-foot">
            <span className="mx-resume-spacer" />
            <button type="button" className="mx-resume-later" onClick={onCancel}>{list.length > 0 ? 'Not now' : 'Close'}</button>
            {list.length > 0 && (
              <button ref={go} type="button" className="mx-resume-go" disabled={chosen.length === 0 || locked} onClick={() => { onImport(chosen) }}>
                {`Bring in ${sessionsWord(chosen.length)}`}
              </button>
            )}
          </footer>
        </div>
      </DialogContent>
    </Dialog>
  )
}
