import { percentOf } from './downloadEta'
import type { ServiceNotice } from './serviceNotice'
import type { UpdaterState } from './useUpdater'

/** An app update that needs the person: found, coming down, waiting for a restart, or failed while they updated. */
export type Offer = Exclude<UpdaterState, { status: 'idle' | 'checking' | 'current' }>

export function offerOf(state: UpdaterState, skipped: string | null): Offer | null {
  if (state.status === 'available') return state.version === skipped ? null : state
  // A failed check is not something you started, so it gets no button; Settings still says so.
  if (state.status === 'failed') return state.during === 'update' ? state : null
  if (state.status === 'downloading' || state.status === 'ready') return state
  return null
}

export const vee = (version: string) => `v${version.replace(/^v/, '')}`

/** What the button says, as its name and tooltip. */
export function updateButtonLabel(offer: Offer | null, service: ServiceNotice | null): string {
  if (offer === null) return 'Finish updating: the service is still on the older version'
  switch (offer.status) {
    case 'available': return `Update to ${offer.version}`
    case 'downloading': {
      const percent = percentOf(offer.progress)
      return percent === null ? `Downloading ${offer.version}…` : `Downloading ${offer.version}, ${String(percent)}%`
    }
    case 'ready': return `Restart to update to ${offer.version}`
    case 'failed': return service === null ? 'The update failed' : 'The update failed, and the service is still on the older version'
  }
}
