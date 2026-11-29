import { useId } from 'react'
import { MoreHorizontal } from 'lucide-react'
import { DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuTrigger } from '@/components/ui/dropdown-menu'
import type { MessageEvent } from '../chatEvents'
import type { MessageActions, MessageOffer } from '../editFromHere'

/** The actions on a message the person sent, each greyed with its reason when it cannot be used now. */
export function MessageMenu({ message, actions }: { message: MessageEvent; actions: MessageActions }) {
  return (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <button type="button" className="mx-msg-menu" aria-label="Message actions" title="Message actions">
          <MoreHorizontal className="size-[15px]" aria-hidden="true" />
        </button>
      </DropdownMenuTrigger>
      {/* Mounted in the window root, as the permission menu is, so it reads the theme's colours. */}
      <DropdownMenuContent align="end" container={document.querySelector<HTMLElement>('.mx-app')} className="mx-msg-menu-list text-fg">
        {actions.edit !== null && <Offer label="Edit from here" offer={actions.edit} message={message} />}
        {actions.fork !== null && <Offer label="Fork from here" offer={actions.fork} message={message} />}
      </DropdownMenuContent>
    </DropdownMenu>
  )
}

function Offer({ label, offer: { disabled, pick }, message }: { label: string; offer: MessageOffer; message: MessageEvent }) {
  const why = useId()
  return (
    <>
      <DropdownMenuItem disabled={disabled !== null} {...(disabled === null ? {} : { 'aria-describedby': why })} onSelect={() => { pick(message) }}>{label}</DropdownMenuItem>
      {disabled !== null && <p id={why} className="mx-msg-menu-why">{disabled}</p>}
    </>
  )
}
