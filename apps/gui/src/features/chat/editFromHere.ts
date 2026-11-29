import type { TurnSpan } from '@/features/inspect/turnRange'
import { parseAttachmentMessage } from './attachmentMessage'
import type { ForkPoint } from '@/api/daemon'
import type { ChatEvent, MessageEvent, TurnEvent } from './chatEvents'
import { agentLabel } from '@/features/workspace/model/session'

/** Where a chat's files can be restored from: the pane whose checkout holds them, or why they cannot be. */
export type RewindPlace = { readonly term: number } | { readonly refusal: string }

/** One action on a sent message: `disabled` says why it cannot be used now, or is null when it can. */
export type MessageOffer = {
  readonly disabled: string | null
  readonly pick: (message: Pick<MessageEvent, 'id' | 'text' | 'turnId'>) => void
}

/** What a sent message's menu offers; null where the chat does not have it. */
export type MessageActions = { readonly edit: MessageOffer | null; readonly fork: MessageOffer | null }

/**
 * Where a chat's agent can copy its conversation up to a message, and what a copy opens as: `fork` a chat beside this
 * one, `rewind` one in its place (null where the agent's conversation stays as it is).
 */
export type ForkPlace = {
  readonly fork: (conversation: number, at: ForkPoint) => Promise<void>
  readonly rewind: ((conversation: number, at: ForkPoint) => Promise<void>) | null
}

/** A sent message as the agent's own record finds it: its words, told from later ones that are the same by their count. */
export function forkPointOf(events: readonly ChatEvent[], message: Pick<MessageEvent, 'id' | 'text'>): ForkPoint {
  const said = events.filter((event): event is MessageEvent => event.kind === 'message' && event.role === 'user')
  const at = said.findIndex((event) => event.id === message.id)
  return { text: message.text, sameAfter: said.slice(at + 1).filter((event) => event.text.trim() === message.text.trim()).length }
}

/** How many messages the person sent from this one on, itself included. */
export function saidFrom(events: readonly ChatEvent[], messageId: string): number {
  const said = events.filter((event) => event.kind === 'message' && event.role === 'user')
  return said.length - said.findIndex((event) => event.id === messageId)
}

const SNIPPET_MAX = 80
const NOTE_START = '[Note: I restored the files to how they were before my earlier message "'
const NOTE_END = '"; anything changed after it is undone.]'
/** Characters that are not text; a lone half of a surrogate pair is one, and the daemon's JSON refuses it. */
const NOT_TEXT = /\p{C}/gu

/** A sent message without the note a restore put in front of it, so neither the bubble nor a later edit repeats it. */
export function stripRestoreNote(message: string): string {
  if (!message.startsWith(NOTE_START)) return message
  const end = message.indexOf(`${NOTE_END}\n`)
  return end < 0 ? message : message.slice(end + NOTE_END.length).replace(/^\n+/, '')
}

/**
 * The message as sent: the note, when there is one, as its first line. A message of attachments alone keeps a blank
 * line between, as the attachment block needs to be read as one.
 */
export function withRestoreNote(note: string | null, message: string): string {
  if (note === null) return message
  return `${note}${parseAttachmentMessage(message)?.text === '' ? '\n\n' : '\n'}${message}`
}

/**
 * The line the next message starts with, telling the agent its files were put back. One line, whatever the message
 * held: the agent's own conversation is not rewound, so this is how it learns the files no longer match it.
 */
export function restoreNote(message: string): string {
  const said = stripRestoreNote(message)
  const words = Array.from((parseAttachmentMessage(said)?.text ?? said).replace(/\s+/g, ' ').replace(NOT_TEXT, '').trim())
  const snippet = words.length > SNIPPET_MAX ? `${words.slice(0, SNIPPET_MAX).join('')}…` : words.join('')
  return `${NOTE_START}${snippet}${NOTE_END}`
}

/** When the turn a message started ran, by the daemon's clock; null while it runs or when the times are not the daemon's. */
export function turnSpanOf(events: readonly ChatEvent[], turnId: string): TurnSpan | null {
  const turn = events.find((event): event is TurnEvent => event.kind === 'turn' && event.turnId === turnId)
  return turn?.timed === true ? { startedAtMs: turn.startedAtMs, endedAtMs: turn.endedAtMs } : null
}

/** The confirm's words (`rewound`: how many of the person's messages a rewound conversation loses): how many files change, that what is there now is kept, and what happens to the box. */
export function confirmBody(count: number, agent: string, hasDraft: boolean, rewound: number | null = null): string {
  const files = count === 1 ? '1 file changes' : `${String(count)} files change`
  const change = count === 0
    ? 'No files change: they already match how they were before this message.'
    : `${files} back to how ${count === 1 ? 'it was' : 'they were'} before this message. What is there now is kept as a "before a restore" snapshot.`
  const box = hasDraft ? ' The message goes in the box above what you have typed.' : ' The message goes back in the box.'
  if (rewound !== null) {
    const dropped = rewound === 1 ? 'this message and its reply leave' : `${String(rewound)} messages and their replies leave`
    return `${change}${box} ${agentLabel(agent)}'s conversation goes back too: ${dropped} this chat. The chat as it is now stays in Recent sessions.`
  }
  return `${change}${box} ${agentLabel(agent)}'s conversation is not rewound; your next message tells it the files were restored.`
}
