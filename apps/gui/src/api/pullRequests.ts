import { invoke } from '@tauri-apps/api/core'
import { z } from 'zod'
import { errorMessage } from '@/lib/error-message'
import { LOCAL_MACHINE } from './machines'

const CHECKS = { None: 'none', Running: 'running', Failed: 'failed', Passed: 'passed' } as const
const REVIEW = { None: 'none', Required: 'required', Approved: 'approved', ChangesRequested: 'changes-requested' } as const

const PullSchema = z.object({
  number: z.number().int(),
  url: z.string(),
  title: z.string(),
  author: z.string(),
  branch: z.string(),
  draft: z.boolean(),
  checks: z.enum(['None', 'Running', 'Failed', 'Passed']),
  review: z.enum(['None', 'Required', 'Approved', 'ChangesRequested']),
  conflicting: z.boolean(),
  mine: z.boolean(),
  review_requested: z.boolean(),
  needs_you: z.boolean(),
  updated_at: z.string(),
})
const AnswerSchema = z.object({
  state: z.enum(['listed', 'not-installed', 'not-signed-in', 'not-on-github', 'failed']),
  why: z.string().nullable(),
  listed: z.object({ login: z.string(), items: z.array(PullSchema), more: z.boolean() }).nullable(),
})

/** One open pull request of a project, as the project's machine reads it from GitHub. */
export type PullRequest = {
  number: number
  /** Its github.com address. */
  url: string
  title: string
  /** Who opened it; empty when unknown. */
  author: string
  branch: string
  draft: boolean
  checks: (typeof CHECKS)[keyof typeof CHECKS]
  review: (typeof REVIEW)[keyof typeof REVIEW]
  conflicting: boolean
  /** The account signed in on that machine opened it. */
  mine: boolean
  /** A review is asked of that account. */
  reviewRequested: boolean
  /** That account has something to do on it. The machine's daemon decides this; the window shows and counts it. */
  needsYou: boolean
  /** When it last changed, as GitHub writes a time; empty when unknown. */
  updatedAt: string
}

/**
 * What a project's machine said of its open pull requests. Having no GitHub command line there, nobody signed in, and a
 * project GitHub does not host are answers with their own words, not errors.
 */
export type PullRequestsAnswer =
  | { state: 'listed'; /** The account signed in there. */ login: string; items: PullRequest[]; /** There are more than were given. */ more: boolean }
  | { state: 'not-installed' }
  | { state: 'not-signed-in' }
  | { state: 'not-on-github' }
  | { state: 'failed'; why: string }

const NO_ANSWER = 'The pull requests could not be read'

/**
 * The open pull requests of the repository `folder` is in, on `machine` (this computer is machine 0). The machine keeps
 * a project's list for a minute; `fresh` asks past it, for when the list is known to have changed. Never rejects: a
 * machine that cannot be asked, or a service too old to know the question, is a `failed` answer saying so.
 */
export async function loadPullRequests(machine: number, folder: string, fresh: boolean): Promise<PullRequestsAnswer> {
  try {
    const answer = AnswerSchema.parse(await invoke<unknown>('pull_requests', machine === LOCAL_MACHINE ? { folder, fresh } : { machine, folder, fresh }))
    if (answer.state === 'failed') return { state: 'failed', why: answer.why ?? NO_ANSWER }
    if (answer.state !== 'listed') return { state: answer.state }
    if (answer.listed === null) return { state: 'failed', why: NO_ANSWER }
    return {
      state: 'listed',
      login: answer.listed.login,
      more: answer.listed.more,
      items: answer.listed.items.map((pull) => ({
        number: pull.number,
        url: pull.url,
        title: pull.title,
        author: pull.author,
        branch: pull.branch,
        draft: pull.draft,
        checks: CHECKS[pull.checks],
        review: REVIEW[pull.review],
        conflicting: pull.conflicting,
        mine: pull.mine,
        reviewRequested: pull.review_requested,
        needsYou: pull.needs_you,
        updatedAt: pull.updated_at,
      })),
    }
  } catch (error) {
    return { state: 'failed', why: errorMessage(error, NO_ANSWER) }
  }
}

const PullDetailSchema = z.object({
  number: z.number().int(),
  url: z.string(),
  title: z.string(),
  author: z.string(),
  state: z.enum(['Open', 'Merged', 'Closed', 'Unknown']),
  draft: z.boolean(),
  base: z.string(),
  head: z.string(),
  body: z.string(),
  body_cut: z.boolean(),
  review: z.enum(['None', 'Required', 'Approved', 'ChangesRequested']),
  conflicting: z.boolean(),
  checks: z.array(z.object({ name: z.string(), state: z.enum(['None', 'Running', 'Failed', 'Passed']) })),
  remarks: z.array(z.object({
    author: z.string(),
    kind: z.enum(['Comment', 'Approved', 'ChangesRequested', 'Reviewed', 'Dismissed', 'Unknown']),
    body: z.string(),
    body_cut: z.boolean(),
    at: z.string(),
  })),
  remarks_left_out: z.number().int(),
  files: z.array(z.object({
    path: z.string(),
    additions: z.number().int(),
    deletions: z.number().int(),
    patch: z.string(),
    shown: z.enum(['Shown', 'Binary', 'NoLines', 'TooLarge', 'Missing', 'Unknown']),
  })),
  files_total: z.number().int(),
  additions: z.number().int(),
  deletions: z.number().int(),
  diff_problem: z.string().nullable(),
  created_at: z.string(),
})
const OneAnswerSchema = z.object({
  state: z.enum(['read', 'not-installed', 'not-signed-in', 'not-on-github', 'failed']),
  why: z.string().nullable(),
  pull: PullDetailSchema.nullable(),
})

