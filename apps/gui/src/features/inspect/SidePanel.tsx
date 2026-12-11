import { useCallback, useEffect, useRef, useState, type CSSProperties, type RefObject, type KeyboardEvent as ReactKeyboardEvent, type PointerEvent as ReactPointerEvent, type ReactNode } from 'react'
import { IconButton } from '@/components/ui/icon-button'
import { useLatest } from '@/lib/useLatest'
import { usePresence } from '@/lib/usePresence'
import { Segmented, SegmentedItem } from '@/components/ui/radio-group'
import { Icon } from '@/features/workspace/components/glyphs'
import { MenuPopup, type MenuEntry } from '@/features/workspace/components/MenuPopup'
import type { PanelTab, SurfaceKind } from './panelTabs'
import { clampWidth, DEFAULT_WIDTH_PX, storedWidth } from './panelWidth'
import { surfaceForKey, SURFACES } from './surfaces'
import './inspect.css'

const KEY_STEP_PX = 24
/** The widest a file's sheet grows beside the list, and the strip of terminal it always leaves showing as the way back. */
const SHEET_MAX_PX = 880
const TERMINAL_STRIP_PX = 72
// The gap the panel keeps from the window is the same on both sides.
const BOTH_EDGES = 2
/** How long a file takes to slide into the panel (`mx-sheet-in`). */
const SHEET_SLIDE_MS = 260
// A new key since a file opens in its own pane and the panel holds lists only; the key before it is read until a width
// is chosen again, to carry over one that still fits.
const WIDTH_KEY = 'maiker.inspect.width.v5'
const EARLIER_WIDTH_KEY = 'maiker.inspect.width.v4'

const BODY_ID = 'mx-side-panel-body'
/** The most surfaces the switcher can name in full at the panel's default width. */
const NAMED_SURFACES = 2

/** The width someone dragged it to, or null for the default. */
function readWidth(): number | null {
  try {
    return storedWidth(window.localStorage.getItem(WIDTH_KEY), window.localStorage.getItem(EARLIER_WIDTH_KEY))
  } catch {
    return null
  }
}

function writeWidth(width: number | null): void {
  try {
    // From the first drag or reset on, the current key alone says the width.
    window.localStorage.removeItem(EARLIER_WIDTH_KEY)
    if (width === null) window.localStorage.removeItem(WIDTH_KEY)
    else window.localStorage.setItem(WIDTH_KEY, String(width))
  } catch {
    // The width is only remembered, never needed.
  }
}

/** A tab's id in the document, for the body to say which tab it belongs to. */
function tabElementId(id: string): string {
  return `mx-side-tab-${id.replace(/[^\w-]/g, '-')}`
}

type Props = {
  tabs: readonly PanelTab[]
  /** The id of the tab that shows; null while there is none, and the first surface offered shows. */
  active: string | null
  /** The surfaces the switcher offers, in its order. */
  offered: readonly SurfaceKind[]
  /** A count beside a surface's name in the switcher (Changes: how many files changed); none for zero. */
  counts?: Partial<Record<SurfaceKind, number>> | undefined
  /**
   * A file's sheet, drawn as the left part of the panel itself while it floats: the file and the list read as one
   * surface. `max` widens it over everything but the list; `onClose` puts it away (Esc in it, or Esc in the list first).
   */
  sheet?: { node: ReactNode; max: boolean; /** Closed and sliding out: still drawn, no longer in use. */ leaving?: boolean; onClose: () => void } | undefined
  /** What a tab is called: a surface's own name, or which terminal it is. */
  nameOf: (tab: PanelTab) => string
  /** Where the menus mount, so they read the theme's colours. */
  menuRoot: HTMLElement | null
  /** It is sliding out: drawn, but not clicked. */
  leaving?: boolean
  /** It lies over the pane beside it (a file is open there) instead of taking room as a card of its own. */
  floating?: boolean
  /** Shows a surface: the one already open comes forward. */
  onOpen: (kind: SurfaceKind) => void
  /** Brings a tab to the front; `by` says whether it was clicked or reached with the arrow keys. */
  onShow: (id: string, by: 'pointer' | 'keys') => void
  onClose: (id: string) => void
  onCloseOthers: (id: string) => void
  /** Moves a terminal tab to the drawer under the main pane. */
  onPin: (id: string) => void
  /**
   * Esc puts the panel (or its sheet first) away wherever the keys are, a terminal behind it included, since the
   * terminals lie dimmed under it; false while a window over the app has Esc, or the panel takes a column of its own.
   */
  escapeFromAnywhere?: boolean
  /** Whether the panel has a column of its own, and the way to change it; absent where it cannot be pinned. */
  pinned?: { on: boolean; toggle: () => void } | undefined
  onClosePanel: () => void
  /** The body of the tab that shows. */
  children: (tab: PanelTab) => ReactNode
}

