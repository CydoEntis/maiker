import type { PullRemark, PullRequest, PullRequestDetail } from '@/api/pullRequests'

/** `pulls` with the ones that need the person first; each group keeps the order GitHub gave (the newest first). */
export function orderPulls(pulls: readonly PullRequest[]): PullRequest[] {
  return [...pulls.filter((pull) => pull.needsYou), ...pulls.filter((pull) => !pull.needsYou)]
}

/** Whose pull requests the list shows: all, those you opened, those with something for you to do, or those whose checks failed. */
export const PULL_FILTERS = ['all', 'mine', 'needs', 'failing'] as const
export type PullFilter = (typeof PULL_FILTERS)[number]

const KEEPS: Readonly<Record<PullFilter, (pull: PullRequest) => boolean>> = {
  all: () => true,
  mine: (pull) => pull.mine,
  needs: (pull) => pull.needsYou,
  failing: (pull) => pull.checks === 'failed',
}

/** The pull requests the filter keeps whose title, number, author or branch holds every word searched for. */
export function findPulls(pulls: readonly PullRequest[], filter: PullFilter, search: string): PullRequest[] {
  const words = search.toLowerCase().split(/\s+/).filter((word) => word !== '')
  return pulls.filter((pull) => {
    const text = `#${String(pull.number)} ${pull.title} ${pull.author} ${pull.branch}`.toLowerCase()
    return KEEPS[filter](pull) && words.every((word) => text.includes(word))
  })
}

/** How a mark is drawn: failed (red), running (the working colour), passed (green) or nothing to report (grey). */
export type PullTone = 'failed' | 'running' | 'passed' | 'none'

/** Where a pull request's checks stand, in words and the tone of the mark beside them. */
export function checkStanding(pull: Pick<PullRequest, 'checks'>): { text: string; tone: PullTone } {
  switch (pull.checks) {
    case 'failed': return { text: 'Checks failed', tone: 'failed' }
    case 'running': return { text: 'Checks running', tone: 'running' }
    case 'passed': return { text: 'Checks passed', tone: 'passed' }
    case 'none': return { text: 'No checks', tone: 'none' }
  }
}

/** What else holds a pull request up or lets it through, after its checks; null when there is nothing to add. */
export function reviewStanding(pull: PullRequest): string | null {
  if (pull.reviewRequested) return 'Your review requested'
  if (pull.conflicting) return 'Has conflicts'
  if (pull.review === 'changes-requested') return 'Changes requested'
  if (pull.review === 'approved') return 'Approved'
  if (pull.review === 'required') return 'Waiting for review'
  return null
}

/** A failure in words a person can act on: what is wrong, what to do, and the raw message kept as the detail. */
export type PullsFailure = { title: string; body: string; detail: string; signIn: boolean }

const REPO_NOT_FOUND = /Could not resolve to a Repository with the name '([^']+)'/i
const SIGNED_OUT = /bad credentials|authentication|HTTP 401|gh auth login/i
const RATE_LIMITED = /rate limit/i
const OFFLINE = /error connecting|could not resolve host|timed? ?out|network/i
/** A service from a build that had pull requests taken out answers with the first; one from before them, the second. */
const OLD_SERVICE = /this was removed from maiker|service running is older/i

/**
 * What a failed read of the pull requests means, from `why` on the machine `where` names. gh answers a private
 * repository the signed-in account cannot see exactly as one that does not exist, so that case names both.
 */
export function explainPullsFailure(why: string, where: string): PullsFailure {
  const detail = why.trim()
  if (OLD_SERVICE.test(detail)) {
    return { title: 'The Maiker service needs a restart', body: `The service running on ${where} is older than this app and can’t read pull requests yet. Update Maiker there if needed, then restart the service.`, detail, signIn: false }
  }
  const missing = REPO_NOT_FOUND.exec(detail)
  if (missing !== null) {
    return {
      title: 'GitHub can’t see this repository',
      body: `The GitHub account signed in on ${where} has no access to ${missing[1] ?? 'it'}, or the repository was renamed or moved. Sign in with an account that can see it, or check the project’s remote address.`,
      detail,
      signIn: true,
    }
  }
  if (SIGNED_OUT.test(detail)) return { title: 'GitHub sign-in has run out', body: `Sign in to GitHub again on ${where} to read this project’s pull requests.`, detail, signIn: true }
  if (RATE_LIMITED.test(detail)) return { title: 'GitHub is limiting requests', body: 'Too many requests were made to GitHub in a short time. Try again in a few minutes.', detail, signIn: false }
  if (OFFLINE.test(detail)) return { title: 'GitHub could not be reached', body: `${where === 'this computer' ? 'This computer' : where} could not reach GitHub. Check the connection, then try again.`, detail, signIn: false }
  return { title: 'Could not read the pull requests', body: 'The request ended with an error. Its message is below.', detail, signIn: false }
}

/** A pull request's state in a word, and the tone it is drawn in. A draft is only a draft while it is open. */
export function stateWord(pull: Pick<PullRequestDetail, 'state' | 'draft'>): { text: string; tone: 'open' | 'draft' | 'merged' | 'closed' } {
  switch (pull.state) {
    case 'open': return pull.draft ? { text: 'Draft', tone: 'draft' } : { text: 'Open', tone: 'open' }
    case 'merged': return { text: 'Merged', tone: 'merged' }
    case 'closed': return { text: 'Closed', tone: 'closed' }
    case 'unknown': return { text: 'State not known', tone: 'draft' }
  }
}

/** What a comment or review did, as it reads after its author's name. */
export const REMARK_WORDS: Readonly<Record<PullRemark['kind'], string>> = {
  comment: 'commented',
  approved: 'approved',
  'changes-requested': 'requested changes',
  reviewed: 'reviewed',
  dismissed: 'reviewed (dismissed)',
  unknown: 'reviewed',
}

/** The checks with the failed ones first, then those running, then the rest, each group in GitHub's order. */
export function orderChecks(checks: PullRequestDetail['checks']): PullRequestDetail['checks'] {
  const rank = { failed: 0, running: 1, passed: 2, none: 2 } as const
  return [...checks].sort((a, b) => rank[a.state] - rank[b.state])
}

/** All the checks in a line: how many failed, are running and passed. */
export function checkCounts(checks: PullRequestDetail['checks']): string {
  const count = (state: PullRequest['checks']) => checks.filter((check) => check.state === state).length
  return ([['failed', 'failed'], ['running', 'running'], ['passed', 'passed']] as const)
    .map(([state, word]) => (count(state) === 0 ? '' : `${String(count(state))} ${word}`))
    .filter((part) => part !== '')
    .join(' · ')
}

/** A GitHub time as a day ("Jan 2, 2026"); empty when there is none. */
export function dayOf(time: string): string {
  const at = new Date(time)
  return time === '' || Number.isNaN(at.getTime()) ? '' : at.toLocaleDateString(undefined, { month: 'short', day: 'numeric', year: 'numeric' })
}

const COMMENT_OPEN = '<!--'
const COMMENT_CLOSE = '-->'

/**
 * Markdown without its HTML comments, which GitHub hides and pull request templates are full of. Scanned once, so
 * text full of unclosed comments costs no more than any other.
 */
export function withoutHtmlComments(text: string): string {
  let out = ''
  let from = 0
  for (;;) {
    const start = text.indexOf(COMMENT_OPEN, from)
    const end = start === -1 ? -1 : text.indexOf(COMMENT_CLOSE, start + COMMENT_OPEN.length)
    if (end === -1) return (out + text.slice(from)).trim()
    out += text.slice(from, start)
    from = end + COMMENT_CLOSE.length
  }
}
