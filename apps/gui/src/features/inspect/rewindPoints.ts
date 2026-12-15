import type { RepoSnapshot } from './api'

/** What the daemon calls the snapshot a restore keeps of what was there (`snapshot::BEFORE_RESTORE`): restoring it undoes the rewind. */
export const BEFORE_RESTORE = 'before a restore'
/** How the daemon names a snapshot taken as a turn begins: "before claude's turn". */
const TURN_START = /^before (.+)'s turn$/

/** A place the checkout can be rewound to: before a turn began, or what was there before a rewind (its undo). */
export type RewindPoint = { commit: string; at: number; label: string; undo: boolean }

/**
 * The snapshots a rewind may go back to, newest first: each taken as a turn began, and each a rewind kept of what it replaced.
 * A turn's end snapshot is left out, since the next turn's start (or the files now) has the same files.
 */
export function rewindPoints(snapshots: readonly RepoSnapshot[]): RewindPoint[] {
  return [...snapshots]
    .sort((a, b) => b.at - a.at)
    .flatMap((snapshot): RewindPoint[] => {
      if (snapshot.why === BEFORE_RESTORE) return [{ commit: snapshot.commit, at: snapshot.at, label: 'Undo the rewind made then', undo: true }]
      const turn = TURN_START.exec(snapshot.why)
      return turn === null ? [] : [{ commit: snapshot.commit, at: snapshot.at, label: `Before ${turn[1] ?? 'the agent'}'s turn`, undo: false }]
    })
}
