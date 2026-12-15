import type { SessionView } from './session'

/** A cost change under this, in US dollars, is not worth a line. */
const COST_SHOWN_FROM = 0.005
const SECONDS_PER_MINUTE = 60
const MINUTES_PER_HOUR = 60

/** When you left (unix seconds), and what each agent had cost by then, by session id. */
export type Left = { at: number; costs: ReadonlyMap<string, number> }

/** What one agent did while you were away. */
export type AwayRow = {
  id: string
  /** Turns it finished since you left. */
  turns: number
  /** Files those turns changed, summed from each turn's count; null when no count is known. */
  files: number | null
  /** What it cost since you left, in US dollars; null when not known or next to nothing. */
  cost: number | null
  /** Why it needs you now, in the daemon's words (empty when it gave none); null when it does not. */
  needs: string | null
  /** Its latest event since you left (unix seconds), for the order. */
  last: number
}

type Summarized = Pick<SessionView, 'id' | 'status' | 'asking' | 'statusWhy' | 'timeline' | 'usage'> & { conversation: Pick<SessionView['conversation'], 'agent'> }

/** What each agent had cost when you left, by session id. */
export function costsOf(sessions: readonly Pick<SessionView, 'id' | 'usage'>[]): Map<string, number> {
  return new Map(sessions.flatMap((session) => (session.usage.cost === null ? [] : [[session.id, session.usage.cost] as const])))
}

/**
 * The agents that did something since `left.at`, or need you now (MAITTY-691): those that need you first, then the most recent.
 * Read from what the daemons already send (each turn's end, its file count, the agent's cost); an agent with nothing new and
 * nothing asked is left out. The terminal app follows the same rules (`client::away`).
 */
export function summarizeAway(left: Left, sessions: readonly Summarized[]): AwayRow[] {
  return sessions
    .filter((session) => Boolean(session.conversation.agent))
    .flatMap((session): AwayRow[] => {
      const since = session.timeline.filter((event) => event.at >= left.at)
      const turns = since.filter((event) => event.kind === 'Done').length
      const counted = since.flatMap((event) => ((event.kind === 'Done' || event.kind === 'Idle') && typeof event.files === 'number' ? [event.files] : []))
      const files = counted.length === 0 ? null : counted.reduce((sum, n) => sum + n, 0)
      const then = left.costs.get(session.id)
      const now = session.usage.cost
      const cost = now !== null && then !== undefined && now - then >= COST_SHOWN_FROM ? now - then : null
      const needs = session.status === 'needs' ? (session.asking.trim() || session.statusWhy.trim()) : null
      const last = Math.max(0, ...since.map((event) => event.at))
      return turns > 0 || needs !== null || since.length > 0 ? [{ id: session.id, turns, files, cost, needs, last }] : []
    })
    .sort((a, b) => Number(b.needs !== null) - Number(a.needs !== null) || b.last - a.last)
}

const plural = (n: number, word: string) => `${String(n)} ${word}${n === 1 ? '' : 's'}`
const CENT_DIGITS = 2
const dollars = (amount: number) => '$' + amount.toFixed(CENT_DIGITS)

/** What a row says it did: `2 turns finished · 5 files changed · $0.42`, or that no turn finished. */
export function didWords(row: AwayRow): string {
  const parts = [
    ...(row.turns > 0 ? [`${plural(row.turns, 'turn')} finished`] : []),
    ...(row.files !== null && row.files > 0 ? [`${plural(row.files, 'file')} changed`] : []),
    ...(row.cost !== null ? [dollars(row.cost)] : []),
  ]
  return parts.length === 0 ? 'no turn finished' : parts.join(' · ')
}

/** `42m`, `3h 5m`. */
export function awayFor(seconds: number): string {
  const minutes = Math.floor(seconds / SECONDS_PER_MINUTE)
  return minutes < MINUTES_PER_HOUR ? `${String(minutes)}m` : `${String(Math.floor(minutes / MINUTES_PER_HOUR))}h ${String(minutes % MINUTES_PER_HOUR)}m`
}
