import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { costsOf, summarizeAway, type AwayRow, type Left } from './model/away'
import type { SessionView } from './model/session'

/** Where the window keeps when it was left, so opening the app again after a while counts as coming back. */
const LEFT_KEY = 'maiker.gui.away.v1'
const MS_PER_SECOND = 1000
const SECONDS_PER_MINUTE = 60

/** What the window shows on coming back: each agent's row, and how long you were gone in seconds. */
export type AwayShown = { rows: AwayRow[]; gone: number }

const nowSeconds = () => Math.floor(Date.now() / MS_PER_SECOND)

function readLeft(): Left | null {
  try {
    const stored: unknown = JSON.parse(localStorage.getItem(LEFT_KEY) ?? 'null')
    if (typeof stored !== 'object' || stored === null) return null
    const { at, costs } = stored as { at?: unknown; costs?: unknown }
    if (typeof at !== 'number' || !Array.isArray(costs)) return null
    const pairs = costs.filter((pair): pair is [string, number] => Array.isArray(pair) && typeof pair[0] === 'string' && typeof pair[1] === 'number')
    return { at, costs: new Map(pairs) }
  } catch (error) {
    console.warn('Ignoring an unreadable away record', error)
    return null
  }
}

function keepLeft(left: Left | null): void {
  if (left === null) localStorage.removeItem(LEFT_KEY)
  else localStorage.setItem(LEFT_KEY, JSON.stringify({ at: left.at, costs: [...left.costs] }))
}

const longEnough = (gone: number, minutes: number) => minutes > 0 && gone >= minutes * SECONDS_PER_MINUTE

/**
 * While you were away (MAITTY-691): the window counts as left when it goes to the background or is hidden (and when it closes),
 * and as back when it is in front again. Back after `minutes` or more (0: never), it shows what each agent did meanwhile. When the
 * app was closed, its next start is the coming back, shown once the sessions are listed.
 */
export function useAwaySummary(sessions: readonly SessionView[], minutes: number, listed: boolean) {
  const left = useRef<Left | null>(null)
  const current = useRef(sessions)
  useEffect(() => { current.current = sessions })
  const [shown, setShown] = useState<AwayShown | null>(null)
  // Left as the app closed: read once, as it starts.
  const [start, setStart] = useState<{ left: Left; gone: number } | null>(() => {
    const stored = readLeft()
    return stored === null ? null : { left: stored, gone: nowSeconds() - stored.at }
  })

  const leave = useCallback(() => {
    if (left.current !== null) return
    left.current = { at: nowSeconds(), costs: costsOf(current.current) }
    keepLeft(left.current)
  }, [])

  const back = useCallback(() => {
    const from = left.current
    left.current = null
    keepLeft(null)
    if (from === null) return
    const gone = nowSeconds() - from.at
    if (!longEnough(gone, minutes)) return
    const rows = summarizeAway(from, current.current)
    if (rows.length > 0) setShown({ rows, gone })
  }, [minutes])

  useEffect(() => {
    const onVisibility = () => { if (document.visibilityState === 'hidden') leave(); else if (document.hasFocus()) back() }
    window.addEventListener('blur', leave)
    window.addEventListener('pagehide', leave)
    window.addEventListener('focus', back)
    document.addEventListener('visibilitychange', onVisibility)
    return () => {
      window.removeEventListener('blur', leave)
      window.removeEventListener('pagehide', leave)
      window.removeEventListener('focus', back)
      document.removeEventListener('visibilitychange', onVisibility)
    }
  }, [leave, back])

  const fromStart = useMemo<AwayShown | null>(() => {
    if (start === null || !listed || !longEnough(start.gone, minutes)) return null
    const rows = summarizeAway(start.left, sessions)
    return rows.length > 0 ? { rows, gone: start.gone } : null
  }, [start, listed, minutes, sessions])

  const close = useCallback(() => {
    setShown(null)
    setStart(null)
    if (left.current === null) keepLeft(null)
  }, [])

  return { shown: shown ?? fromStart, close }
}