/** The rows of the empty panel: icon, name, what it is for, and its letter. */
function SurfaceRow({ kind }: { kind: SurfaceKind }) {
  const surface = SURFACES[kind]
  return (
    <>
      <Icon name={surface.icon} size={14} />
      <span className="mx-sp-pick-name">{surface.label}</span>
      <span className="mx-sp-pick-hint">{surface.hint}</span>
      <kbd aria-hidden="true">{surface.key}</kbd>
    </>
  )
}

/** The letter typed with no modifier, as the surface it opens; null for anything else. */
function typedSurface(event: ReactKeyboardEvent, offered: readonly SurfaceKind[]): SurfaceKind | null {
  if (event.ctrlKey || event.metaKey || event.altKey) return null
  return surfaceForKey(event.key, offered)
}

/** The panel's first screen, before a surface is open: every surface it can open, each on its letter while it has the keys. */
function SurfacePicker({ offered, onOpen }: { offered: readonly SurfaceKind[]; onOpen: (kind: SurfaceKind) => void }) {
  const picker = useRef<HTMLDivElement>(null)
  // The letters work as soon as the picker shows, so it takes the keys then; it is the whole of an empty panel.
  useEffect(() => { picker.current?.focus({ preventScroll: true }) }, [])
  return (
    <div
      ref={picker}
      className="mx-sp-picker"
      role="group"
      aria-label="Open a surface"
      tabIndex={-1}
      onKeyDown={(event) => {
        const kind = typedSurface(event, offered)
        if (kind === null) return
        event.preventDefault()
        onOpen(kind)
      }}
    >
      <h2 className="mx-sp-picker-title">Open a surface</h2>
      <div className="mx-sp-picks">
        {offered.map((kind) => (
          <button key={kind} type="button" className="mx-sp-pick-row" aria-keyshortcuts={SURFACES[kind].key} onClick={() => { onOpen(kind) }}><SurfaceRow kind={kind} /></button>
        ))}
      </div>
    </div>
  )
}

/**
 * The width of a file's sheet beside the list. Normally from the main card's far edge to the list, less the strip of
 * terminal it always leaves, and at most `SHEET_MAX_PX`; full screen (`max`), the whole window, the sidebar included.
 * Measured, since the panel lies over the window and the sidebar's width, side and drawer all move where the terminals
 * start. Null while there is no sheet.
 */
function useSheetWidth(aside: RefObject<HTMLElement | null>, on: boolean, list: number, max: boolean): number | null {
  const [room, setRoom] = useState<{ card: number; window: number } | null>(null)
  useEffect(() => {
    const node = aside.current
    const app = node?.closest<HTMLElement>('.mx-app')
    const main = app?.querySelector<HTMLElement>('.mx-main')
    if (!on || !node || !app || !main) return undefined
    const measure = () => {
      const panel = node.getBoundingClientRect()
      const card = main.getBoundingClientRect()
      const frame = app.getBoundingClientRect()
      // The panel is held to the window's edge on its own side, so that edge stays put whatever width it is given.
      const onRight = app.getAttribute('data-side') !== 'right'
      const edge = onRight ? frame.right - panel.right : panel.left - frame.left
      setRoom({ card: Math.max(0, onRight ? panel.right - card.left : card.right - panel.left), window: Math.max(0, frame.width - BOTH_EDGES * Math.max(0, edge)) })
    }
    measure()
    const watch = typeof ResizeObserver === 'undefined' ? null : new ResizeObserver(measure)
    watch?.observe(main)
    window.addEventListener('resize', measure)
    // A panel still sliding in measures from where it is passing, so it measures again once it has arrived.
    node.addEventListener('animationend', measure)
    return () => { watch?.disconnect(); window.removeEventListener('resize', measure); node.removeEventListener('animationend', measure) }
    // `max` measures again at the press, when the panel is sure to have finished sliding in.
  }, [aside, on, max])
  if (!on || room === null) return null
  return Math.max(0, max ? room.window - list : Math.min(SHEET_MAX_PX, room.card - list - TERMINAL_STRIP_PX))
}

