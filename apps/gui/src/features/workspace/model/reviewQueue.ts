import { lastTurn, type TurnSpan } from '@/features/inspect/turnRange'
import type { SessionView } from './session'

/** A finished turn waiting to be looked at. */
export type ReviewItem = {
  id: string
  /** The turn whose changes to read; null when the timeline has none (an agent with no hooks). */
  turn: TurnSpan | null
  /** Files the turn changed, as its daemon counted them; null when not known. */
  files: number | null
  /** When it finished, in milliseconds, for the order. */
  at: number
  /** Its worktree can be merged from here: a linked worktree on this computer. */
  mergeable: boolean
}

type Queued = Pick<SessionView, 'id' | 'status' | 'statusSince' | 'timeline' | 'worktree' | 'checkout' | 'machineName' | 'archived' | 'ended'> & {
  conversation: Pick<SessionView['conversation'], 'agent'>
}

/**
 * The review queue (MAITTY-694): every agent, on every machine, that finished a turn nobody has looked at yet (the
 * daemon's Done, which Approve turns into seen), the oldest first so the newest is last. Reviewing one, or its agent
 * starting again, takes it off the list.
 */
export function reviewQueue(sessions: readonly Queued[]): ReviewItem[] {
  return sessions
    .filter((session) => Boolean(session.conversation.agent) && session.status === 'done' && !session.archived && !session.ended)
    .map((session) => {
      const ended = session.timeline.findLast((event) => event.kind === 'Done')
      return {
        id: session.id,
        turn: lastTurn(session.timeline),
        files: typeof ended?.files === 'number' ? ended.files : null,
        at: session.statusSince ?? 0,
        mergeable: session.worktree && session.checkout !== null && session.machineName === null,
      }
    })
    .sort((a, b) => a.at - b.at)
}
