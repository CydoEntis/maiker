/**
 * The first message a chat was started with, kept per session until its history has it.
 */
import { useSyncExternalStore } from 'react'

const heldMessages = new Map<string, string>()
const listeners = new Set<() => void>()

const notify = () => { for (const listener of listeners) listener() }
const subscribe = (listener: () => void) => {
  listeners.add(listener)
  return () => { listeners.delete(listener) }
}

/**
 * A first message the start sends itself, straight to the daemon: the chat shows it as held from its first frame, the way
 * the New session draft showed it, and never sends it again. It goes once the history has it, or with
 * `releaseFirstMessage` when the send fails.
 */
export function holdFirstMessage(sessionId: string, text: string): void {
  heldMessages.set(sessionId, text)
  notify()
}

export function heldFirstMessage(sessionId: string): string | null {
  return heldMessages.get(sessionId) ?? null
}

export function releaseFirstMessage(sessionId: string): void {
  if (heldMessages.delete(sessionId)) notify()
}

/** The message held for a session, kept up to date as it is held and released; null when none or no session. */
export function useHeldFirstMessage(sessionId: string | undefined): string | null {
  return useSyncExternalStore(subscribe, () => (sessionId === undefined ? null : heldMessages.get(sessionId) ?? null), () => null)
}

/** For tests. */
export function forgetFirstMessages(): void {
  heldMessages.clear()
  notify()
}
