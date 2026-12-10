import type { PointerEvent as ReactPointerEvent } from 'react'
import type { DropZone } from '../model/splitTree'

/*
 * Moving a pane, or dropping a sidebar session into one, is done with pointer events and not with
 * the browser's drag and drop: the desktop window takes over HTML5 drags to receive files from the
 * OS, so a drag that starts inside the page shows a blocked cursor and never drops.
 * OS file drops still go through the window (useFileDrop) and are untouched.
 */

/** `leaf` is set when the pane dragged is one of a split session's panes (`leafKey`), so it can trade places inside it. */
export type DragSource = { kind: 'pane' | 'session'; id: string; label: string; leaf?: string }

export interface DragHandlers {
  start: (source: DragSource) => void
  /** The pane under the pointer, or null when it is over none, the split pane of it, if any (`leafKey`), and where on that one. */
  over: (paneId: string | null, leaf: string | null, zone: DropZone) => void
  drop: (source: DragSource, paneId: string | null, leaf: string | null, zone: DropZone) => void
  end: () => void
}

const LEAF_SEPARATOR = '\u0000'

/** Names one pane of a split session for a drag: the session and the pane in its tree. */
export const leafKey = (owner: string, leaf: string): string => `${owner}${LEAF_SEPARATOR}${leaf}`

/** The session and the pane a `leafKey` names. */
export function parseLeafKey(key: string): { owner: string; leaf: string } {
  const at = key.indexOf(LEAF_SEPARATOR)
  return { owner: key.slice(0, at), leaf: key.slice(at + LEAF_SEPARATOR.length) }
}

/** How far the pointer must travel before a press becomes a drag, so a click stays a click. */
const DRAG_THRESHOLD_PX = 5

/** Keeps the label off the pointer so it never covers what is being dropped on. */
const GHOST_OFFSET_PX = 12

let handlers: DragHandlers | null = null
let active = false

/** The workspace registers who reacts to a drag; returns the way to unregister. */
export function registerDragHandlers(next: DragHandlers): () => void {
  handlers = next
  return () => { if (handlers === next) handlers = null }
}

function paneUnder(target: EventTarget | null): string | null {
  return target instanceof Element ? target.closest<HTMLElement>('[data-pane]')?.dataset.pane ?? null : null
}

function leafUnder(target: EventTarget | null): string | null {
  return target instanceof Element ? target.closest<HTMLElement>('[data-leaf]')?.dataset.leaf ?? null : null
}

/** How much of a pane, in from each side, drops to that side; what is left in the middle swaps. */
const EDGE_SHARE = 0.3

/** Where on the split pane under the pointer it is: its nearest edge when it is close to one. */
export function zoneAt(box: Pick<DOMRect, 'left' | 'top' | 'width' | 'height'>, x: number, y: number): DropZone {
  if (box.width <= 0 || box.height <= 0) return 'middle'
  const across = (x - box.left) / box.width
  const down = (y - box.top) / box.height
  const edges: Array<[DropZone, number]> = [['left', across], ['right', 1 - across], ['top', down], ['bottom', 1 - down]]
  const [zone, away] = edges.reduce((nearest, edge) => (edge[1] < nearest[1] ? edge : nearest))
  return away < EDGE_SHARE ? zone : 'middle'
}

function zoneUnder(target: EventTarget | null, x: number, y: number): DropZone {
  const leaf = target instanceof Element ? target.closest('[data-leaf]') : null
  return leaf === null ? 'middle' : zoneAt(leaf.getBoundingClientRect(), x, y)
}

/** On the page while something is dragged, so the pointer passing over words does not select them (`pane.css`). */
const DRAGGING_CLASS = 'mx-dragging'

function makeGhost(label: string): HTMLElement {
  const ghost = document.createElement('div')
  ghost.className = 'mx-drag-ghost'
  ghost.textContent = label
  document.body.appendChild(ghost)
  return ghost
}

/** Call from `onPointerDown` of whatever can be dragged. */
export function beginPointerDrag(event: ReactPointerEvent, source: DragSource): void {
  if (event.button !== 0 || active || !handlers) return
  const origin = { x: event.clientX, y: event.clientY }
  let ghost: HTMLElement | null = null

  const place = (x: number, y: number) => {
    if (ghost) ghost.style.transform = `translate(${String(x + GHOST_OFFSET_PX)}px, ${String(y + GHOST_OFFSET_PX)}px)`
  }
  const finish = (dropped: { pane: string | null; leaf: string | null; zone: DropZone } | undefined) => {
    window.removeEventListener('pointermove', move)
    window.removeEventListener('pointerup', up)
    window.removeEventListener('pointercancel', cancel)
    window.removeEventListener('keydown', key, true)
    ghost?.remove()
    document.body.classList.remove(DRAGGING_CLASS)
    if (ghost) {
      // The release is followed by a click on whatever is under the pointer; a drag must not trigger it.
      const swallow = (click: Event) => { click.stopPropagation(); click.preventDefault() }
      window.addEventListener('click', swallow, { capture: true, once: true })
      setTimeout(() => { window.removeEventListener('click', swallow, true) }, 0)
      if (dropped !== undefined) handlers?.drop(source, dropped.pane, dropped.leaf, dropped.zone)
      handlers?.end()
    }
    ghost = null
    active = false
  }
  const move = (e: PointerEvent) => {
    if (!ghost) {
      if (Math.hypot(e.clientX - origin.x, e.clientY - origin.y) < DRAG_THRESHOLD_PX) return
      ghost = makeGhost(source.label)
      document.body.classList.add(DRAGGING_CLASS)
      // The few pixels before this counted as a drag may already have selected something.
      window.getSelection()?.removeAllRanges()
      handlers?.start(source)
    }
    place(e.clientX, e.clientY)
    handlers?.over(paneUnder(e.target), leafUnder(e.target), zoneUnder(e.target, e.clientX, e.clientY))
  }
  const up = (e: PointerEvent) => { finish(ghost ? { pane: paneUnder(e.target), leaf: leafUnder(e.target), zone: zoneUnder(e.target, e.clientX, e.clientY) } : undefined) }
  const cancel = () => { finish(undefined) }
  const key = (e: KeyboardEvent) => {
    if (e.key === 'Escape' && ghost) { e.stopPropagation(); finish(undefined) }
  }

  active = true
  window.addEventListener('pointermove', move)
  window.addEventListener('pointerup', up)
  window.addEventListener('pointercancel', cancel)
  window.addEventListener('keydown', key, true)
}
