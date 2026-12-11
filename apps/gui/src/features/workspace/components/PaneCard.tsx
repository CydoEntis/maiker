import { paneStyle } from '../model/paneColour'
import { markOf, StatusIcon } from '@/components/ui/status-icon'
import { useState, type ReactNode } from 'react'
import type { PaneSlot } from '../model/layout'
import type { SplitDir } from '../model/splitTree'
import type { SessionView } from '../model/session'
import { isShell, keepsRunningUnseen, projectOf, rowTitle } from '../model/sidebar'
import { modelWords } from '@/features/agents/modelName'
import { ContextMeter } from '@/features/usage/UsageMeter'
import { machineLabel } from '@/data/machineNicknames'
import { agentName } from '../model/agentMessage'
import { AppIcon, Icon } from './glyphs'
import { beginPointerDrag } from './dragSession'
import { MenuPopup, type MenuEntry } from './MenuPopup'
import { menuPoint } from './menuPoint'
import { focusTerminalFromPadding, isPaneMenuTarget } from './paneEvents'
import { useShortcutText, useTipWithKeys } from '@/features/shortcuts/platform'
import { IconButton } from '@/components/ui/icon-button'
import { PausedBar } from './PausedBar'

export type PaneCardProps = {
  pane: PaneSlot
  index: number
  session: SessionView
  /** How many panes the arrangement holds: one of several can be dragged, maximized, and closed without ending its session. */
  paneCount: number
  /** Drawn as a card of its own: the arrangement, or this session's splits, put another pane beside it. */
  card: boolean
  /** The colour this pane is edged in, null or absent for none, and whether its background takes it too. */
  colour?: string | null
  tinted?: boolean
  /** Why this pane cannot be split now (the session is full, ended, on another machine); null when it can. */
  splitRefusal: string | null
  /** Typing in any pane of this layout goes to its idle ones too. */
  broadcast: boolean
  focused: boolean
  maximized: boolean
  dropTarget: boolean
  /** Set when the session is split: this pane for a drag (`leafKey`), so it can trade places with another of its panes. */
  leaf?: string | undefined
  /** This pane is the one being dragged. */
  dragging: boolean
  /** What letting go over this pane does, said on it while it is the target. */
  dropWord: string
  terminal: ReactNode
  /** What floats over the top of the body. */
  overlay?: ReactNode
  /** For an agent that can have terminals of its own: opens another in the terminal dock. Absent for a shell, which is one. */
  onNewTerminal?: () => void
  online: boolean
  /** Where portalled menus mount, so they read the theme's colours. */
  portalContainer: HTMLElement | null
  onFocus: (paneId: string) => void
  onSplit: (paneId: string, direction: SplitDir) => void
  onToggleMaximize: (paneId: string) => void
  onClose: (paneId: string) => void
  /** Clears a shell's screen, as Ctrl+L does in it. */
  onClear: () => void
  onCopyPath: () => void
  onRename: () => void
  /** Before the agent's tile: a control the window puts there (Show sidebar, while the sidebar is hidden). */
  leading?: ReactNode
  /** For a paused session: brings its agent back. */
  onResume: () => void
  /** How many sessions are paused anywhere, and the way to the list of them. */
  paused: { count: number; show: () => void }
  /** Starts a new shell in an ended pane's folder, in its place. */
  onRestart: (paneId: string) => void
  /** Opens, outside the pane, the dialog that answers what a session shown as a terminal asks (its toast opens the same one). */
  outsideAsks?: { onHelpers: () => void; onSecret: (askId: number) => void }
}

const FULL_PERCENT = 100

