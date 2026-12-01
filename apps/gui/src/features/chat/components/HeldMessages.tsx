import '../dock.css'
import { agentLabel } from '@/features/workspace/model/session'
import { messageWords } from '../attachmentMessage'
import type { QueuedItem } from '../useChatComposer'
import { EditGlyph, RemoveGlyph, SendNowGlyph } from './DockIcons'

type Props = {
  agent: string
  /** The messages whose agent stopped before they went, oldest first. */
  held: readonly QueuedItem[]
  /** Sends one as a new message. */
  onSend: (id: number) => void
  onEdit: (id: number) => void
  onRemove: (id: number) => void
  /** Why none can be sent now, or `null`. */
  disabledReason: string | null
}

/** Messages that waited for an agent that stopped. They go only when the person sends them. */
export function HeldMessages({ agent, held, onSend, onEdit, onRemove, disabledReason }: Props) {
  if (held.length === 0) return null
  return (
    <div className="mx-dock-queue" role="region" aria-label="Messages not sent">
      <div className="mx-qd-card">
        <p className="mx-held-head">{agentLabel(agent)} stopped before {held.length === 1 ? 'this message' : 'these messages'} went. Nothing is sent until you send it.</p>
        <ol className="mx-qd-list" aria-label="Not sent, oldest first">
          {held.map((message) => {
            const words = messageWords(message.text)
            return (
              <li key={message.id} className="mx-held">
                <span className="mx-held-text" title={words}>{words}</span>
                <button type="button" className="mx-dock-action" disabled={disabledReason !== null} title={disabledReason ?? `Send it to ${agentLabel(agent)}`} onClick={() => { onSend(message.id) }}><SendNowGlyph />Send</button>
                <button type="button" className="mx-dock-action" title="Take it back into the message box to change it" onClick={() => { onEdit(message.id) }}><EditGlyph />Edit</button>
                <button type="button" className="mx-dock-action is-remove" aria-label={`Remove: ${words}`} title="Remove" onClick={() => { onRemove(message.id) }}><RemoveGlyph /></button>
              </li>
            )
          })}
        </ol>
      </div>
    </div>
  )
}
