import { GitBranch } from 'lucide-react'
import { useEffect, useRef, useState, type KeyboardEvent, type MouseEvent } from 'react'
import { useShortcutText } from '@/features/shortcuts/platform'
import { SESSION_ROW_ATTRIBUTE, sidebarRowOrder } from '../keyTargets'
import { StatusIcon } from '@/components/ui/status-icon'
import { diffSpoken, diffText, helpersSpoken, WAITING_FOR_SLOT, type HelperCount, type HelperDiff } from '../model/helpers'
import { limitedWord, MAX_SESSION_NAME_LENGTH, STATUS_WORD, type SessionView } from '../model/session'
import { isFreshSession, rowTitle, sectionOf, worktreeName } from '../model/sidebar'
import { DIGIT_RANGE } from '../model/shortcuts'
import { useNow } from '@/lib/clock'
import { formatAgo, formatAge } from '../model/tracking'
import { beginPointerDrag } from './dragSession'
import { InlineName } from './InlineName'
import { isMenuKey } from './menuPoint'
import { PauseMark } from './PauseMark'

/** The status mark at a row's right edge. */
const MARK_PX = 14
/** How many rows have a number key. */
const NUMBERED_ROWS = 9

/**
 * How long the session has been as it is now (`4m`, `2h`), quiet beside its mark: the time it has worked, waited or sat
 * done. Its own component, so the clock redraws this word and not the row. Nothing when the daemon did not say.
 */
function SessionAge({ since, status }: { since: number; status: SessionView['status'] }) {
  const elapsed = Math.max(0, useNow() - since)
  return <span className="mx-sb-row-age" aria-hidden="true" title={`${STATUS_WORD[status]} for ${formatAge(elapsed)}`}>{formatAgo(elapsed)}</span>
}

type Props = {
  session: SessionView
  selected: boolean
  /** The name of the session whose agent started this one, while that session is listed. */
  starter?: string | null
  /** The helpers this session's agent started, when it has any listed. */
  helpers?: HelperCount | null
  /** What a finished helper changed, written before its mark. */
  diff?: HelperDiff | null
  /** The name is being typed in the row. */
  renaming: boolean
  onShow: () => void
  onRename: () => void
  /** The name typed, already known to be a new one. */
  onRenameSave: (name: string) => void
  onRenameEnd: () => void
  onContextMenu: (event: MouseEvent) => void
  /** The context-menu key, or Shift+F10, on the row. */
  onMenuKey: (event: KeyboardEvent<HTMLElement>) => void
}

/**
 * What a screen reader hears after the name: what runs in it (the row shows no agent mark, so this is the only place a
 * row says it), whose helper it is, its own helpers, what a finished helper changed, and its status in a word.
 */
function spokenState(session: SessionView, starter: string | null, helpers: HelperCount | null, diff: HelperDiff | null): string {
  const status = session.status === 'limited' ? limitedWord(session.resumeAt, Date.now()) : STATUS_WORD[session.status]
  return [session.interrupted ? 'paused' : null, session.process, starter === null ? null : `helper of ${starter}`, helpers === null ? null : helpersSpoken(helpers), diff === null ? null : diffSpoken(diff), status, session.waitingForSlot ? WAITING_FOR_SLOT.toLowerCase() : null].filter((part) => part !== null).join(', ')
}

/**
 * One session in the sidebar: its name at the left and its status mark at the right, and nothing else but a finished
 * helper's line counts before its mark (a long name is cut short first). An idle session has no mark and is dimmed; where it runs, what it is doing and for how long are the hover card's. While it is renamed
 * the name is a field in the same place: Enter or leaving it saves, Escape cancels, and an empty or unchanged name
 * changes nothing.
 */
export function SessionRow({ session, selected, starter = null, helpers = null, diff = null, renaming, onShow, onRename, onRenameSave, onRenameEnd, onContextMenu, onMenuKey }: Props) {
  const title = rowTitle(session)
  const mark = sectionOf(session)
  const fresh = isFreshSession(session)
  const className = `mx-sb-row is-${mark}${selected ? ' is-selected' : ''}${fresh ? ' is-fresh' : ''}`
  const row = useRef<HTMLButtonElement>(null)
  const wasRenaming = useRef(false)
  // Which number key goes to this row, read when the pointer reaches it: rows move.
  const [slot, setSlot] = useState<number | null>(null)
  const numberKeys = useShortcutText()('go-to-session')
  // The field took the keyboard from the row; when Enter or Escape ends it, the row has it back. A click elsewhere
  // already put focus where it was meant to go.
  useEffect(() => {
    if (wasRenaming.current && !renaming && document.activeElement === document.body) row.current?.focus()
    wasRenaming.current = renaming
  }, [renaming])
  if (renaming) {
    // A session nothing was sent to has no name yet: its field starts empty over "New session".
    const shown = fresh ? '' : title
    return (
      <div className={`${className} is-renaming`} {...{ [SESSION_ROW_ATTRIBUTE]: session.id }}>
        <InlineName
          value={shown}
          placeholder={title}
          label="Session name"
          maxLength={MAX_SESSION_NAME_LENGTH}
          onCommit={(name) => {
            if (name !== '' && name !== shown) onRenameSave(name)
            onRenameEnd()
          }}
          onCancel={onRenameEnd}
        />
        <StatusIcon status={session.status} size={MARK_PX} className="mx-sb-row-mark" />
      </div>
    )
  }
  return (
    <button
      ref={row}
      type="button"
      className={className}
      {...{ [SESSION_ROW_ATTRIBUTE]: session.id }}
      onPointerDown={(event) => { beginPointerDrag(event, { kind: 'session', id: session.id, label: title }) }}
      aria-label={`${title}, ${spokenState(session, starter, helpers, diff)}`}
      aria-current={selected ? 'page' : undefined}
      onClick={onShow}
      onPointerEnter={(event) => {
        const at = sidebarRowOrder(event.currentTarget.closest<HTMLElement>('.mx-app'))?.indexOf(session.id) ?? -1
        setSlot(at >= 0 && at < NUMBERED_ROWS ? at + 1 : null)
      }}
      onPointerLeave={() => { setSlot(null) }}
      onKeyDown={(event) => {
        if (event.key === 'F2') {
          event.preventDefault()
          onRename()
        } else if (isMenuKey(event)) onMenuKey(event)
      }}
      onContextMenu={onContextMenu}
    >
      {/* A session in a worktree of its own is marked before its name; one in the project's own checkout has no mark. */}
      {session.worktree && <span className="mx-sb-row-tree" title={`worktree: ${worktreeName(session) ?? ''}`}><GitBranch aria-hidden="true" /></span>}
      <span className="mx-sb-row-name">{title}</span>
      {diff !== null && <span className="mx-sb-row-diff">{diffText(diff)}</span>}
      {session.interrupted
        ? <span className="mx-sb-row-paused" title="Paused"><PauseMark /></span>
        : (
          <>
            {slot !== null && numberKeys !== ''
              ? <span className="mx-sb-row-key" aria-hidden="true">{numberKeys.replace(DIGIT_RANGE, String(slot))}</span>
              : session.statusSince !== null && <SessionAge since={session.statusSince} status={session.status} />}
            <StatusIcon status={session.status} size={MARK_PX} className="mx-sb-row-mark" />
          </>
        )}
    </button>
  )
}
