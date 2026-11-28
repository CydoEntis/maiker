import { useSyncExternalStore } from 'react'
import { isWindowShown, subscribeWindowActivity } from './window-activity'

export const CLOCK_TICK_MS = 1000

/**
 * One shared second clock for every piece of text that shows a time. Only the components that
 * show one subscribe, so a tick re-renders them and not the window around them. It runs while
 * something is subscribed and the window is in front.
 */
const listeners = new Set<() => void>()
let current = Date.now()
let timer: ReturnType<typeof setInterval> | undefined
let unsubscribeWindow: (() => void) | undefined

function tick() {
  current = Date.now()
  for (const listener of listeners) listener()
}

function syncTimer() {
  const shouldRun = listeners.size > 0 && isWindowShown()
  if (shouldRun && timer === undefined) {
    // Coming back to the front, the stale minutes catch up at once rather than a second later.
    tick()
    timer = setInterval(tick, CLOCK_TICK_MS)
  }
  if (!shouldRun && timer !== undefined) {
    clearInterval(timer)
    timer = undefined
  }
}

function subscribe(listener: () => void): () => void {
  if (listeners.size === 0) current = Date.now()
  listeners.add(listener)
  unsubscribeWindow ??= subscribeWindowActivity(syncTimer)
  syncTimer()
  return () => {
    listeners.delete(listener)
    syncTimer()
    if (listeners.size === 0) {
      unsubscribeWindow?.()
      unsubscribeWindow = undefined
    }
  }
}

function now(): number {
  return current
}

const MINUTE_MS = 60_000

function minute(): number {
  return Math.floor(current / MINUTE_MS) * MINUTE_MS
}

/** The time, to the minute: for text no finer than that, which then renders only once a minute. */
export function useMinute(): number {
  return useSyncExternalStore(subscribe, minute, minute)
}

/** The time, to the second, for text such as "0:42" or "4m". */
export function useNow(): number {
  return useSyncExternalStore(subscribe, now, now)
}
