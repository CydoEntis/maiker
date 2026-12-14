import { useContext } from "react"
import { cn } from "@/lib/utils"
import { markOf, type StatusIconKind, type StatusMarkKind } from "@/lib/statusMark"
import { StatusMarkStyleContext } from "./statusMarkStyle"
import "./status-icon.css"

/** What a screen reader hears for a mark; idle has no mark, so it has no name. */
const MARK_NAME: Record<StatusMarkKind, string | null> = { needs: "Needs you", working: "Working", done: "Done", idle: null }

/** What a screen reader hears for the two marks a row may add: a half-lit ring and an empty one. */
const WAITING_NAME = "Waiting on a background task"
const RESTING_NAME = "Idle"

/** The name of the mark a status is drawn as, or null when nothing is drawn. */
const markName = (status: StatusIconKind): string | null => MARK_NAME[markOf(status)]

/** The one box every mark sits in; a caller beside smaller text may ask for less. */
const DEFAULT_SIZE = 16

/** The tick of the done mark, on a 24 grid. */
const TICK = "M5 12.5l4.5 4.5L19 7.5"

/** The speech bubble the needs-you and done icons share, and what each holds (the design's shapes, on a 24 grid). */
const BUBBLE = "M12 3.2a8.8 8.8 0 0 0-7.7 13L3 20.8l4.6-1.2A8.8 8.8 0 1 0 12 3.2z"
const QUESTION = "M9.7 9.4a2.4 2.4 0 1 1 3.3 2.2c-.7.3-1 .9-1 1.6v.2"
const QUESTION_DOT = "M12 16.9h.01"
const BUBBLE_TICK = "M8.4 12.3l2.5 2.5 4.8-5"
/** The spinner: a full ring as the track and half of it lit, from the top left round to the bottom right. */
const RING_RADIUS = 9
const RING_LIT = "M5.64 5.64a9 9 0 0 1 12.72 12.72"

/**
 * The ring the spinner is made of, standing still. Empty is idle, a session at rest; half lit (the spinner's own arc) is
 * waiting, a session paused on background work that carries on by itself. Neither turns, so neither reads as working.
 */
function Ring({ lit }: { lit: boolean }) {
  return (
    <svg viewBox="0 0 24 24" className="mx-status-ring" focusable="false" fill="none" stroke="currentColor" strokeWidth="3.4" strokeLinecap="round">
      <circle className={lit ? "mx-status-track" : "mx-status-rest"} cx="12" cy="12" r={RING_RADIUS} />
      {lit && <path d={RING_LIT} />}
    </svg>
  )
}

function Bubble({ holds }: { holds: "question" | "tick" }) {
  return (
    <svg viewBox="0 0 24 24" className="mx-status-bubble" focusable="false" fill="none" stroke="currentColor" strokeWidth="2.2" strokeLinecap="round" strokeLinejoin="round">
      <path d={BUBBLE} />
      {holds === "question" ? <><path d={QUESTION} /><path d={QUESTION_DOT} /></> : <path d={BUBBLE_TICK} />}
    </svg>
  )
}

function Spinner() {
  return (
    // No non-scaling stroke: WebKit works it out again on every turned frame, and the ring wobbled as it spun. The stroke
    // is drawn at the ring's own scale instead (4 of 24 units is 2px at 12px).
    <svg viewBox="0 0 24 24" className="mx-status-light" focusable="false" fill="none" stroke="currentColor" strokeWidth="4" strokeLinecap="round">
      <circle className="mx-status-track" cx="12" cy="12" r={RING_RADIUS} />
      <path className="mx-status-arc" d={RING_LIT} />
    </svg>
  )
}

/** Done: a tick, the one mark with a shape of its own, so a finished session reads apart from the two dots without colour. */
function Tick() {
  return (
    <svg viewBox="0 0 24 24" className="mx-status-tick" focusable="false" fill="none" stroke="currentColor" strokeWidth="3" strokeLinecap="round" strokeLinejoin="round">
      <path d={TICK} />
    </svg>
  )
}

/**
 * A status as its mark, in the style Settings › Appearance picked (`StatusMarkStyleContext`). **Icons**, the default:
 * needs you an amber speech bubble with a question mark, working a spinner, done a green bubble with a tick. **Dots**:
 * needs you an amber dot with a halo, working a dot that pulses, done a green tick. Idle is nothing in either (an idle row
 * is dimmed by the row, not marked, unless the row asks for an empty ring with `resting`; a session paused on background work
 * gets a still half-lit ring with `waiting`). Each style tells the three apart without colour. A mark is decoration beside words
 * that already say the status; `named` makes it an image with the state as its name, for a place that has no such words.
 */
function StatusIcon({ status, size = DEFAULT_SIZE, named = false, waiting = false, resting = false, className }: {
  status: StatusIconKind
  size?: number
  named?: boolean
  /** A session paused on background work it started, which carries on by itself: a still half-lit ring, in either style, in place of an idle or done mark. */
  waiting?: boolean
  /** Draw idle as an empty ring (a dim dot in the dots style) instead of nothing: for a session row, where idle must read as asleep. */
  resting?: boolean
  className?: string | undefined
}) {
  const mark = markOf(status)
  const style = useContext(StatusMarkStyleContext)
  if (waiting && mark !== "working" && mark !== "needs") {
    return (
      <span data-slot="status-icon" data-status="waiting" {...(named ? { role: "img", "aria-label": WAITING_NAME } : { "aria-hidden": true })} style={{ width: size, height: size }} data-style={style} className={cn("mx-status-icon", "is-waiting", className)}>
        <Ring lit />
      </span>
    )
  }
  if (mark === "idle" && resting) {
    return (
      <span data-slot="status-icon" data-status="idle" {...(named ? { role: "img", "aria-label": RESTING_NAME } : { "aria-hidden": true })} style={{ width: size, height: size }} data-style={style} className={cn("mx-status-icon", "is-idle", "is-resting", className)}>
        {style === "icons" ? <Ring lit={false} /> : <span className="mx-status-dot" />}
      </span>
    )
  }
  if (mark === "idle") return null
  const name = named ? MARK_NAME[mark] : null
  return (
    <span
      data-slot="status-icon"
      data-status={mark}
      {...(name === null ? { "aria-hidden": true } : { role: "img", "aria-label": name })}
      style={{ width: size, height: size }}
      data-style={style}
      className={cn("mx-status-icon", `is-${mark}`, className)}
    >
      {style === "icons"
        ? mark === "working" ? <Spinner /> : <Bubble holds={mark === "needs" ? "question" : "tick"} />
        : mark === "done" ? <Tick /> : <span className="mx-status-dot" />}
    </span>
  )
}

export { StatusIcon, markName, markOf, type StatusIconKind, type StatusMarkKind }