const STATES = { Open: 'open', Merged: 'merged', Closed: 'closed', Unknown: 'unknown' } as const
const REMARKS = { Comment: 'comment', Approved: 'approved', ChangesRequested: 'changes-requested', Reviewed: 'reviewed', Dismissed: 'dismissed', Unknown: 'unknown' } as const
const PATCHES = { Shown: 'shown', Binary: 'binary', NoLines: 'no-lines', TooLarge: 'too-large', Missing: 'missing', Unknown: 'unknown' } as const

/** A comment on a pull request, or a review of it. `body` is markdown someone on GitHub wrote. */
export type PullRemark = { author: string; kind: (typeof REMARKS)[keyof typeof REMARKS]; body: string; bodyCut: boolean; at: string }

/** One changed file. `patch` is its part of the unified diff, empty when `shown` says there is none to draw. */
export type PullFile = { path: string; additions: number; deletions: number; patch: string; shown: (typeof PATCHES)[keyof typeof PATCHES] }

/** One pull request in full. Every string in it was written on GitHub: draw it as text or safe markdown only. */
export type PullRequestDetail = {
  number: number
  url: string
  title: string
  author: string
  state: (typeof STATES)[keyof typeof STATES]
  draft: boolean
  /** The branch it goes into. */
  base: string
  /** The branch it comes from. */
  head: string
  body: string
  bodyCut: boolean
  review: PullRequest['review']
  conflicting: boolean
  checks: { name: string; state: PullRequest['checks'] }[]
  /** Comments and reviews, oldest first. */
  remarks: PullRemark[]
  /** How many older ones were not sent. */
  remarksLeftOut: number
  files: PullFile[]
  /** How many files it changes, which can be more than were sent. */
  filesTotal: number
  additions: number
  deletions: number
  /** Why there are no diffs at all, when there are none. */
  diffProblem: string | null
  createdAt: string
}

export type PullRequestAnswer =
  | { state: 'read'; pull: PullRequestDetail }
  | { state: 'not-installed' }
  | { state: 'not-signed-in' }
  | { state: 'not-on-github' }
  | { state: 'failed'; why: string }

const NOT_READ = 'The pull request could not be read'

function detailOf(pull: z.infer<typeof PullDetailSchema>): PullRequestDetail {
  return {
    number: pull.number,
    url: pull.url,
    title: pull.title,
    author: pull.author,
    state: STATES[pull.state],
    draft: pull.draft,
    base: pull.base,
    head: pull.head,
    body: pull.body,
    bodyCut: pull.body_cut,
    review: REVIEW[pull.review],
    conflicting: pull.conflicting,
    checks: pull.checks.map((check) => ({ name: check.name, state: CHECKS[check.state] })),
    remarks: pull.remarks.map((remark) => ({ author: remark.author, kind: REMARKS[remark.kind], body: remark.body, bodyCut: remark.body_cut, at: remark.at })),
    remarksLeftOut: pull.remarks_left_out,
    files: pull.files.map((file) => ({ path: file.path, additions: file.additions, deletions: file.deletions, patch: file.patch, shown: PATCHES[file.shown] })),
    filesTotal: pull.files_total,
    additions: pull.additions,
    deletions: pull.deletions,
    diffProblem: pull.diff_problem,
    createdAt: pull.created_at,
  }
}

/** Pull request `number` of the repository `folder` is in, asked as `loadPullRequests` asks. Never rejects. */
export async function loadPullRequest(machine: number, folder: string, number: number, fresh: boolean): Promise<PullRequestAnswer> {
  try {
    const asked = { folder, number, fresh }
    const answer = OneAnswerSchema.parse(await invoke<unknown>('pull_request', machine === LOCAL_MACHINE ? asked : { machine, ...asked }))
    if (answer.state === 'failed') return { state: 'failed', why: answer.why ?? NOT_READ }
    if (answer.state !== 'read') return { state: answer.state }
    return answer.pull === null ? { state: 'failed', why: NOT_READ } : { state: 'read', pull: detailOf(answer.pull) }
  } catch (error) {
    return { state: 'failed', why: errorMessage(error, NOT_READ) }
  }
}
