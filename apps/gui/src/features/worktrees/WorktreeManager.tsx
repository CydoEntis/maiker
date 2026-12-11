import { ChevronRight } from 'lucide-react'
import { useState } from 'react'
import type { RepoWorktree } from '@/features/inspect/api'
import { overlapWords } from './worktreeAdvice'
import { useOverlaps } from './worktreeQueries'
import { WorktreeRow } from './WorktreeRow'

type Props = { worktrees: readonly RepoWorktree[]; machine: number; repoName: string; onChanged: () => void }

/** The project's other worktrees, folded away until asked for: one line each with name, status, age and Merge / Remove (shown on hover or focus in a column of their own, so they never cover the text). */
export function WorktreeManager({ worktrees, machine, repoName, onChanged }: Props) {
  const [open, setOpen] = useState(false)
  const linked = worktrees.filter((entry) => !entry.main)
  const main = worktrees.find((entry) => entry.main)?.path ?? null
  const overlaps = useOverlaps(worktrees, machine)
  if (linked.length === 0) return null
  return (
    <section className="mx-wt-list" aria-label="Existing worktrees">
      <button type="button" className="mx-wt-list-head" aria-expanded={open} onClick={() => { setOpen((now) => !now) }}>
        <ChevronRight aria-hidden="true" size={12} className="mx-wt-chevron" />
        <span>Existing worktrees</span>
        <span className="mx-wt-count">{linked.length}</span>
      </button>
      <p className="mx-wt-hint">Other worktrees of {repoName}</p>
      {(overlaps.data ?? []).length > 0 && (
        <p className="mx-wt-overlap" role="status">
          {overlapWords(overlaps.data ?? [])}
        </p>
      )}
      {open && (
        <ul className="mx-wt-rows">
          {linked.map((entry) => <WorktreeRow key={entry.path} entry={entry} main={main} machine={machine} onChanged={onChanged} />)}
        </ul>
      )}
    </section>
  )
}
