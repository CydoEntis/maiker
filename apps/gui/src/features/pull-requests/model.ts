import type { PullRequest } from '@/api/pullRequests'

/** `pulls` with the ones that need the person first; each group keeps the order GitHub gave (the newest first). */
export function orderPulls(pulls: readonly PullRequest[]): PullRequest[] {
  return [...pulls.filter((pull) => pull.needsYou), ...pulls.filter((pull) => !pull.needsYou)]
}

/** How a mark is drawn: failed (red), running (the working colour), passed (green) or nothing to report (grey). */
export type PullTone = 'failed' | 'running' | 'passed' | 'none'

/** Where a pull request's checks stand, in words and the tone of the mark beside them. */
export function checkStanding(pull: PullRequest): { text: string; tone: PullTone } {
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
    return { title: 'The Maiker service needs a restart', body: `The service running on ${where} is older than this app and can’t list pull requests yet. Update Maiker there if needed, then restart the service.`, detail, signIn: false }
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
