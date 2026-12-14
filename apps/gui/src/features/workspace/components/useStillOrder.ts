import { useState } from 'react'
import type { PriorityRow } from '../model/sidebarTree'

/**
 * The priority list in an order that holds still while `still`: a session whose state changes under the pointer would
 * otherwise slide out from under the click. While still, rows keep the places they had and a new session goes last; the
 * moment the pointer leaves, the list takes its true order.
 */
export function useStillOrder(rows: readonly PriorityRow[], still: boolean): readonly PriorityRow[] {
  const [kept, setKept] = useState<readonly string[]>([])
  const wanted = rows.map((row) => row.session.id)
  let shown = wanted
  if (still) {
    const present = new Set(wanted)
    const known = new Set(kept)
    shown = [...kept.filter((id) => present.has(id)), ...wanted.filter((id) => !known.has(id))]
  }
  // Adjusted while rendering, as it follows from the rows and the pointer: it settles in one more pass.
  if (shown.length !== kept.length || shown.some((id, at) => id !== kept[at])) setKept(shown)
  const byId = new Map(rows.map((row) => [row.session.id, row]))
  return shown.flatMap((id) => { const row = byId.get(id); return row === undefined ? [] : [row] })
}
