import { cn } from "@/lib/utils"
import { markOf, type StatusIconKind, type StatusMarkKind } from "@/lib/statusMark"
import "./status-icon.css"

/** What a screen reader hears for a mark; idle has no mark, so it has no name. */
const MARK_NAME: Record<StatusMarkKind, string | null> = { needs: "Needs you", working: "Working", done: "Done", idle: null }

/** The name of the mark a status is drawn as, or null when nothing is drawn. */
const markName = (status: StatusIconKind): string | null => MARK_NAME[markOf(status)]

/** The one box every mark sits in; a caller beside smaller text may ask for less. */
const DEFAULT_SIZE = 16

/** The tick of the done mark, on a 24 grid. */
const TICK = "M5 12.5l4.5 4.5L19 7.5"

/** Done: a tick, the one mark with a shape of its own, so a finished session reads apart from the two dots without colour. */
function Tick() {
  return (
    <svg viewBox="0 0 24 24" className="mx-status-tick" focusable="false" fill="none" stroke="currentColor" strokeWidth="3" strokeLinecap="round" strokeLinejoin="round">
      <path d={TICK} />
    </svg>
  )
}

/**
 * A status as its mark: needs you an amber dot with a halo, working a dot in the working colour that pulses, done a green
 * tick, and idle nothing at all (an idle row is dimmed by the row, not marked). The halo, the pulse and the tick tell the
 * three apart without colour. A mark is decoration beside words that already say the status; `named` makes it an image
 * with the state as its name, for a place that has no such words.
 */
function StatusIcon({ status, size = DEFAULT_SIZE, named = false, className }: { status: StatusIconKind; size?: number; named?: boolean; className?: string | undefined }) {
  const mark = markOf(status)
  if (mark === "idle") return null
  const name = named ? MARK_NAME[mark] : null
  return (
    <span
      data-slot="status-icon"
      data-status={mark}
      {...(name === null ? { "aria-hidden": true } : { role: "img", "aria-label": name })}
      style={{ width: size, height: size }}
      className={cn("mx-status-icon", `is-${mark}`, className)}
    >
      {mark === "done" ? <Tick /> : <span className="mx-status-dot" />}
    </span>
  )
}

export { StatusIcon, markName, markOf, type StatusIconKind, type StatusMarkKind }
