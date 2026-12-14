import { GitBranch } from 'lucide-react'
import { useContext, useState, type KeyboardEvent, type MouseEvent } from 'react'
import { useShortcutText } from '@/features/shortcuts/platform'
import { SESSION_ROW_ATTRIBUTE, sidebarRowOrder } from '../keyTargets'
import { StatusIcon } from '@/components/ui/status-icon'
import { diffSpoken, diffText, helpersSpoken, WAITING_FOR_SLOT, WAITING_ON_BACKGROUND, type HelperCount, type HelperDiff } from '../model/helpers'
import { limitedWord, STATUS_WORD, type SessionView } from '../model/session'
import { detailLine, isFreshSession, isWaitingOnBackground, placeLine, rowTitle, sectionOf, worktreeName } from '../model/sidebar'
import { DIGIT_RANGE } from '../model/shortcuts'
import { useNow } from '@/lib/clock'
import { formatAgo, formatAge } from '../model/tracking'
import { beginPointerDrag } from './dragSession'
import { isMenuKey } from './menuPoint'
import { PauseMark } from './PauseMark'
import { SessionCardsContext } from './sessionCardsContext'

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
  /** Set where the list has no project headings to say which project a session is in: the row then says it itself, on a second line. */
  where?: string | undefined
  onShow: () => void
  onRename: () => void
  onContextMenu: (event: MouseEvent) => void
  /** The context-menu key, or Shift+F10, on the row. */
  onMenuKey: (event: KeyboardEvent<HTMLElement>) => void
}

/**
 * What a screen reader hears after the name: what runs in it (the row shows no agent mark, so this is the only place a
 * row says it), whose helper it is, its own helpers, what a finished helper changed, and its status in a word.
 */
function spokenState(session: SessionView, starter: string | null, helpers: HelperCount | null, diff: HelperDiff | null): string {
  const status = isWaitingOnBackground(session) ? WAITING_ON_BACKGROUND.toLowerCase() : session.status === 'limited' ? limitedWord(session.resumeAt, Date.now()) : STATUS_WORD[session.status]
  return [session.interrupted ? 'paused' : null, session.process, starter === null ? null : `helper of ${starter}`, helpers === null ? null : helpersSpoken(helpers), diff === null ? null : diffSpoken(diff), status, session.waitingForSlot ? WAITING_FOR_SLOT.toLowerCase() : null].filter((part) => part !== null).join(', ')
}

/**
 * One session in the sidebar: its name at the left and its status mark at the right, and nothing else but a finished
 * helper's line counts before its mark (a long name is cut short first). An idle session is dimmed and has an empty ring, and one paused on background work has a half-lit one; where it runs, what it is doing and for how long are the hover card's.
 */
export function SessionRow({ session, selected, starter = null, helpers = null, diff = null, where, onShow, onRename, onContextMenu, onMenuKey }: Props) {
  const title = rowTitle(session)
  // The priority list has no project headings, so its rows always say where they work; the project comes first, as it is what tells them apart.
  const inList = where !== undefined
  const chosenDetailed = useContext(SessionCardsContext) === 'detailed'
  const detailed = inList || chosenDetailed
  const mark = sectionOf(session)
  const fresh = isFreshSession(session)
  const className = `mx-sb-row is-${mark}${selected ? ' is-selected' : ''}${fresh ? ' is-fresh' : ''}${detailed ? ' is-detailed' : ''}`
  // Which number key goes to this row, read when the pointer reaches it: rows move.
  const [slot, setSlot] = useState<number | null>(null)
  const numberKeys = useShortcutText()('go-to-session')
  return (
    <button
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
      {detailed
        ? <span className="mx-sb-row-text"><span className="mx-sb-row-name">{title}</span><span className="mx-sb-row-detail">{inList ? placeLine(session) : detailLine(session)}</span></span>
        : <span className="mx-sb-row-name">{title}</span>}
      {diff !== null && <span className="mx-sb-row-diff">{diffText(diff)}</span>}
      {session.interrupted
        ? <span className="mx-sb-row-paused" title="Paused"><PauseMark /></span>
        : (
          <>
            {slot !== null && numberKeys !== ''
              ? <span className="mx-sb-row-key" aria-hidden="true">{numberKeys.replace(DIGIT_RANGE, String(slot))}</span>
              : session.statusSince !== null && <SessionAge since={session.statusSince} status={session.status} />}
            <StatusIcon status={session.status} size={MARK_PX} waiting={isWaitingOnBackground(session)} resting={!session.ended} className="mx-sb-row-mark" />
          </>
        )}
    </button>
  )
}