export function PaneCard(props: PaneCardProps) {
  const { pane, session, paneCount, focused, maximized } = props
  const shortcutText = useShortcutText()
  const tip = useTipWithKeys()
  const [menuAt, setMenuAt] = useState<{ x: number; y: number } | null>(null)
  const multi = paneCount > 1
  // A split session's own pane moves among its splits even when it is the window's only pane.
  const draggable = multi || props.leaf !== undefined
  const unsplittable = props.splitRefusal !== null
  const splitWhy = props.splitRefusal ?? undefined
  const ended = session.ended
  const title = rowTitle(session)
  const shell = isShell(session)
  const isPaused = Boolean(session.interrupted)

  // One pane of several with work in it only leaves the layout; otherwise the close ends what runs in it, after asking.
  const closeLabel = multi && keepsRunningUnseen(session) ? 'Close pane' : shell ? 'Close terminal' : 'Close session'
  // The whole of a terminal pane opens this menu: Maiker draws nothing inside it, so what the pane asks or can restart is
  // here too. Rename, the two splits and the close are the menu (handoff 6.2); the rows between act on this pane alone.
  const menuItems: MenuEntry[] = [
    { label: 'Rename…', hint: 'F2', run: props.onRename },
    'separator',
    { label: 'Split right', hint: shortcutText('split-right'), disabled: unsplittable, ...(splitWhy === undefined ? {} : { why: splitWhy }), run: () => { props.onSplit(pane.id, 'right') } },
    { label: 'Split down', hint: shortcutText('split-down'), disabled: unsplittable, ...(splitWhy === undefined ? {} : { why: splitWhy }), run: () => { props.onSplit(pane.id, 'down') } },
    'separator',
    ...(multi || maximized ? [{ label: maximized ? 'Restore layout' : 'Maximize pane', run: () => { props.onToggleMaximize(pane.id) } }] : []),
    { label: 'Clear', hint: 'Ctrl+L', disabled: !props.online || ended, run: props.onClear },
    { label: 'Copy folder path', run: props.onCopyPath },
    ...(ended ? [{ label: 'Restart shell', disabled: !props.online, run: () => { props.onRestart(pane.id) } }] : []),
    ...(!ended && props.outsideAsks !== undefined ? outsideEntries(session, props.outsideAsks) : []),
    'separator',
    // The close key ends the focused session; a pane that only leaves the layout has no key.
    { label: closeLabel, ...(closeLabel === 'Close pane' ? {} : { hint: shortcutText('close') }), danger: true, run: () => { props.onClose(pane.id) } },
  ]
  const colouring = paneStyle(session, props.colour ?? null, props.tinted === true)
  return (
    <>
    <section
      className={`mx-pane is-terminal${props.card ? ' is-card' : ''}${focused && props.card ? ' is-focused' : ''}${props.broadcast ? ' is-broadcast' : ''}${props.dropTarget ? ' is-drop-target' : ''}${props.dragging ? ' is-dragging' : ''}${isPaused ? ' is-paused' : ''}${colouring.className}`}
      style={colouring.style}
      aria-label={`Terminal ${String(props.index + 1)}: ${session.cwdLabel}${focused ? ', focused' : ''}`}
      data-session-id={session.id}
      data-pane={pane.id}
      onMouseDown={() => { props.onFocus(pane.id) }}
      onContextMenu={(event) => {
        // The whole pane opens the pane menu.
        if (!isPaneMenuTarget(event.target)) return
        event.preventDefault()
        setMenuAt(menuPoint(event, false))
      }}
    >
      <div
        className={`mx-pane-head${draggable ? ' is-draggable' : ''}`}
        onPointerDown={(event) => {
          // Buttons in the header keep their own clicks; only the bar itself starts a drag.
          if (draggable && !(event.target instanceof Element && event.target.closest('button, input'))) beginPointerDrag(event, { kind: 'pane', id: pane.id, label: title, ...(props.leaf === undefined ? {} : { leaf: props.leaf }) })
        }}
      >
        {props.leading}
        <PaneTitle session={session} />
        <TerminalFacts session={session} />
        {props.broadcast && <span className="mx-broadcast-pill">◉ Broadcast</span>}
        <IconButton large label="Split right" tip={splitWhy ?? tip('Split right', 'split-right')} disabled={unsplittable} onClick={() => { props.onSplit(pane.id, 'right') }}><Icon name="splitRight" /></IconButton>
            <IconButton large label="Pane menu" tip="Split down, close and more" aria-haspopup="menu" onClick={(event) => { const box = event.currentTarget.getBoundingClientRect(); setMenuAt({ x: box.left, y: box.bottom }) }}><Icon name="more" /></IconButton>
      </div>
      <div
        className="mx-pane-body"
        onMouseDown={focusTerminalFromPadding}
      >
        {props.terminal}
        {props.overlay}
        {isPaused && <PausedBar onResume={props.onResume} all={props.paused} />}
      </div>
      {props.dropTarget && <span className="mx-pane-drop" aria-hidden="true">{props.dropWord}</span>}
    </section>
    {/* Beside the pane, not in it: a pane has `contain: paint`, which would place the menu's fixed anchor from the pane's corner. */}
    {menuAt && <MenuPopup key={`${String(menuAt.x)},${String(menuAt.y)}`} title={title} at={menuAt} items={menuItems} portalContainer={props.portalContainer} onClose={() => { setMenuAt(null) }} />}
    </>
  )
}

/** The pane menu's entries for what a session asks: each opens the dialog its toast opens. */
function outsideEntries(session: SessionView, asks: NonNullable<PaneCardProps['outsideAsks']>): MenuEntry[] {
  return [
    ...(session.helperAsk.length > 0 ? [{ label: 'Answer the helpers request…', run: asks.onHelpers }] : []),
    ...session.secretAsk.map((ask) => ({ label: `Provide the secret ${ask.label}…`, run: () => { asks.onSecret(ask.id) } })),
  ]
}

/**
 * The left of every pane's header (handoff 5 and 6.1): the machine (a remote one only), then `project / session name`
 * for an agent, or a plain shell's name alone. It carries no status mark: the status is the sidebar's.
 */
function PaneTitle({ session }: { session: SessionView }) {
  const shell = isShell(session)
  const model = modelWords(session.agentModel)
  const who = shell ? null : model === null ? agentName(session.process) : `${agentName(session.process)} · ${model}`
  return (
    <>
      {session.machineName !== null && (
        <span className="mx-pane-machine">
          <span className="mx-pane-machine-dot" aria-hidden="true" />{machineLabel(session.machineName)}<span className="mx-pane-slash" aria-hidden="true">/</span>
        </span>
      )}
      <span className="mx-pane-title" title={who === null ? session.cwd : `${who} · ${session.cwd}`}>
        <AppIcon process={session.process} size={20} />
        {!shell && <><span className="mx-pane-project">{projectOf(session)}</span><span className="mx-pane-slash" aria-hidden="true">/</span></>}
        <span className="mx-pane-name">{rowTitle(session)}</span>
        {/* Waiting on you is said here too, so a pane in a split shows it without a look at the sidebar. */}
        {markOf(session.status) === 'needs' && <StatusIcon status="needs" named size={14} className="mx-pane-needs" />}
      </span>
    </>
  )
}

/** What a terminal pane's header adds for an agent: how full its context is. */
function TerminalFacts({ session }: { session: SessionView }) {
  const context = session.usage.context
  if (isShell(session) || context === null) return null
  return <ContextMeter percent={Math.min(FULL_PERCENT, Math.max(0, Math.round(context)))} />
}
