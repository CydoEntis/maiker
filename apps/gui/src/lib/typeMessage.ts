import { abilitiesOf } from '@/features/workspace/model/agentAbilities'

/** Sent to the terminal around a message, so a multi-line message is one paste and not several Enters. */
export const PASTE_START = '\x1b[200~'
export const PASTE_END = '\x1b[201~'

/** How long a pasted message is given before its Enter is typed. */
export const PASTE_SUBMIT_GAP_MS = 150

/**
 * How long a typed command is given before its Enter. Sent together, Codex loses the Enter, and Claude Code takes it for
 * the path it is completing (`/export /some/path` stays typed in its box).
 */
export const COMMAND_SUBMIT_GAP_MS = 400

/** A whole message that is one of the agent's slash commands. */
const isSlashLine = (text: string): boolean => /^\/\S[^\n]*$/.test(text)

const after = (ms: number) => new Promise<void>((resolve) => { window.setTimeout(resolve, ms) })

/**
 * Types a message into an agent's terminal with `type`, the way that agent takes it: one paste, so a multi-line message
 * is one message, then Enter on its own, since an agent that is busy reads an Enter sent with the paste as part of it and
 * the message sits unsent in its box. The agent's own command is typed instead, as it reads only a typed slash as one.
 */
export async function typeMessage(type: (text: string) => Promise<void>, agent: string | undefined, text: string): Promise<void> {
  const command = isSlashLine(text)
  if (command && abilitiesOf(agent).slashCommands?.enterAfterPause !== true) {
    await type(`${text}\r`)
    return
  }
  await type(command ? text : `${PASTE_START}${text}${PASTE_END}`)
  await after(command ? COMMAND_SUBMIT_GAP_MS : PASTE_SUBMIT_GAP_MS)
  await type('\r')
}
