import { IconButton } from '@/components/ui/icon-button'
import { StatusIcon } from '@/components/ui/status-icon'
import { Icon } from '@/features/workspace/components/glyphs'
import { updateButtonLabel, type Offer } from './updateOffer'
import type { ServiceNotice } from './serviceNotice'

/** The running light in the button while the update downloads: the live box's own size. */
const LIGHT_SIZE_PX = 12

/**
 * The sidebar foot's update button, beside Settings: a download arrow with an accent dot while an update waits, a running
 * light while it comes down, a restart arrow once it needs one. It opens the update window, which says what is ready and
 * does the next step. With nothing waiting it draws nothing.
 */
export function UpdateButton({ offer, service, large = false, onOpen }: { offer: Offer | null; service: ServiceNotice | null; large?: boolean; onOpen: () => void }) {
  if (offer === null && service === null) return null
  const label = updateButtonLabel(offer, service)
  const icon = offer?.status === 'downloading'
    ? <StatusIcon status="working" size={LIGHT_SIZE_PX} />
    : offer?.status === 'ready' || offer === null ? <Icon name="restart" /> : <Icon name="download" />
  return (
    <IconButton large={large} label={label} className={`mx-update-button${offer?.status === 'failed' ? ' is-failed' : ''}`} onClick={onOpen}>
      {icon}
      {offer?.status !== 'downloading' && <span className="mx-update-dot" aria-hidden="true" />}
    </IconButton>
  )
}
