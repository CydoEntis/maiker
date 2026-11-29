/**
 * Which sessions are chats and which are terminals. A session is one or the other for its whole life (ADR 0020): the
 * app-wide setting (Settings › Open sessions in) decides what a new one is, never how an open one is shown.
 */

import type { Conversation } from '@/data/preview'
import { isChatSession } from './chatSession'

export type PaneView = 'terminal' | 'chat'
export type ChatAgent = 'claude' | 'codex' | 'gemini'

export const CHAT_AGENTS: readonly ChatAgent[] = ['claude', 'codex', 'gemini']

/** The agents the daemon can also run as a structured chat with no terminal (`startChatSession`); the rest run over ACP. */
export type StructuredAgent = Exclude<ChatAgent, 'gemini'>

/** The daemon conversation that carries a session's structured events. */
export type ChatLink = {
  /** The conversation's key: its number on this computer, or another machine's number kept apart from it (`api/conversationKey.ts`). */
  readonly conversation: number
  readonly generation: number
  /**
   * The conversation follows an agent the user started in the terminal (ADR 0003): the chat shows what
   * it did, but sending, answering and interrupting happen in the terminal.
   */
  readonly readOnly?: boolean
  /** The agent runs over ACP (ADR 0020): its model and permissions are its own settings, so the chat offers no picker for them. */
  readonly acp?: boolean
  /** The machine the agent runs on, so attachments are sent there; absent for this computer. */
  readonly machine?: string | null
  /** The daemon's report that the agent takes a message into a running turn; absent when it made none. */
  readonly steers?: boolean
  /** Its agent is not up yet: asleep since a service restart until it is opened, or starting again on its own session. */
  readonly waking?: boolean
  /** Its agent is not running and nothing will start it by itself: a message starts it again first. */
  readonly stopped?: boolean
}

/** How a session's pane is drawn. A chat names its agent as the daemon does: over ACP that may be any agent at all. */
export type ShownAs =
  | { readonly view: 'chat'; readonly agent: string; readonly link: ChatLink }
  | { readonly view: 'terminal' }

const AS_TERMINAL: ShownAs = { view: 'terminal' }

export function chatAgentOf(agent: string | null | undefined): ChatAgent | null {
  const name = agent?.trim().toLowerCase()
  return CHAT_AGENTS.find((candidate) => candidate === name) ?? null
}

/**
 * A conversation the daemon runs is a chat. Everything else is a terminal, an agent started in one included: what it draws
 * only there (an update menu, a sign-in, a trust question) never reaches a chat read from its hooks.
 */
export function shownAs({ conversation }: { conversation: Pick<Conversation, 'kind' | 'execution' | 'chat' | 'agent'> }): ShownAs {
  return isChatSession(conversation) && conversation.chat !== undefined
    ? { view: 'chat', agent: conversation.agent ?? '', link: conversation.chat }
    : AS_TERMINAL
}
