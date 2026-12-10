import type { ChatAgent } from '@/features/workspace/model/chatView'
import { modelLabel } from '@/features/agents/chatMeta'

export const AGENT_LABEL: Readonly<Record<ChatAgent, string>> = { claude: 'Claude', codex: 'Codex', gemini: 'Gemini' }

/** "Sonnet 5.5" from the agent's own words for its model. */
function titleCase(text: string): string {
  return text.replace(/\b[a-z]/g, (letter) => letter.toUpperCase())
}

/** The model as words (`Sonnet 5.5`) from what the agent said; null when it said none. */
export function modelWords(current: string | null): string | null {
  const said = modelLabel(current === '' ? null : current)
  return said === null ? null : titleCase(said)
}
