import { useId, useState } from 'react'
import '../dock.css'
import { messageWords, parseAttachmentMessage, type SentAttachment } from '../attachmentMessage'
import { agentLabel } from '@/features/workspace/model/session'
import type { QueuedItem } from '../useChatComposer'
import { useReducedMotion } from '@/features/workspace/components/motion'
import { useLeaving, withLeaving } from '@/lib/useLeaving'
import { SentAttachments } from './Attachments'
import { ChevronGlyph, ClockGlyph, EditGlyph, MoveUpGlyph, RemoveGlyph, SendNowGlyph } from './DockIcons'

type Props = {
  agent: string
  /** Oldest first: the one that is sent next leads. */
  queue: readonly QueuedItem[]
  /** Two or more queued messages show as the open numbered list instead of the stack. */
  open: boolean
  /** Opens or folds the numbered list; the chat folds the helpers list when this opens (one open at a time). */
  onOpenChange: (open: boolean) => void
  /** A message was opened to be read: the chat folds the helpers list. */
  onRead: () => void
  /** The helpers list is open: only one thing is open at a time, so no message is being read. */
  helpersOpen: boolean
  onRemove: (id: number) => void
  /** Takes the message out of the queue and puts its words and files back in the message box. */
  onEdit: (id: number) => void
  /** Sends a message into the turn that is running; absent while the agent asks something, or where the chat cannot send. */
  onSendNow?: ((id: number) => void) | undefined
  /** Send now goes into the running turn; otherwise the turn is stopped for it. */
  steers?: boolean | undefined
  /** Puts a message one place nearer the front. */
  onMoveUp?: ((id: number) => void) | undefined
  /** Removes every queued message. */
  onClear: () => void
  /** The messages being sent now: their button waits for the daemon's answer. */
  sendingNow?: ReadonlySet<number> | undefined
  /** A quiet line under the queue, for a session that stopped or failed with messages still waiting. */
  note?: string | null | undefined
}

type Message = { id: number; files: readonly SentAttachment[]; label: string }

/** How long a message that was sent or removed takes to slide out: `mxQueueOut` in dock.css. */
const QUEUE_EXIT_MS = 180

function messageOf(item: QueuedItem): Message {
  return { id: item.id, files: parseAttachmentMessage(item.text)?.files ?? [], label: messageWords(item.text) }
}

type ActionsProps = {
  id: number
  canMoveUp: boolean
  onRemove: (id: number) => void
  onEdit: (id: number) => void
  onMoveUp: ((id: number) => void) | undefined
}

/** What can be done to a message that is open: Edit, Move up and Remove, as outlined buttons. Send now is on its row. */
function Actions({ id, canMoveUp, onRemove, onEdit, onMoveUp }: ActionsProps) {
  return (
    <div className="mx-qd-actions">
      <button type="button" className="mx-dock-action" title="Take it back into the message box to change it" onClick={() => { onEdit(id) }}><EditGlyph />Edit</button>
      {canMoveUp && onMoveUp !== undefined && <button type="button" className="mx-dock-action" onClick={() => { onMoveUp(id) }}><MoveUpGlyph />Move up</button>}
      <span className="mx-spacer" />
      <button type="button" className="mx-dock-action is-remove" onClick={() => { onRemove(id) }}><RemoveGlyph />Remove</button>
    </div>
  )
}

type SendNowProps = {
  agent: string
  steers: boolean
  sending: boolean
  /** The id of what names the message, so the button says which one it sends. */
  names: string
  onSendNow: () => void
}

/** Send now, at the right of the message it sends. */
function SendNow({ agent, steers, sending, names, onSendNow }: SendNowProps) {
  return (
    <button type="button" className="mx-qd-send" disabled={sending} aria-describedby={names} title={steers ? `Send it to ${agentLabel(agent)} now, into the turn it is running` : `Send it to ${agentLabel(agent)} now, interrupting the step it is on`} onClick={onSendNow}><SendNowGlyph />Send now</button>
  )
}

/**
 * The messages waiting for the agent's turn to end, between the helpers line and the message box. One message is a
 * strip with a clock and "Queued"; two or more are a paper stack showing the first message and how many more; opened,
 * a numbered list with a hint and Clear all. A click on a message reads it whole, and only then do its actions show.
 * Only one message is read at a time; opening the list or the helpers folds the others (`open`, `onRead`). Send now is at
 * the right of each message shown. A message slides up as it joins and out as it is sent or removed; with motion reduced
 * it comes and goes in place.
 */
