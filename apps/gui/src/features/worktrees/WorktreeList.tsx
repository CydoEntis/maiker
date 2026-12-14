import { useQueries, useQueryClient } from '@tanstack/react-query'
import { type ReactNode, useState } from 'react'
import { Button } from '@/components/ui/button'
import type { RepoWorktree } from '@/features/inspect/api'
import { messageOf } from '@/features/inspect/useRepoQuery'
import { removeWorktrees, type WorktreeStanding } from './api'
import { isStale, lossOfRemoving, overlapWords, sessionsIn } from './worktreeAdvice'
import { REMOVE_UNANSWERED, settleUnanswered, standingKey, standingQuery, useOverlaps } from './worktreeQueries'
import { WorktreeRow } from './WorktreeRow'
import './worktrees.css'

type Stale = { entry: RepoWorktree; standing: WorktreeStanding }

const counted = (count: number) => `${String(count)} ${count === 1 ? 'worktree' : 'worktrees'}`

type CleanUpProps = {
  stale: readonly Stale[]
  /** The worktrees are being read again, so what would be lost is not yet certain. */
  checking: boolean
  removing: boolean
  onRemove: (paths: readonly string[]) => void
  onCancel: () => void
}

/**
 * The question before several worktrees go: a row each, saying what it would lose. One that loses nothing goes; one
 * that loses something goes only when ticked.
 */
function CleanUp({ stale, checking, removing, onRemove, onCancel }: CleanUpProps) {
  const [ticked, setTicked] = useState<ReadonlySet<string>>(new Set())
  const going = stale.filter(({ entry, standing }) => lossOfRemoving(standing) === null || ticked.has(entry.path)).map(({ entry }) => entry.path)
  const tick = (path: string) => {
    setTicked((current) => {
      const next = new Set(current)
      if (!next.delete(path)) next.add(path)
      return next
    })
  }
  return (
    <section
      className="mx-wtab-clean"
      aria-label="Remove stale worktrees"
      onKeyDown={(event) => {
        if (event.key !== 'Escape') return
        // Esc answers the question; the panel stays.
        event.preventDefault()
        event.stopPropagation()
        onCancel()
      }}
    >
      <h3>Remove stale worktrees?</h3>
      <ul className="mx-wtab-rows">
        {stale.map(({ entry, standing }) => {
          const loss = lossOfRemoving(standing)
          return (
            <li key={entry.path}>
              <label className="mx-wtab-pick">
                {loss === null ? <span aria-hidden="true" /> : <input type="checkbox" data-bare checked={ticked.has(entry.path)} disabled={removing} onChange={() => { tick(entry.path) }} />}
                <strong title={entry.path}>{entry.branch}</strong>
                <small>{loss === null ? 'Merged, nothing is lost' : `Tick to lose ${loss}`}</small>
              </label>
            </li>
          )
        })}
      </ul>
      <footer className="mx-wtab-foot">
        <Button type="button" variant="ghost" size="sm" autoFocus disabled={removing} onClick={onCancel}>Cancel</Button>
        <Button type="button" variant="danger" size="sm" className="mx-wt-lose" disabled={removing || checking || going.length === 0} onClick={() => { onRemove(going) }}>
          {removing ? 'Removing…' : checking ? 'Checking…' : `Remove ${counted(going.length)}`}
        </Button>
      </footer>
    </section>
  )
}

type Props = {
  /** Every checkout of one repository, its main one included. */
  worktrees: readonly RepoWorktree[]
  machine: number
  /** The folders this machine's sessions work in: a worktree with one is in use. */
  busyFolders: readonly string[]
  /** Reads the repository's list again, after a change. */
  onRead: () => void
  /** What the foot offers before Refresh (the tab's New worktree…). */
  lead?: ReactNode
  /** Said when the repository has no other worktree. */
  empty: string
}

/**
 * One repository's other worktrees: a row each saying why it is still there, the files two of them both changed, and
 * Clean up for the stale ones. The side panel's Worktrees tab and the palette's Worktrees view both show it.
 */
export function WorktreeList({ worktrees, machine, busyFolders, onRead, lead, empty }: Props) {
  const client = useQueryClient()
  const linked = worktrees.filter((entry) => !entry.main)
  const main = worktrees.find((entry) => entry.main)?.path ?? null
  const standings = useQueries({ queries: linked.map((entry) => standingQuery(machine, main, entry.path)) })
  const overlaps = useOverlaps(worktrees, machine)
  const [asking, setAsking] = useState(false)
  const [removing, setRemoving] = useState(false)
  const [outcome, setOutcome] = useState<string | null>(null)

  const stale: Stale[] = linked.flatMap((entry, index) => {
    const standing = standings[index]?.data
    return standing !== undefined && isStale(standing, sessionsIn(entry.path, busyFolders)) ? [{ entry, standing }] : []
  })
  const checking = standings.some((standing) => standing.isFetching)
  // Clean up counts the stale ones, so it waits until every worktree has been read once.
  const unread = standings.some((standing) => standing.isPending)
  const readAgain = () => {
    for (const entry of linked) void client.invalidateQueries({ queryKey: standingKey(machine, entry.path) })
    onRead()
  }
  const nameOf = (path: string) => linked.find((entry) => entry.path === path)?.branch ?? path
  const remove = (paths: readonly string[]) => {
    setRemoving(true)
    setOutcome(null)
    // Never forced: git refuses one that has gained uncommitted changes since it was read.
    removeWorktrees(paths.map((path) => ({ path, force: false })), machine)
      .then(async (answer) => {
        if (!answer) {
          await settleUnanswered()
          setOutcome(REMOVE_UNANSWERED)
          return
        }
        const kept = answer.kept.map((each) => `Kept ${nameOf(each.path)}: ${each.why}.`)
        setOutcome([`Removed ${counted(answer.removed.length)}.`, ...kept].join(' '))
      })
      .catch((error: unknown) => { setOutcome(messageOf(error)) })
      .finally(() => { setRemoving(false); setAsking(false); readAgain() })
  }

  if (asking) return <CleanUp stale={stale} checking={checking} removing={removing} onRemove={remove} onCancel={() => { setAsking(false) }} />
  const overlapping = overlaps.data ?? []
  return (
    <div className="mx-wtab-body mx-arrive">
      {outcome !== null && <p className="mx-inspect-note" role="status">{outcome}</p>}
      {overlapping.length > 0 && <p className="mx-inspect-note" role="status">{overlapWords(overlapping)}</p>}
      {linked.length === 0
        ? <p className="mx-inspect-note mx-wtab-empty">{empty}</p>
        : (
          <ul className="mx-wtab-rows" aria-label="Worktrees">
            {linked.map((entry) => <WorktreeRow key={entry.path} entry={entry} main={main} machine={machine} detailed sessions={sessionsIn(entry.path, busyFolders)} onChanged={onRead} />)}
          </ul>
        )}
      <footer className="mx-wtab-foot">
        {lead}
        <Button type="button" variant="ghost" size="sm" disabled={checking} title="Read every worktree again" onClick={readAgain}>Refresh</Button>
        {!unread && stale.length > 0 && <Button type="button" variant="ghost" size="sm" className="mx-wtab-clean-open" onClick={() => { setOutcome(null); setAsking(true); readAgain() }}>{`Clean up ${String(stale.length)} stale…`}</Button>}
      </footer>
    </div>
  )
}
