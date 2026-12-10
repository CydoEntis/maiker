/**
 * Which sessions are chats and which are terminals. A session is one or the other for its whole life (ADR 0020): the
 * app-wide setting (Settings › Open sessions in) decides what a new one is, never how an open one is shown.
 */

export type ChatAgent = 'claude' | 'codex' | 'gemini'

export const CHAT_AGENTS: readonly ChatAgent[] = ['claude', 'codex', 'gemini']

/** The agents the daemon can also run as a structured chat with no terminal (`startChatSession`); the rest run over ACP. */
export type StructuredAgent = Exclude<ChatAgent, 'gemini'>

export function chatAgentOf(agent: string | null | undefined): ChatAgent | null {
  const name = agent?.trim().toLowerCase()
  return CHAT_AGENTS.find((candidate) => candidate === name) ?? null
}
