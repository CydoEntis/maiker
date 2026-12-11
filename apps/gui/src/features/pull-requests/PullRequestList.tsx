import type { ReactNode } from 'react'
import { AlertTriangle, CircleCheck, CircleDashed, CircleDot, CircleX, ExternalLink, GitPullRequest, RotateCw } from 'lucide-react'
import { Button } from '@/components/ui/button'
import { IconButton } from '@/components/ui/icon-button'
import { SkeletonLines } from '@/components/ui/skeleton'
import type { PullRequest, PullRequestsAnswer } from '@/api/pullRequests'
import { checkStanding, explainPullsFailure, orderPulls, reviewStanding, type PullTone } from './model'
import './pull-requests.css'

/** Where GitHub gives out its command line. */
const GH_SITE = 'cli.github.com'

const MARKS: Readonly<Record<PullTone, typeof CircleCheck>> = { failed: CircleX, running: CircleDot, passed: CircleCheck, none: CircleDashed }

/** One pull request: its title, then its number, author and branch, then its checks and review. A click opens it on GitHub. */
function PullRow({ pull, onOpen }: { pull: PullRequest; onOpen: (url: string) => void }) {
  const checks = checkStanding(pull)
  const review = reviewStanding(pull)
  const Mark = MARKS[checks.tone]
  const detail = [pull.mine ? 'You' : pull.author, pull.draft ? 'draft' : '', pull.branch].filter((part) => part !== '').join(' · ')
  return (
    <li>
      <button type="button" className="mx-pr-row" title="Open on GitHub" onClick={() => { onOpen(pull.url) }}>
        <span className="mx-pr-head">
          <span className="mx-pr-title">{pull.title === '' ? `Pull request ${String(pull.number)}` : pull.title}</span>
          <ExternalLink className="mx-pr-out" aria-hidden="true" />
        </span>
        <span className="mx-pr-detail"><b>#{pull.number}</b> {detail}</span>
        <span className="mx-pr-standing">
          <span className={`mx-pr-checks is-${checks.tone}`}><Mark aria-hidden="true" />{checks.text}</span>
          {review !== null && <span>· {review}</span>}
          {pull.needsYou && <span className="mx-pr-you">· Needs you</span>}
        </span>
      </button>
    </li>
  )
}

/** A state with nothing to list: a mark, a title, one plain paragraph, the raw detail when there is one, and what to do. */
function Note({ title, children, action, detail, failed = false }: { title: string; children?: ReactNode; action?: ReactNode; detail?: string; failed?: boolean }) {
  return (
    <div className="mx-pr-state" role="status" data-failed={failed ? true : undefined}>
      <span className="mx-pr-state-mark" aria-hidden="true">{failed ? <AlertTriangle /> : <GitPullRequest />}</span>
      <strong className="mx-pr-state-title">{title}</strong>
      {children !== undefined && <p className="mx-pr-state-body">{children}</p>}
      {detail !== undefined && detail !== '' && <pre className="mx-pr-state-detail">{detail}</pre>}
      {action !== undefined && <div className="mx-pr-state-actions">{action}</div>}
    </div>
  )
}

type Props = {
  /** What the project's machine last said; null before its first answer. */
  answer: PullRequestsAnswer | null
  /** It is being asked now. */
  loading: boolean
  /** The project's machine as a sentence names it: "this computer", or the machine's name. */
  where: string
  /** Opens a pull request in the browser. */
  onOpen: (url: string) => void
  /** Asks the machine again, past the list it keeps. */
  onRefresh: () => void
  /** Starts GitHub's own sign-in on the project's machine. */
  onSignIn: () => void
}

/** The open pull requests of one project, or what stands in the way of listing them. */
export function PullRequestList({ answer, loading, where, onOpen, onRefresh, onSignIn }: Props) {
  if (answer === null) return <SkeletonLines label="Reading pull requests" lines={6} className="px-2" />
  const again = <Button type="button" variant="ghost" disabled={loading} onClick={onRefresh}>{loading ? 'Checking…' : 'Check again'}</Button>
  const signIn = <Button type="button" onClick={onSignIn}>Sign in to GitHub</Button>
  switch (answer.state) {
    case 'not-installed':
      return <Note title="GitHub’s command line is not installed" action={again}>Maiker reads pull requests with gh on {where}. Get it from {GH_SITE}, then sign in.</Note>
    case 'not-signed-in':
      return <Note title="Not signed in to GitHub" action={<>{signIn}{again}</>}>Nobody is signed in to GitHub on {where}, so its pull requests can’t be read.</Note>
    case 'not-on-github':
      return <Note title="This project is not on GitHub">Pull requests show here for a project with a GitHub remote.</Note>
    case 'failed': {
      const failure = explainPullsFailure(answer.why, where)
      return <Note failed title={failure.title} detail={failure.detail} action={<>{failure.signIn && signIn}{again}</>}>{failure.body}</Note>
    }
    case 'listed':
      return (
        <>
          <div className="mx-pr-bar">
            <span role="status">{answer.more ? `First ${String(answer.items.length)} open` : `${String(answer.items.length)} open`}</span>
            <IconButton label="Refresh pull requests" disabled={loading} onClick={onRefresh}><RotateCw /></IconButton>
          </div>
          {answer.items.length === 0
            ? <Note title="No open pull requests" />
            : (
              <ul className="mx-pr-list" aria-label="Pull requests">
                {orderPulls(answer.items).map((pull) => <PullRow key={pull.number} pull={pull} onOpen={onOpen} />)}
              </ul>
            )}
          {answer.more && <p className="mx-inspect-note">The rest are on GitHub.</p>}
        </>
      )
  }
}
