/**
 * What the go-to keys look for on screen. The chat box, the model picker and the sidebar's rows are drawn deep inside
 * their own features, and which of them is in front (a filter, a fold, the pane with the focus) is known only there,
 * so the keys read the window as it is drawn instead of a second copy of that state.
 */

/** Marks a sidebar row with its session's id, so the session keys follow the rows in the order they are drawn. */
export const SESSION_ROW_ATTRIBUTE = 'data-session-id'
const SIDEBAR = '.mx-sidebar'
/** A tab kept mounted behind the one in front, or a page under a dialog, is not on screen. */
const OFF_SCREEN = '[inert], [hidden], [aria-hidden="true"]'

function onScreen(root: ParentNode, selector: string): HTMLElement[] {
  return Array.from(root.querySelectorAll<HTMLElement>(selector)).filter((element) => element.closest(OFF_SCREEN) === null)
}

/** Puts the keyboard on the sidebar's row of the session in front, else its first row; false when the sidebar is not drawn. */
export function focusSidebar(root: HTMLElement | null): boolean {
  const [sidebar] = root === null ? [] : onScreen(root, SIDEBAR)
  if (sidebar === undefined) return false
  const row = sidebar.querySelector<HTMLElement>(`button[${SESSION_ROW_ATTRIBUTE}][aria-current="page"]`) ?? sidebar.querySelector<HTMLElement>(`button[${SESSION_ROW_ATTRIBUTE}]`) ?? sidebar.querySelector<HTMLElement>('button:not(:disabled)')
  row?.focus()
  return row !== null
}

/** The sessions in the order the sidebar draws their rows, or null when it draws none (hidden, or Focus mode). */
export function sidebarRowOrder(root: HTMLElement | null): string[] | null {
  const ids = root === null ? [] : onScreen(root, `${SIDEBAR} [${SESSION_ROW_ATTRIBUTE}]`).map((row) => row.getAttribute(SESSION_ROW_ATTRIBUTE) ?? '')
  return ids.length === 0 ? null : ids
}
