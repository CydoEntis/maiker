/**
 * What the update window says about a service left on an older release. `ServiceBehindNotice` decides it (it owns the
 * status poll, the idle restart and the confirm); the window and the sidebar's update button only show it, so the
 * decision stays in one place.
 */
import { useSyncExternalStore } from 'react'

export type ServiceNotice = {
  /** The release the service still runs. */
  version: string
  /** Its sessions are saved, so a restart brings them back. */
  canRestart: boolean
  /** It restarts by itself once no chat is busy. */
  waitingForIdle: boolean
  /** The title of a session the restart is waiting for, when one is known. */
  waitingOn?: string | undefined
}

let current: ServiceNotice | null = null
let askRestart: (() => void) | null = null
const listeners = new Set<() => void>()

/** Hears each change of what is said. */
export function subscribeServiceNotice(listener: () => void): () => void {
  listeners.add(listener)
  return () => { listeners.delete(listener) }
}

/** What is said now, outside React. */
export const serviceNoticeNow = (): ServiceNotice | null => current

const same = (a: ServiceNotice | null, b: ServiceNotice | null) =>
  a === b || (a !== null && b !== null && a.version === b.version && a.canRestart === b.canRestart && a.waitingForIdle === b.waitingForIdle && a.waitingOn === b.waitingOn)

/** Sets what is said (null: nothing to say) and what Finish now opens. */
export function publishServiceNotice(notice: ServiceNotice | null, onAskRestart: (() => void) | null): void {
  askRestart = onAskRestart
  if (same(current, notice)) return
  current = notice
  for (const listener of listeners) listener()
}

export function useServiceNotice(): ServiceNotice | null {
  return useSyncExternalStore(subscribeServiceNotice, serviceNoticeNow)
}

/** Opens the service's restart confirm, which says what a restart does before it runs. */
export function askServiceRestart(): void {
  askRestart?.()
}
