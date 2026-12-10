import { flushSync } from 'react-dom'
import { isLinuxWebView } from '@/lib/gpu'

type Transitions = { startViewTransition?: (update: () => void) => { finished: Promise<unknown> } }

// Only the tab showing: a tab kept mounted behind it has panes too, and they do not move.
const NAMED = '.mx-panes:not(.is-kept) .mx-pane[data-session-id]'
/** There has to be a pane on screen to glide: the first pane of an empty window just appears. */
const MIN_PANES = 1

const panesNow = (): HTMLElement[] => Array.from(document.querySelectorAll<HTMLElement>(NAMED))

/** Names each pane after its session, so the browser can tell which pane went where. */
function namePanes(): HTMLElement[] {
  const panes = panesNow()
  for (const pane of panes) pane.style.viewTransitionName = `pane-${pane.dataset.sessionId ?? ''}`
  return panes
}

const reducedMotion = (): boolean =>
  window.matchMedia('(prefers-reduced-motion: reduce)').matches || document.querySelector('.mx-app[data-motion="reduced"]') !== null

const GLIDE_MS = 200
const GLIDE_EASING = 'cubic-bezier(.2, .8, .2, 1)'

/**
 * The glide without View Transitions: each pane is measured, moved, then animated from where it was by a transform, so
 * nothing inside it is laid out again while it travels. A pane that did not move is left alone.
 */
function slidePanes(update: () => void): Promise<void> {
  const before = new Map(panesNow().map((pane) => [pane.dataset.sessionId, pane.getBoundingClientRect()]))
  flushSync(update)
  const glides = panesNow().flatMap((pane) => {
    const was = before.get(pane.dataset.sessionId)
    const now = pane.getBoundingClientRect()
    if (was === undefined || now.width === 0 || now.height === 0 || typeof pane.animate !== 'function') return []
    if (was.left === now.left && was.top === now.top && was.width === now.width && was.height === now.height) return []
    const from = `translate(${String(was.left - now.left)}px, ${String(was.top - now.top)}px) scale(${String(was.width / now.width)}, ${String(was.height / now.height)})`
    return [pane.animate([{ transformOrigin: '0 0', transform: from }, { transformOrigin: '0 0', transform: 'none' }], { duration: GLIDE_MS, easing: GLIDE_EASING })]
  })
  // A glide cut short by the next one rejects; the panes are in their places either way.
  return Promise.allSettled(glides.map((glide) => glide.finished)).then(() => undefined)
}

/**
 * Runs a change that moves panes (a swap, a split, a pane opening or closing, maximize) so they glide to their new places and sizes. The browser snapshots the panes before and after,
 * so the text inside never reflows in between: only pictures of the panes slide. Without View Transitions, and on Linux,
 * where WebKitGTK (2.52.6) crashes the whole window in one, the panes slide by transform instead (`slidePanes`). With
 * Reduce motion on the change just happens.
 */
export function movePanes(update: () => void): void {
  void placePanes(update)
}

/**
 * `movePanes` for a caller that goes on once the panes are in their new places: it resolves when the glide is over, or
 * at once when there is none. The browser runs a glide's change a frame later, so whatever the caller does next (say a
 * start it is done with) would otherwise land while the old window is still drawn.
 */
export function placePanes(update: () => void): Promise<void> {
  const doc = document as Document & Transitions
  const panes = panesNow()
  const slides = typeof doc.startViewTransition !== 'function' || isLinuxWebView()
  // Nothing on screen to move, or no way to animate it.
  const still = panes.length < MIN_PANES || (slides && !panes.some((pane) => typeof pane.animate === 'function'))
  if (still || reducedMotion()) {
    update()
    return Promise.resolve()
  }
  if (slides) return slidePanes(update)
  namePanes()
  const transition = (doc as Required<Transitions>).startViewTransition(() => {
    flushSync(update)
    namePanes()
  })
  return transition.finished.then(() => undefined).finally(() => {
    for (const pane of panesNow()) pane.style.removeProperty('view-transition-name')
  })
}
