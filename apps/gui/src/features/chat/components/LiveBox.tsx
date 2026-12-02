import { StatusIcon } from '@/components/ui/status-icon'
import { useNow } from '@/lib/clock'
import { tookText } from '../stepInfo'

/** The live box's own running light is 12px; rows and the pane header use 14px. */
const LIGHT_PX = 12
const MS_PER_SECOND = 1000
/** "12s", "1m 20s": whole seconds, since a clock that shows a fraction would tick every frame. */
function workedFor(ms: number): string {
  return ms < MS_PER_SECOND ? '0s' : tookText(ms)
}

/** "reading src/x.ts" as a screen reader hears it: "Reading src/x.ts". */
function stepLine(phrase: string): string {
  return phrase === '' ? 'Thinking' : phrase.charAt(0).toUpperCase() + phrase.slice(1)
}

/**
 * The line at the end of a running turn: no box, the running light, what the agent is doing right now in the daemon's
 * words ("Reading src/x.ts", "Waiting on a sub agent", else "Thinking"), how long it has worked and how to stop it.
 * The turn's own rows (its steps, thoughts and reply) are drawn above it as they arrive, so the line is also what
 * the chat shows under a message just sent: it holds one fixed height, so changing words never moves a row above.
 * The words are announced when they change; the clock is hidden from screen readers so it is not announced every second.
 */
export function LiveBox({ phrase, since }: { phrase: string; since: number | null }) {
  const now = useNow()
  return (
    <div className="mx-live" role="status" aria-live="polite">
      <div className="mx-live-head">
        <StatusIcon status="working" size={LIGHT_PX} />
        <span key={phrase} className="mx-live-phrase">{stepLine(phrase)}</span>
        {since !== null && <span className="mx-live-time" aria-hidden="true">{workedFor(Math.max(0, now - since))}</span>}
        <span className="mx-spacer" />
        <span className="mx-live-esc">Esc to stop</span>
      </div>
    </div>
  )
}
