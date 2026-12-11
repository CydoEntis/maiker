import type { Arrangement, PaneSlot } from './layout'

/**
 * Whether picking a file also hides the side panel. It does not: the panel stays beside the file pane, and the title
 * bar's button hides it. One switch, so the other answer is one word away.
 */
export const PICKING_A_FILE_HIDES_THE_PANEL: boolean = false

/** The file the arrangement's file pane shows for `sessionId`, or null: a pane out of sight behind a maximised one shows nothing. */
export function openFileOf(shown: Arrangement | undefined, sessionId: string | undefined): string | null {
  const pane = shown?.panes.find((candidate) => candidate.doc !== undefined && candidate.sessionId === sessionId)
  if (shown === undefined || pane?.doc === undefined) return null
  return shown.max === null || shown.max === pane.id ? pane.doc.path : null
}

/** The id of the arrangement's file pane when it shows `path` of `sessionId`'s checkout, or null. */
export function filePaneShowing(shown: Arrangement | undefined, sessionId: string, path: string): string | null {
  return shown?.panes.find((pane) => pane.sessionId === sessionId && pane.doc?.path === path)?.id ?? null
}

/** Where the side panel sits: a card of its own beside the main pane, or a float over the pane beside it. */
export type PanelPlacement = 'docked' | 'floating'

/**
 * The panel floats over the panes' right edge, so opening it never resizes a terminal: a pty told a new size makes its
 * shell redraw, and the screen garbles. Pinned (the person's choice) it takes a column of its own and the panes narrow
 * once; a narrow window has no room for that column, so there it floats either way.
 */
export function panelPlacement(narrow: boolean, pinned = false): PanelPlacement {
  return pinned && !narrow ? 'docked' : 'floating'
}

/** What decides whether a file's sheet is drawn inside the side panel. */
export type PanelFacts = { open: boolean; focusMode: boolean; session: boolean; refused: boolean; narrow: boolean; pinned: boolean }

/**
 * Whether the file's sheet is part of the side panel: while the panel shows and floats, the file opens inside it, to the
 * list's inner side, and the two read as one surface. Pinned, or with the panel away, the sheet floats over the
 * terminals on its own.
 */
export function sheetInPanel({ open, focusMode, session, refused, narrow, pinned }: PanelFacts): boolean {
  return open && !focusMode && session && !refused && panelPlacement(narrow, pinned) === 'floating'
}

/**
 * An arrangement split into the file shown as a sheet over the terminals (the newest file pane, maximised or not) and the
 * terminals themselves, laid out as if no file were open: a file never takes a column, so it never resizes a terminal.
 */
export function sheetOf(tab: Arrangement): { sheet: PaneSlot | undefined; sheetMax: boolean; terminals: Arrangement } {
  const sheet = tab.panes.filter((pane) => pane.doc !== undefined).at(-1)
  const sheetMax = sheet !== undefined && tab.max === sheet.id
  const maxIsTerminal = tab.panes.some((pane) => pane.id === tab.max && pane.doc === undefined)
  return { sheet, sheetMax, terminals: { ...tab, panes: tab.panes.filter((pane) => pane.doc === undefined), max: maxIsTerminal ? tab.max : null } }
}
