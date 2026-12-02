import { useEffect, useState } from 'react'

/** An item that left its list, and the place it had there. */
export type Leaving<T> = { readonly item: T; readonly at: number }

/**
 * The items that just left `items`, kept for `exitMs` at the place they held so they can animate out instead of
 * vanishing. `items` must keep its identity between renders while it is unchanged (a memoised list). With `reduced`
 * nothing is kept: an item goes at once.
 */
export function useLeaving<T extends { readonly id: string | number }>(items: readonly T[], exitMs: number, reduced = false): readonly Leaving<T>[] {
  const [seen, setSeen] = useState(items)
  const [leaving, setLeaving] = useState<readonly Leaving<T>[]>([])
  if (seen !== items) {
    const kept = new Set(items.map((item) => item.id))
    const gone = reduced ? [] : seen.flatMap((item, at) => (kept.has(item.id) ? [] : [{ item, at }]))
    setSeen(items)
    const still = leaving.filter((entry) => !kept.has(entry.item.id))
    if (gone.length > 0 || still.length !== leaving.length) setLeaving([...still, ...gone])
  }
  useEffect(() => {
    if (leaving.length === 0) return undefined
    const timer = window.setTimeout(() => { setLeaving([]) }, exitMs)
    return () => { window.clearTimeout(timer) }
  }, [leaving, exitMs])
  return leaving
}

/** `items` with the leaving ones put back at the places they held, each marked. */
export function withLeaving<T>(items: readonly T[], leaving: readonly Leaving<T>[]): { item: T; leaving: boolean }[] {
  const rows = items.map((item) => ({ item, leaving: false }))
  for (const entry of leaving) rows.splice(Math.min(entry.at, rows.length), 0, { item: entry.item, leaving: true })
  return rows
}
