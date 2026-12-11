import { useSyncExternalStore } from 'react'

/** The Markdown file outside any project that the window is showing; `key` tells one request from the next. */
export type OutsideDocument = { path: string; line?: number; key: number }

let shown: OutsideDocument | null = null
let asked = 0
const watchers = new Set<() => void>()

function set(next: OutsideDocument | null): void {
  shown = next
  for (const watcher of watchers) watcher()
}

export function showOutsideDocument(path: string, line?: number): void {
  asked += 1
  set({ path, key: asked, ...(line === undefined ? {} : { line }) })
}

export function closeOutsideDocument(): void {
  set(null)
}

function watch(watcher: () => void): () => void {
  watchers.add(watcher)
  return () => { watchers.delete(watcher) }
}

export function useOutsideDocument(): OutsideDocument | null {
  return useSyncExternalStore(watch, () => shown)
}
