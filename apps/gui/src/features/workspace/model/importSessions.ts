import { useEffect, useState } from 'react'
import { importableChats, type ImportableChat } from '@/api/daemon'
import { LOCAL_MACHINE } from '@/api/machines'
import { DEFAULT_PICK } from '@/features/agents/agentChoice'
import { resumeWords } from './moveToWorktree'
import { resumableAgent } from './recentSessions'
import type { NewChatRequest } from './startRequest'

/** A conversation used this recently may still be open in another tool: it is offered unticked, with a word about it. */
export const OPEN_ELSEWHERE_SECONDS = 120
/** Conversations used within this long (a week) are ticked to start with; older ones are listed for the person to pick. */
export const RECENT_SECONDS = 604_800

export type ImportRead = { kind: 'loading' } | { kind: 'listed'; list: readonly ImportableChat[] } | { kind: 'older' } | { kind: 'failed' }

/** The key a session is ticked by: an agent's own id is only unique within that agent. */
export function importKey(chat: ImportableChat): string {
  return `${chat.agent}:${chat.saved.id}`
}

/** What a saved conversation is called: the name its agent gave it, else the first thing typed in it. */
export function savedName(saved: ImportableChat['saved']): string {
  return saved.title?.trim() ? saved.title : saved.first_message
}

/** Whether `chat` was written to so lately that its agent may still be running it in another tool. */
export function maybeOpenElsewhere(chat: ImportableChat, now: number): boolean {
  return now - chat.saved.last_active < OPEN_ELSEWHERE_SECONDS
}

/**
 * Only what can be resumed here: an agent this app knows how to resume, with an id the shared rule lets onto a command
 * line. A newer service may list another agent; it is left out rather than offered and refused.
 */
export function bringable(list: readonly ImportableChat[]): ImportableChat[] {
  return list.filter((chat) => {
    const agent = resumableAgent(chat.agent)
    return agent !== null && resumeWords(agent, chat.saved.id) !== null
  })
}

/**
 * The start that brings `chat` in: a terminal in its folder running its agent's own resume, under the name its agent
 * gave it. Null for one that cannot be resumed here (`bringable` leaves those out).
 */
export function importStart(chat: ImportableChat): NewChatRequest | null {
  const agent = resumableAgent(chat.agent)
  if (agent === null) return null
  return { folder: chat.folder, agent, model: DEFAULT_PICK, reasoning: DEFAULT_PICK, mode: 'default', message: '', branch: null, machine: LOCAL_MACHINE, machineName: 'This computer', resume: chat.saved.id, name: savedName(chat.saved), lastActive: chat.saved.last_active }
}

/** The sessions ticked when the list opens: the recent ones, but none that may still be open elsewhere. */
export function tickedAtFirst(chats: readonly ImportableChat[], now: number): ReadonlySet<string> {
  return new Set(chats.filter((chat) => now - chat.saved.last_active < RECENT_SECONDS && !maybeOpenElsewhere(chat, now)).map(importKey))
}

/** The sessions to bring in, read once off the UI thread when the window opens. */
export function useImportableSessions(): ImportRead {
  const [read, setRead] = useState<ImportRead>({ kind: 'loading' })
  useEffect(() => {
    const stop = new AbortController()
    void (async () => {
      try {
        const list = await importableChats()
        if (!stop.signal.aborted) setRead(list === null ? { kind: 'older' } : { kind: 'listed', list: bringable(list) })
      } catch (error) {
        if (!stop.signal.aborted) setRead({ kind: 'failed' })
        console.warn('Could not read the sessions to bring in', error)
      }
    })()
    return () => { stop.abort() }
  }, [])
  return read
}
