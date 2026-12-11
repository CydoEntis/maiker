import type { RepoWorktree } from '@/features/inspect/api'

/** One repository's checkouts as a machine keeps them: its main folder (null when git listed none) and all of them. */
export type KeptRepository = { key: string; name: string; main: string | null; worktrees: RepoWorktree[] }

/**
 * The repositories in a machine's answer, in its order. Each repository's list starts with its main checkout, so a
 * main entry begins the next one; a linked worktree before any main entry (a bare repository's) has one of its own.
 */
export function byRepository(list: readonly RepoWorktree[]): KeptRepository[] {
  const repositories: KeptRepository[] = []
  for (const entry of list) {
    const current = repositories.at(-1)
    if (entry.main || current === undefined || current.name !== entry.repo) {
      repositories.push({ key: entry.path, name: entry.repo, main: entry.main ? entry.path : null, worktrees: [entry] })
    } else {
      current.worktrees.push(entry)
    }
  }
  return repositories
}

/** How many worktrees the repositories hold, their main checkouts not counted. */
export const linkedCount = (repositories: readonly KeptRepository[]): number =>
  repositories.reduce((sum, repository) => sum + repository.worktrees.filter((entry) => !entry.main).length, 0)
