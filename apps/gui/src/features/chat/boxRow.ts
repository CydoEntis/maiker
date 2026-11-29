import { chatAgentOf } from '@/features/workspace/model/chatView'
import { agentLabel } from '@/features/workspace/model/session'
import { modeLabel, modeShortLabel, START_MODE } from './chatMeta'

/**
 * The words beside the chat box's shield. The mode an agent starts in needs none: the shield alone stands for it, so
 * the row only speaks up when the session was moved off it. A mode the agent has not said yet shows no words either.
 */
export function permissionWords(agent: string, modeKey: string | null | undefined, label: string | null): string | null {
  if (label === null) return null
  const known = chatAgentOf(agent)
  if (known === null) return modeShortLabel(label)
  const usual = modeKey == null ? label === modeLabel(START_MODE[known]) : modeKey === START_MODE[known]
  return usual ? null : modeShortLabel(label)
}

/** Why the model and reasoning level cannot be changed while the agent works; null when it is not working. */
export function workingLock(agent: string, working: boolean): string | null {
  return working ? `You can change this when ${agentLabel(agent)} finishes, or after you stop it (Esc).` : null
}

/**
 * Whether the folder, branch and sync chips sit under the chat box: only for a session that has run nothing yet (a
 * draft is one), where they still choose or change where the work happens. Once it has run, the place is fixed and is
 * said by the pane header and the sidebar's hover card instead.
 */
export function placeChipsShown(place: { readonly picking?: unknown } | undefined, ran: boolean): boolean {
  if (place === undefined) return false
  return place.picking !== undefined || !ran
}
