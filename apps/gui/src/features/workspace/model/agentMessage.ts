import { sendTerminalInput } from '@/api/daemon'
import { typeMessage } from '@/lib/typeMessage'
import { agentLabel, type SessionView } from './session'

/** The agent's name as a button says it: `claude` is Claude; a program not known by name gets a capital. */
export function agentName(process: string): string {
  const known = agentLabel(process)
  return known !== process ? known : process.charAt(0).toUpperCase() + process.slice(1)
}

/**
 * Whether an agent runs in the session to take a message from outside its box. A shell or another
 * program would run the text as a command.
 */
export function takesAgentMessages(session: Pick<SessionView, 'conversation' | 'ended'>): boolean {
  return Boolean(session.conversation.agent) && !session.ended
}

/**
 * Sends the session's agent a message from outside its terminal (a comment on a diff line): it is pasted in and entered.
 * An agent that is asking something is not typed into: the text would answer its question.
 */
export async function sendAgentMessage(session: SessionView, text: string): Promise<void> {
  if (!takesAgentMessages(session)) throw new Error('No agent runs here to send this to.')
  if (session.status === 'needs') throw new Error(`${agentName(session.process)} is asking something. Answer it first.`)
  const pane = { id: session.id, generation: session.conversation.generation ?? 0 }
  await typeMessage((typed) => sendTerminalInput(pane, typed), session.process, text)
}

const COMMIT_SUBJECT_MAX = 72

/** A first commit message for the session's changes: its name, else the first line of what the agent was last asked. */
export function suggestedCommitMessage(session: Pick<SessionView, 'name' | 'lastPrompt'>): string {
  const line = (session.name ?? session.lastPrompt.split('\n')[0] ?? '').trim()
  return line.length > COMMIT_SUBJECT_MAX ? `${line.slice(0, COMMIT_SUBJECT_MAX - 1).trimEnd()}…` : line
}
