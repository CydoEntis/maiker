import { APP_NAME } from '@/brand'
import { Button } from '@/components/ui/button'
import { InlineNote } from '@/components/ui/feedback'
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from '@/components/ui/dialog'
import { copyText } from '@/lib/clipboard'
import { DownloadProgress } from './DownloadProgress'
import { noteLines } from './noteLines'
import { askServiceRestart, type ServiceNotice } from './serviceNotice'
import { vee, type Offer } from './updateOffer'

type Props = {
  open: boolean
  onClose: () => void
  offer: Offer | null
  service: ServiceNotice | null
  /** The running app's version, shown beside the new one. */
  version: string | null
  /** It opens by itself; false once the person turned that off. */
  opensByItself: boolean
  onDownload: () => void
  onRestartNow: () => void
  onRetry: () => void
  onSkip: (version: string) => void
  onStopOpening: () => void
}

function titleOf(offer: Offer | null): string {
  if (offer === null) return `Almost done updating ${APP_NAME}`
  switch (offer.status) {
    case 'available': return `${APP_NAME} ${offer.version} is ready`
    case 'downloading': return `Downloading ${APP_NAME} ${offer.version}`
    case 'ready': return `Restart to finish updating`
    case 'failed': return 'The update failed'
  }
}

/** What the service part says: in plain words, since "the service is still on 0.87" read as the update having failed. */
function serviceWords(service: ServiceNotice): string {
  const behind = `The background service that keeps your sessions running is still on ${service.version}.`
  if (!service.canRestart) return `${behind} Its sessions are not saved, so ${APP_NAME} leaves it running until you restart it yourself.`
  const waitingOn = service.waitingOn === undefined ? '' : ` It is waiting for “${service.waitingOn}”.`
  return service.waitingForIdle
    ? `${behind} ${APP_NAME} finishes updating it when no session is busy, or you can finish now. Your sessions come back.${waitingOn}`
    : `${behind} Finish now to update it. Your sessions come back.`
}

/**
 * The update window: what is new and the one next step, in place of toasts that were easy to miss. It opens by itself
 * at most once a day (`updateWindowRule.ts`); the sidebar's update button opens it any time.
 */
export function UpdateWindow({ open, onClose, offer, service, version, opensByItself, onDownload, onRestartNow, onRetry, onSkip, onStopOpening }: Props) {
  if (offer === null && service === null) return null
  const lines = offer?.status === 'available' ? noteLines(offer.notes) : []
  const versions = offer === null || offer.status === 'failed' ? null : `${version === null ? '' : `${vee(version)} → `}${vee(offer.version)}`
  // A service restart is offered only on its own: a waiting app update restarts the service as part of it.
  const finishService = offer === null && service?.canRestart === true
  const primary = offer?.status === 'available' ? { label: 'Update', run: onDownload }
    : offer?.status === 'ready' ? { label: 'Restart now', run: onRestartNow }
    : offer?.status === 'failed' ? { label: 'Try again', run: onRetry }
    : finishService ? { label: 'Finish now', run: () => { onClose(); askServiceRestart() } }
    : null

  return (
    <Dialog open={open} onOpenChange={(next) => { if (!next) onClose() }}>
      <DialogContent className="sm:max-w-[460px]">
        <DialogHeader>
          <DialogTitle>{titleOf(offer)}</DialogTitle>
          <DialogDescription>
            {versions ?? (offer?.status === 'failed' ? 'Nothing was changed. You can try again.' : 'One step is left.')}
          </DialogDescription>
        </DialogHeader>
        {lines.length > 0 && (
          <div className="mx-update-notes">
            <span className="mx-upd-log-title">What’s new</span>
            <ul className="m-0 grid list-disc gap-1.5 pl-5 text-[13px] text-[var(--fg2)]">{lines.map((line) => <li key={line}>{line}</li>)}</ul>
          </div>
        )}
        {offer?.status === 'downloading' && <div className="mx-update-notes"><DownloadProgress progress={offer.progress} transfer={offer.transfer} /></div>}
        {offer?.status === 'ready' && <p className="m-0 text-[13px] text-[var(--fg2)]">Sessions are saved and keep running. A turn in progress stops.</p>}
        {offer?.status === 'failed' && <InlineNote title="Why it failed" reason={offer.message} />}
        {service !== null && <p className="m-0 text-[13px] text-[var(--fg2)]">{serviceWords(service)}</p>}
        <DialogFooter className="sm:justify-between">
          <div className="flex gap-1">
            {opensByItself && <Button variant="ghost" size="lg" onClick={() => { onStopOpening(); onClose() }}>Don’t show again</Button>}
            {offer?.status === 'available' && <Button variant="ghost" size="lg" onClick={() => { onSkip(offer.version); onClose() }}>Skip this version</Button>}
            {offer?.status === 'failed' && <Button variant="ghost" size="lg" onClick={() => { void copyText(offer.message) }}>Copy details</Button>}
          </div>
          <div className="flex gap-2">
            <Button variant="ghost" size="lg" onClick={onClose}>Later</Button>
            {primary !== null && <Button variant="primary" size="xl" onClick={primary.run}>{primary.label}</Button>}
          </div>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}