export function QueuedMessages({ agent, queue, open, onOpenChange, onRead, helpersOpen, onRemove, onEdit, onSendNow, steers = false, onMoveUp, onClear, sendingNow, note }: Props) {
  const [reading, setReading] = useState<number | null>(null)
  const names = useId()
  const leaving = useLeaving(queue, QUEUE_EXIT_MS, useReducedMotion())
  const messages = queue.map(messageOf)
  const first = messages[0]
  if (first === undefined) {
    // The last one is sent or removed: the card it was on slides out with it.
    const last = leaving.at(-1)
    if (last === undefined) return null
    return (
      <div className="mx-dock-queue is-leaving" aria-hidden="true" inert>
        <div className="mx-qd-card"><div className="mx-qd-row"><span className="mx-qd-single"><span className="mx-qd-tag"><ClockGlyph />Queued</span><span className="mx-qd-text">{messageOf(last.item).label}</span></span></div></div>
      </div>
    )
  }
  const many = messages.length > 1
  // The agent's daemon holds every one of them, so they go in whether or not this window stays open.
  const sentWhen = `Sent when ${agentLabel(agent)} finishes this turn, even if you close the window`
  const listOpen = many && open
  // A message that left the queue, or the stack folded, leaves nothing open to read.
  if (reading !== null && (!messages.some((message) => message.id === reading) || (many && !open) || helpersOpen)) setReading(null)
  const read = (id: number) => {
    if (reading === id) {
      setReading(null)
      return
    }
    setReading(id)
    onRead()
  }
  const actions = (message: Message, index: number) => (
    <Actions id={message.id} canMoveUp={index > 0} onRemove={onRemove} onEdit={onEdit} onMoveUp={onMoveUp} />
  )
  const nameOf = (id: number) => `${names}-${String(id)}`
  const sendNow = (message: Message) => onSendNow !== undefined && (
    <SendNow agent={agent} steers={steers} sending={sendingNow?.has(message.id) === true} names={nameOf(message.id)} onSendNow={() => { onSendNow(message.id) }} />
  )
  return (
    <div className="mx-dock-queue" role="region" aria-label="Queued messages">
      {!many && (
        <div className="mx-qd-card">
          <div className="mx-qd-row">
            <button type="button" className="mx-qd-single" aria-expanded={reading === first.id} title={reading === first.id ? 'Fold' : 'Read the whole message'} onClick={() => { read(first.id) }}>
              <span className="mx-qd-tag" title={sentWhen}><ClockGlyph />Queued</span>
              <span id={nameOf(first.id)} className={`mx-qd-text${reading === first.id ? ' is-read' : ''}`}>{first.label}</span>
              <span className={`mx-qd-chevron${reading === first.id ? ' is-read' : ''}`}><ChevronGlyph /></span>
            </button>
            {sendNow(first)}
          </div>
          {reading === first.id && (
            <div className="mx-qd-open">
              {first.files.length > 0 && <SentAttachments files={first.files} />}
              {actions(first, 0)}
            </div>
          )}
        </div>
      )}
      {many && !listOpen && (
        <div className="mx-qd-stack">
          <span className="mx-qd-paper is-far" aria-hidden="true" />
          <span className="mx-qd-paper is-near" aria-hidden="true" />
          <div className="mx-qd-top">
            <button type="button" className="mx-qd-top-open" aria-expanded="false" title="Show all queued messages" onClick={() => { onOpenChange(true) }}>
              <span className="mx-qd-tag" title={sentWhen}><ClockGlyph />{messages.length} queued</span>
              <span id={nameOf(first.id)} className="mx-qd-first">{first.label}</span>
              <span className="mx-qd-more">+{messages.length - 1}</span>
              <ChevronGlyph />
            </button>
            {sendNow(first)}
          </div>
        </div>
      )}
      {listOpen && (
        <div className="mx-qd-card">
          <button type="button" className="mx-qd-head" aria-expanded="true" title="Fold the queue" onClick={() => { onOpenChange(false) }}>
            <span className="mx-qd-tag" title={sentWhen}><ClockGlyph />{messages.length} queued</span>
            <span className="mx-qd-hint">Sent one at a time, in this order, when {agentLabel(agent)} finishes</span>
            <span className="mx-qd-chevron"><ChevronGlyph /></span>
          </button>
          <ol className="mx-qd-list" aria-label="Queue, in the order they are sent">
            {withLeaving(queue, leaving).map(({ item, leaving: gone }) => {
              const message = messageOf(item)
              if (gone) {
                return (
                  <li key={message.id} className="is-leaving" aria-hidden="true" inert>
                    <div className="mx-qd-row"><span className="mx-qd-item"><span className="mx-qd-n" /><span className="mx-qd-text">{message.label}</span></span></div>
                  </li>
                )
              }
              const index = messages.findIndex((shown) => shown.id === message.id)
              const on = reading === message.id
              return (
                <li key={message.id} className={on ? 'is-read' : undefined}>
                  <div className="mx-qd-row">
                    <button type="button" className="mx-qd-item" aria-expanded={on} title={on ? 'Fold' : 'Read the whole message'} onClick={() => { read(message.id) }}>
                      <span className={`mx-qd-n${index === 0 ? ' is-next' : ''}`}>{index + 1}</span>
                      <span id={nameOf(message.id)} className={`mx-qd-text${on ? ' is-read' : ''}${index === 0 || on ? ' is-strong' : ''}`}>{message.label}</span>
                      <span className={`mx-qd-chevron${on ? ' is-read' : ''}`}><ChevronGlyph /></span>
                    </button>
                    {sendNow(message)}
                  </div>
                  {on && (
                    <div className="mx-qd-open is-listed">
                      {message.files.length > 0 && <SentAttachments files={message.files} />}
                      {actions(message, index)}
                    </div>
                  )}
                </li>
              )
            })}
          </ol>
          <div className="mx-qd-foot"><button type="button" className="mx-qd-clear" onClick={onClear}>Clear all</button></div>
        </div>
      )}
      {note !== undefined && note !== null && <p className="mx-dock-note">{note}</p>}
    </div>
  )
}
