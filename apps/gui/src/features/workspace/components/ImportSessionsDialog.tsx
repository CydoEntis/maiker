import { useRef, useState } from 'react'
import type { ImportableChat } from '@/api/daemon'
import { Button } from '@/components/ui/button'
import { Dialog, DialogContent } from '@/components/ui/dialog'
import { ModalBody, ModalFoot, ModalHead } from '@/components/ui/modal'
import { RestartServiceButton } from '@/features/updates/RestartServiceButton'
import { groupByFolder, importKey, maybeOpenElsewhere, savedName, tickedAtFirst, whenOf, type ImportRead } from '../model/importSessions'
import { ageOf } from '../model/newChatHost'
import { AppIcon } from './glyphs'
import { windowRoot } from './windowRoot'
import './resume.css'

const TITLE = 'Bring in sessions'

type Props = {
  read: ImportRead
  /** When the list was opened (unix seconds): ages and the open-elsewhere mark count from it. */
  now: number
  /** A start is under way, so bringing sessions in would be refused. */
  locked: boolean
  onImport: (sessions: readonly ImportableChat[]) => void
  onCancel: () => void
}

/**
 * The Claude and Codex conversations saved on this computer that Maiker does not run, from any tool or terminal (herdr,
 * tmux, a plain shell), by project, the recent ones ticked. Each ticked one opens as a terminal in its folder running its
 * agent's own resume. One written to a moment ago may still be open in the other tool, so it starts unticked and says to
 * close it there first: two copies would write to one file.
 */
export function ImportSessionsDialog(props: Props) {
  const dialog = useRef<HTMLDivElement>(null)
  return (
    <Dialog open onOpenChange={(open) => { if (!open) props.onCancel() }}>
      <DialogContent unstyled asChild container={windowRoot()} aria-describedby={undefined} onOpenAutoFocus={(event) => { event.preventDefault(); dialog.current?.focus() }}>
        <div
          ref={dialog}
          tabIndex={-1}
          aria-label={TITLE}
          className="mx-rename mx-modal mx-recent mx-import"
          onKeyDown={(event) => {
            // Radix closes on Escape; this keeps the key from reaching the app's own handlers.
            if (event.key === 'Escape') event.stopPropagation()
          }}
        >
          <ModalHead title={TITLE} onClose={props.onCancel} />
          {props.read.kind === 'listed' && props.read.list.length > 0
            ? <ImportList {...props} list={props.read.list} />
            : (
                <>
                  <ModalBody><p role="status">{statusWords(props.read)}{props.read.kind === 'older' && <> <RestartServiceButton /></>}</p></ModalBody>
                  <ModalFoot><Button type="button" variant="ghost" size="lg" onClick={props.onCancel}>Close</Button></ModalFoot>
                </>
              )}
        </div>
      </DialogContent>
    </Dialog>
  )
}

function statusWords(read: ImportRead): string {
  if (read.kind === 'loading') return 'Looking for sessions on this computer…'
  if (read.kind === 'failed') return 'Could not read the sessions on this computer.'
  if (read.kind === 'older') return 'The Maiker service needs a restart to look for sessions to bring in.'
  return 'No Claude or Codex session on this computer to bring in. Every one is already here.'
}

const sessionsWord = (count: number): string => `${String(count)} session${count === 1 ? '' : 's'}`

function ImportList({ list, now, locked, onImport, onCancel }: Props & { list: readonly ImportableChat[] }) {
  const [ticked, setTicked] = useState(() => tickedAtFirst(list, now))
  const toggle = (key: string) => {
    setTicked((current) => {
      const next = new Set(current)
      if (!next.delete(key)) next.add(key)
      return next
    })
  }
  const chosen = list.filter((chat) => ticked.has(importKey(chat)))
  return (
    <>
      <ModalBody>
        <p>Claude and Codex sessions on this computer that Maiker is not running, started in any tool or terminal. Each one you tick opens here as a terminal in its folder, picking up where it left off.</p>
        <div className="mx-import-groups">
          {groupByFolder(list).map((group) => (
            <section key={group.folder} className="mx-import-group" aria-label={group.name}>
              <h3 className="mx-import-folder" title={group.folder}>{group.name}</h3>
              <ul className="mx-import-list">
                {group.sessions.map((chat) => {
                  const key = importKey(chat)
                  const elsewhere = maybeOpenElsewhere(chat, now)
                  return (
                    <li key={key}>
                      <label className="mx-import-row" title={savedName(chat.saved)}>
                        <input type="checkbox" data-bare className="mx-resume-box" checked={ticked.has(key)} onChange={() => { toggle(key) }} />
                        <AppIcon process={chat.agent} size={14} />
                        <span className="mx-import-name">{savedName(chat.saved)}</span>
                        {elsewhere && <span className="mx-import-where">May be open elsewhere: close it there first</span>}
                        <span className="mx-import-when">{whenOf(chat.saved.last_active, now)} · {ageOf(chat.saved.last_active, now)}</span>
                      </label>
                    </li>
                  )
                })}
              </ul>
            </section>
          ))}
        </div>
      </ModalBody>
      <ModalFoot left={<Button type="button" variant="ghost" size="lg" onClick={onCancel}>Not now</Button>}>
        <Button type="button" variant="primary" size="lg" disabled={chosen.length === 0 || locked} onClick={() => { onImport(chosen) }}>
          {`Bring in ${sessionsWord(chosen.length)}`}
        </Button>
      </ModalFoot>
    </>
  )
}
