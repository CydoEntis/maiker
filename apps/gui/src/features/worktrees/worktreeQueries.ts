import { useQuery } from '@tanstack/react-query'
import { LOCAL_MACHINE } from '@/api/machines'
import type { RepoWorktree } from '@/features/inspect/api'
import { worktreeOverlaps, worktreeStanding } from './api'

/** How long a service too old to answer a removal is given to do it before the list is read again. */
const REMOVE_SETTLE_MS = 1500

/** What is said after a removal such a service never answered. */
export const REMOVE_UNANSWERED = 'Asked the service to remove it. If it is still listed, something is running in it: close that first.'

export const settleUnanswered = () => new Promise<void>((settle) => { window.setTimeout(settle, REMOVE_SETTLE_MS) })

/** An answer is kept this long after the list closes, so opening it again shows it at once while it is read afresh. */
const KEEP_ANSWER_MS = 3_600_000

export const standingKey = (machine: number, folder: string) => ['worktree-standing', machine, folder] as const

/** The question about one worktree. Not asked again on window focus: each answer costs git, and `gh`, per worktree. */
export const standingQuery = (machine: number, main: string | null, folder: string) => ({
  queryKey: standingKey(machine, folder),
  queryFn: () => worktreeStanding(main ?? folder, folder, machine),
  retry: false,
  refetchOnWindowFocus: false,
  gcTime: KEEP_ANSWER_MS,
})

export function useStanding(machine: number, main: string | null, folder: string) {
  return useQuery(standingQuery(machine, main, folder))
}

/**
 * The files more than one checkout changed: they only meet as a conflict at merge time, so saying so now is cheaper.
 * This computer's git reads them, so another machine's checkouts are not asked about.
 */
export function useOverlaps(worktrees: readonly RepoWorktree[], machine: number) {
  return useQuery({
    queryKey: ['worktree-overlaps', machine, worktrees.map((entry) => entry.path)],
    queryFn: () => worktreeOverlaps(worktrees.map((entry) => ({ name: entry.branch, path: entry.path })), machine),
    enabled: machine === LOCAL_MACHINE && worktrees.some((entry) => !entry.main),
    retry: false,
  })
}
