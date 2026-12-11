import { type CSSProperties, useRef, useState } from 'react'
import type { ImportableChat } from '@/api/daemon'
import { Dialog, DialogContent, DialogTitle } from '@/components/ui/dialog'
import { RestartServiceButton } from '@/features/updates/RestartServiceButton'
import { baseName, shortPath } from '../model/folderPick'
import { LOCAL_HEAD, machineTitle } from '../model/machines'
import { byWhen, hostOf, importKey, maybeOpenElsewhere, savedName, tickedAtFirst, type ImportRead } from '../model/importSessions'
import { ageOf } from '../model/newChatHost'
import { agentLabel } from '../model/session'
import { PickMachines, type PickGroup, type PickMachine, type PickRow } from './SessionPicker'
import { projectColor } from '../model/sidebar'
import { windowRoot } from './windowRoot'
import './resume.css'

const TITLE = 'Bring in sessions'
const LEAD = 'Claude and Codex sessions Maiker is not running yet, from any tool or terminal. Each one you pick opens here and carries on where it left off.'
/** How many placeholder projects stand in while the list is read: enough to fill the window. */
const PLACEHOLDERS = 5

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

/** What a row warns of: a running one moves here, and one written to a moment ago may be open where nothing could see it. */
function noteOf(chat: ImportableChat, now: number): string | undefined {
  if (chat.running != null) return `Running in ${hostOf(chat)}: it stops there and continues here`
  return maybeOpenElsewhere(chat, now) ? 'May be open elsewhere: close it there first' : undefined
}

/** This computer, then its projects, the one used last first; each keeps the newest-first order the service gave. A worktree is listed under its project, with its own name on the row. */
function grouped(list: readonly ImportableChat[], now: number, home: string): PickMachine[] {
  const groups = new Map<string, PickGroup & { rows: PickRow[] }>()
  for (const chat of list) {
    const project = chat.project ?? chat.folder
    const name = baseName(project)
    const group = groups.get(project) ?? { key: project, name, colour: projectColor(name), path: shortPath(project, home), rows: [] }
    const title = savedName(chat.saved)
    group.rows.push({
      key: importKey(chat),
      name: title,
      agent: agentLabel(chat.agent),
      agentKey: chat.agent.toLowerCase(),
      branch: chat.project == null ? null : baseName(chat.folder),
      age: ageOf(chat.saved.last_active, now),
      // The first thing typed, under a name its agent gave it; a session with no name is called by it already.
      lastPrompt: title === chat.saved.first_message ? '' : chat.saved.first_message,
      note: noteOf(chat, now),
    })
    groups.set(project, group)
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
 * Claude and Codex sessions on this computer that Maiker does not run, started in any tool or terminal (herdr, tmux, a
 * plain shell), drawn as Resume sessions is. First what is running elsewhere now, ticked: bringing one in stops it there
 * and resumes its conversation here. Then what was used in the last day, and behind Show older the rest, unticked.
 * Unlike Resume sessions it can be put off: Not now, Escape or a click outside closes it and starts nothing.
 */
export function ImportSessionsDialog({ read, now, home, locked, onImport, onCancel }: Props) {
  const go = useRef<HTMLButtonElement>(null)
  const list = read.kind === 'listed' ? read.list : []
  const [ticked, setTicked] = useState<ReadonlySet<string>>(() => tickedAtFirst(list))
  const [older, setOlder] = useState(false)
  // The list arrives after the window opens: its first picks are taken once, when it does.
  const [seeded, setSeeded] = useState(read.kind === 'listed')
  if (!seeded && read.kind === 'listed') {
    setSeeded(true)
    setTicked(tickedAtFirst(read.list))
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
  // The window is at its full size while the list is read, so nothing jumps when it arrives.
  const loading = read.kind === 'loading'
  const full = loading || list.length > 0
  const parts = byWhen(list, now)
  // A part's machine header sticks below those of the parts above it, so every machine stays in view as the list passes.
  const above = (title: 'recent' | 'older') => [parts.running, ...(title === 'older' ? [parts.recent] : [])].filter((chats) => chats.length > 0).length
  const part = (title: string, chats: readonly ImportableChat[], stack: number) => chats.length > 0 && (
    <div className="mx-pick-part" style={{ '--stack': stack } as CSSProperties}>
      <h3 className="mx-resume-part">{title}</h3>
      <PickMachines machines={grouped(chats, now, home)} ticked={(key) => ticked.has(key)} set={set} />
    </div>
  )
  return (
    <Dialog open onOpenChange={(open) => { if (!open) onCancel() }}>
      <DialogContent unstyled asChild overlayClassName="mx-resume-scrim" container={windowRoot()} aria-describedby={undefined} onOpenAutoFocus={(event) => { event.preventDefault(); go.current?.focus() }}>
        <div
          className={`mx-resume${full ? ' is-full' : ''}`}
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
                <button type="button" className="mx-resume-link" onClick={() => { set(list.map(importKey), chosen.length < list.length) }}>{chosen.length < list.length ? 'Select all' : 'Select none'}</button>
              </>
            )}
          </header>
          {full
            ? (
                <>
                  <p className="mx-resume-lead">{LEAD}</p>
                  <div className="mx-pick-parts">
                    {loading
                      ? (
                          <>
                            <p className="sr-only" role="status">{statusWords(read)}</p>
                            {Array.from({ length: PLACEHOLDERS }, (_, index) => (
                              <div key={index} className="mx-resume-wait" aria-hidden="true"><span /><span /><span /></div>
                            ))}
                          </>
                        )
                      : (
                          <>
                            {part('Running now', parts.running, 0)}
                            {part('Last 24 hours', parts.recent, above('recent'))}
                            {parts.older.length > 0 && !older && <button type="button" className="mx-resume-more" onClick={() => { setOlder(true) }}>{`Show older (${String(parts.older.length)})`}</button>}
                            {older && part('Older', parts.older, above('older'))}
                          </>
                        )}
                  </div>
                </>
              )
            : <p className="mx-resume-lead" role="status">{statusWords(read)}{read.kind === 'older' && <> <RestartServiceButton /></>}</p>}
          <footer className="mx-resume-foot">
            <span className="mx-resume-always" />
            <button type="button" className="mx-resume-later" onClick={onCancel}>{full ? 'Not now' : 'Close'}</button>
            {full && (
              <button ref={go} type="button" className="mx-resume-go" disabled={chosen.length === 0 || locked} onClick={() => { onImport(chosen) }}>
                {loading ? 'Bring in sessions' : `Bring in ${sessionsWord(chosen.length)}`}
                <kbd className="mx-resume-key" aria-hidden="true">Enter</kbd>
              </button>
            )}
          </footer>
        </div>
      </DialogContent>
    </Dialog>
  )
}
