import { useSyncExternalStore } from 'react'

/**
 * The New session draft that was left without being started, kept in memory for this app run only. Leaving the page
 * (picking another session) keeps it: the sidebar lists it as a draft row, and the row, or the New session key, brings
 * the page back with its text and project. Esc, the close button, the row's × and a start empty it. An empty draft is
 * never kept.
 */
export type SessionDraft = {
  readonly text: string
  /** The machine and project the draft was aimed at; the folder is '' until one is picked. */
  readonly machine: number
  readonly folder: string
}

const NONE: SessionDraft = { text: '', machine: 0, folder: '' }
let draft: SessionDraft = NONE
const listeners = new Set<() => void>()

function set(next: SessionDraft): void {
  if (next.text === draft.text && next.machine === draft.machine && next.folder === draft.folder) return
  draft = next
  listeners.forEach((listen) => { listen() })
}

/** Keeps `text` as the draft; whitespace alone is nothing, so it clears the text (the place stays for the next words). */
export function parkDraft(text: string): void {
  set({ ...draft, text: text.trim() === '' ? '' : text })
}

/** Notes where the draft is aimed. It shows only while the draft has text. */
export function parkPlace(machine: number, folder: string): void {
  set({ ...draft, machine, folder })
}

export function parkedDraft(): string {
  return draft.text
}

export function discardDraft(): void {
  set(NONE)
}

const subscribe = (listen: () => void): (() => void) => {
  listeners.add(listen)
  return () => { listeners.delete(listen) }
}

/** The draft as it stands now, or null when there is none; the window redraws when it changes. */
export function useSessionDraft(): SessionDraft | null {
  const now = useSyncExternalStore(subscribe, () => draft)
  return now.text === '' ? null : now
}
