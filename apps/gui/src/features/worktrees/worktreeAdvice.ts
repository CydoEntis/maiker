import type { WorktreeStanding } from './api'

const TWO_CHECKOUTS = 2

/** The first file that more than one checkout changed, in a line ("orders and rate-limit both changed checkout.ts"). */
export function overlapWords(overlaps: readonly { file: string; checkouts: readonly string[] }[]): string {
  const [first] = overlaps
  if (first === undefined) return ''
  const [a, b] = first.checkouts
  const who = first.checkouts.length === TWO_CHECKOUTS && a !== undefined && b !== undefined ? `${a} and ${b} both` : `${String(first.checkouts.length)} checkouts`
  const name = first.file.slice(first.file.lastIndexOf('/') + 1)
  const more = overlaps.length - 1
  return `${who} changed ${name}${more > 0 ? ` (and ${String(more)} more ${more === 1 ? 'file' : 'files'})` : ''}`
}

/** What a worktree's standing says in a few words. */
export function standingWords(standing: WorktreeStanding): string {
  if (standing.missing) return 'its folder is gone'
  const idle = standing.inactive_days === null ? '' : `inactive ${String(standing.inactive_days)} ${standing.inactive_days === 1 ? 'day' : 'days'} · `
  const ago = standing.last_commit === '' ? '' : ` · last commit ${standing.last_commit}`
  if (standing.dirty > 0) return `${idle}${String(standing.dirty)} uncommitted ${standing.dirty === 1 ? 'change' : 'changes'}${ago}`
  return `${idle}${standing.merged ? 'merged, nothing uncommitted' : 'not merged anywhere'}${ago}`
}

/** The word a worktree's row carries: what is on it that is not yet anywhere else. */
export function standingTag(standing: WorktreeStanding): string {
  if (standing.missing) return 'folder gone'
  if (standing.dirty > 0) return `${String(standing.dirty)} ${standing.dirty === 1 ? 'change' : 'changes'}`
  return standing.merged ? 'merged' : 'unmerged'
}

/** The tag's tone: changes still to save are working, merged work is done, a missing folder is an error. */
export function standingTone(standing: WorktreeStanding): 'neutral' | 'done' | 'err' | 'working' {
  if (standing.missing) return 'err'
  if (standing.dirty > 0) return 'working'
  return standing.merged ? 'done' : 'neutral'
}

/** How long it has been quiet, for a row's right edge: "inactive 16 days", or the last commit's age. */
export function ageWords(standing: WorktreeStanding): string {
  if (standing.inactive_days !== null) return `inactive ${String(standing.inactive_days)} ${standing.inactive_days === 1 ? 'day' : 'days'}`
  return standing.last_commit
}

/** What pressing Remove would lose, or null when nothing: the button then asks twice only when it must. */
export function lossOfRemoving(standing: WorktreeStanding): string | null {
  if (standing.dirty > 0) return `its ${String(standing.dirty)} uncommitted ${standing.dirty === 1 ? 'change' : 'changes'}`
  if (!standing.merged) return standing.branch === null ? 'commits that are on no branch (they go with the folder)' : 'commits that are on no other branch (the branch is kept, the folder goes)'
  return null
}

/**
 * Whether it is offered in a clean-up of several, as the terminal app ticks them: nothing runs in it and either it
 * holds nothing of its own, or it is inactive with nothing uncommitted and a branch that keeps its commits.
 */
export function isStale(standing: WorktreeStanding, sessions: number): boolean {
  if (sessions > 0 || standing.missing || standing.dirty > 0) return false
  return standing.merged || (standing.inactive_days !== null && standing.branch !== null)
}

/** "in use: 2 sessions", which keeps a worktree whatever else is true of it; empty when nothing runs there. */
export function inUseWords(sessions: number): string {
  if (sessions === 0) return ''
  return `in use: ${String(sessions)} ${sessions === 1 ? 'session' : 'sessions'}`
}

/** A folder as two spellings of it compare: Windows writes it with either slash and in any case. */
function folderKey(path: string): string {
  const slashed = path.replaceAll('\\', '/').replace(/\/+$/, '')
  return /^[a-z]:\//i.test(slashed) ? slashed.toLowerCase() : slashed
}

/** How many of these folders are the worktree at `path`, or inside it. */
export function sessionsIn(path: string, folders: readonly string[]): number {
  const top = folderKey(path)
  return folders.map(folderKey).filter((folder) => folder === top || folder.startsWith(`${top}/`)).length
}

/** Why Merge cannot go ahead, or null when it can. */
export function mergeBlock(standing: WorktreeStanding): string | null {
  if (standing.branch === null) return 'It is on no branch.'
  if (standing.dirty > 0) return 'Commit its changes first.'
  if (standing.merged) return 'Its work is already on another branch.'
  return null
}