/**
 * The side panel: Files and Changes behind a switcher, the session's terminal tabs after them, then pin and close. It
 * opens on the surface used last. While it floats, a file picked in it opens as a sheet that is part of the panel, to the
 * list's inner side, and the panel widens to hold both. A right-click on a terminal's segment closes it or the others,
 * or pins it to the bottom.
 */
export function SidePanel({ tabs, active, offered, counts, sheet, nameOf, menuRoot, leaving = false, floating = false, escapeFromAnywhere = false, onOpen, onShow, onClose, onCloseOthers, onPin, pinned, onClosePanel, children }: Props) {
  const [dragged, setDragged] = useState(readWidth)
  const [menu, setMenu] = useState<{ tab: PanelTab; at: { x: number; y: number } } | null>(null)
  const width = dragged ?? DEFAULT_WIDTH_PX
  const save = useCallback((next: number | null) => {
    setDragged(next)
    writeWidth(next)
  }, [])
  const startDrag = (event: ReactPointerEvent<HTMLDivElement>) => {
    event.preventDefault()
    const from = event.clientX
    const start = width
    // The panel's inner edge faces the panes: on the window's right it grows leftwards.
    const onRight = document.querySelector('.mx-app')?.getAttribute('data-side') !== 'right'
    const at = (pointer: PointerEvent) => clampWidth(onRight ? start + from - pointer.clientX : start + pointer.clientX - from)
    const move = (pointer: PointerEvent) => { setDragged(at(pointer)) }
    // The panel eases its width when a file opens in it; under the pointer it follows at once.
    aside.current?.setAttribute('data-dragging', '')
    const stop = (pointer: PointerEvent) => {
      aside.current?.removeAttribute('data-dragging')
      window.removeEventListener('pointermove', move)
      window.removeEventListener('pointerup', stop)
      save(at(pointer))
    }
    window.addEventListener('pointermove', move)
    window.addEventListener('pointerup', stop)
  }
  const nudge = (event: ReactKeyboardEvent<HTMLDivElement>) => {
    if (event.key === 'ArrowLeft') save(clampWidth(width + KEY_STEP_PX))
    else if (event.key === 'ArrowRight') save(clampWidth(width - KEY_STEP_PX))
  }

  const aside = useRef<HTMLElement>(null)
  const held = floating && sheet !== undefined
  const joined = held && sheet.leaving !== true
  const sheetWidth = useSheetWidth(aside, held, width, sheet?.max === true)
  // True for as long as the file takes to slide in, from the moment it is opened.
  const entering = usePresence(!joined, SHEET_SLIDE_MS, false).leaving
  const [arrived, setArrived] = useState(false)
  // With no tab open the panel's first screen offers the surfaces.
  const shown = tabs.find((tab) => tab.id === active)
  const shells = tabs.filter((tab) => tab.kind === 'terminal')
  const menuItems = (tab: PanelTab): MenuEntry[] => [
    { label: 'Close', run: () => { onClose(tab.id) } },
    { label: 'Close others', disabled: tabs.length <= 1, run: () => { onCloseOthers(tab.id) } },
    'separator',
    { label: 'Pin to the bottom', run: () => { onPin(tab.id) } },
    { label: 'New terminal', run: () => { onOpen('terminal') } },
  ]
  // Esc from outside the panel (the terminal behind it keeps the keys after a click on the title bar's button): taken
  // before the terminal sees it. Inside, the panel's own handler below has it, after a field (the filter) has had its say.
  const putAway = useLatest(() => { if (joined) sheet.onClose(); else onClosePanel() })
  useEffect(() => {
    if (!escapeFromAnywhere || leaving) return undefined
    const onKey = (event: KeyboardEvent) => {
      if (event.key !== 'Escape' || event.defaultPrevented) return
      const target = event.target instanceof Element ? event.target : null
      if (target !== null && (aside.current?.contains(target) === true || target.closest('[role="dialog"], [role="alertdialog"], [role="menu"], [role="listbox"]') !== null)) return
      event.preventDefault()
      event.stopPropagation()
      putAway()
    }
    window.addEventListener('keydown', onKey, true)
    return () => { window.removeEventListener('keydown', onKey, true) }
  }, [escapeFromAnywhere, leaving, putAway])
  // The sheet is drawn once its room is measured, so it never shows squeezed for a frame.
  const drawn = held && sheetWidth !== null
  const style: CSSProperties = drawn
    ? { width: `${String(width + sheetWidth)}px`, '--list-w': `${String(width)}px` } as CSSProperties
    : { width: `min(${String(width)}px, var(--inspect-max))` }

  return (
    <aside
      ref={aside}
      className={`mx-inspect${leaving ? ' is-leaving' : ''}${floating ? ' is-floating' : ''}${drawn ? ' has-sheet' : ''}${arrived ? ' is-arrived' : ''}${joined && !entering ? ' is-resting' : ''}`}
      onAnimationEnd={(event) => { if (event.target === event.currentTarget && !leaving) setArrived(true) }}
      style={style}
      aria-label="Side panel"
      inert={leaving}
      onKeyDown={(event) => {
        // Esc puts the sheet away first, then the panel; in a terminal it belongs to the program running there.
        if (event.key !== 'Escape' || event.defaultPrevented || (event.target instanceof Element && event.target.closest('[data-terminal-surface]'))) return
        event.stopPropagation()
        if (joined) sheet.onClose()
        else onClosePanel()
      }}
    >
      {drawn && <div className="mx-inspect-sheet" inert={!joined} data-sliding={!joined || entering ? '' : undefined}>{sheet.node}</div>}
      <div className="mx-inspect-col">
        <div className="mx-inspect-grip" role="separator" aria-orientation="vertical" aria-label="Resize the side panel" title="Drag to resize" tabIndex={0} onPointerDown={startDrag} onKeyDown={nudge} onDoubleClick={() => { save(null) }} />
        <header className="mx-inspect-head">
          {/* The first screen lists the surfaces already, so the switcher waits for one to be open. */}
          {shown !== undefined && <Segmented
            aria-label="Surfaces"
            value={shown.id}
            onValueChange={(id) => {
              const kind = offered.find((each) => each === id)
              if (kind !== undefined) onOpen(kind)
              else onShow(id, 'pointer')
            }}
          >
            {offered.map((kind) => {
              const count = counts?.[kind] ?? 0
              const label = SURFACES[kind].label
              // With more, one that is not picked shows its icon alone, unless it has a count to show.
              const compact = offered.length > NAMED_SURFACES && count === 0
              return (
                <SegmentedItem key={kind} value={kind} compact={compact} title={compact || SURFACES[kind].short !== undefined ? label : undefined} icon={<Icon name={SURFACES[kind].icon} size={13} />} aria-label={count > 0 ? `${label}, ${String(count)}` : label}>
                  {SURFACES[kind].short ?? label}
                  {count > 0 && <span className="mx-sp-count" aria-hidden="true">{count}</span>}
                </SegmentedItem>
              )
            })}
            {shells.map((tab) => {
              const name = nameOf(tab)
              return <SegmentedItem key={tab.id} value={tab.id} id={tabElementId(tab.id)} icon={<Icon name={SURFACES.terminal.icon} size={13} />} aria-label={name} title={`${name} (right-click for more)`} onContextMenu={(event) => { event.preventDefault(); setMenu({ tab, at: { x: event.clientX, y: event.clientY } }) }} />
            })}
          </Segmented>}
          <span className="mx-spacer" />
          {shown?.kind === 'terminal' && <IconButton label="Pin terminal to the bottom" tip="Pin to the bottom" onClick={() => { onPin(shown.id) }}><Icon name="drawer" /></IconButton>}
          {pinned !== undefined && <IconButton label={pinned.on ? 'Unpin the panel' : 'Pin the panel'} tip={pinned.on ? 'Float over the panes again' : 'Give the panel a column of its own'} aria-pressed={pinned.on} onClick={pinned.toggle}><Icon name="pin" /></IconButton>}
          <IconButton label="Close panel" tip="Close (Esc)" onClick={onClosePanel}><Icon name="close" /></IconButton>
        </header>
        {shown === undefined
          ? <SurfacePicker offered={offered} onOpen={onOpen} />
          : <div key={shown.id} id={BODY_ID} className="mx-inspect-scroll" role="region" aria-label={nameOf(shown)}>{children(shown)}</div>}
      </div>
      {menu && <MenuPopup key={`${String(menu.at.x)},${String(menu.at.y)}`} title={nameOf(menu.tab)} at={menu.at} items={menuItems(menu.tab)} portalContainer={menuRoot} onClose={() => { setMenu(null) }} />}
    </aside>
  )
}
