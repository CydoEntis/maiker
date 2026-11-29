import type { ChatAgent } from '@/features/workspace/model/chatView'
import { DEFAULT_PICK, type ModelOption } from './agentChoice'
import { agentLabel } from '@/features/workspace/model/session'
import { modelLabel } from './chatMeta'

export const AGENT_LABEL: Readonly<Record<ChatAgent, string>> = { claude: 'Claude', codex: 'Codex', gemini: 'Gemini' }

/** "Sonnet 5.5" from the agent's own words for its model. */
function titleCase(text: string): string {
  return text.replace(/\b[a-z]/g, (letter) => letter.toUpperCase())
}

/**
 * The model the message box names: the one picked, else the one the agent's own file says it runs,
 * else just the agent, so it never claims a model the chat is not using.
 */
export function modelName(agent: string, picked: ModelOption | undefined, current: string | null): string {
  if (picked !== undefined && picked.id !== DEFAULT_PICK) return `${agentLabel(agent)} ${picked.label}`
  const said = modelWords(current)
  return said === null ? agentLabel(agent) : `${agentLabel(agent)} ${said}`
}

/** The model as words (`Sonnet 5.5`) from what the agent said; null when it said none. */
export function modelWords(current: string | null): string | null {
  const said = modelLabel(current === '' ? null : current)
  return said === null ? null : titleCase(said)
}
