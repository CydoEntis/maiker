import { RotateCw } from 'lucide-react'
import { IconButton } from '@/components/ui/icon-button'
import { SkeletonLines } from '@/components/ui/skeleton'
import type { PullRequest, PullRequestsAnswer } from '@/api/pullRequests'
import { checkStanding, orderPulls, reviewStanding } from './model'
import { CHECK_MARKS } from './checkMarks'
import { PullNote, PullsUnavailable } from './PullStates'
import './pull-requests.css'

/** One pull request: its title, then its number, author and branch, then its checks and review. A click opens it here. */
function PullRow({ pull, open, onOpen }: { pull: PullRequest; open: boolean; onOpen: (pull: PullRequest) => void }) {
  const checks = checkStanding(pull)
  const review = reviewStanding(pull)
  const Mark = CHECK_MARKS[checks.tone]
  const detail = [pull.mine ? 'You' : pull.author, pull.draft ? 'draft' : '', pull.branch].filter((part) => part !== '').join(' · ')
  return (
    <li>
      <button type="button" className="mx-pr-row" aria-current={open ? 'true' : undefined} onClick={() => { onOpen(pull) }}>
        <span className="mx-pr-title">{pull.title === '' ? `Pull request ${String(pull.number)}` : pull.title}</span>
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

type Props = {
  /** What the project's machine last said; null before its first answer. */
  answer: PullRequestsAnswer | null
  /** It is being asked now. */
  loading: boolean
  /** The project's machine as a sentence names it: "this computer", or the machine's name. */
  where: string
  /** The number of the one being read; null when none is. */
  openNumber?: number | null
  /** Opens a pull request to read. */
  onOpen: (pull: PullRequest) => void
  /** Asks the machine again, past the list it keeps. */
  onRefresh: () => void
  /** Starts GitHub's own sign-in on the project's machine. */
  onSignIn: () => void
}

/** The open pull requests of one project, or what stands in the way of listing them. */
export function PullRequestList({ answer, loading, where, openNumber = null, onOpen, onRefresh, onSignIn }: Props) {
  if (answer === null) return <SkeletonLines label="Reading pull requests" lines={6} className="px-2" />
  if (answer.state !== 'listed') return <PullsUnavailable answer={answer} loading={loading} where={where} onRefresh={onRefresh} onSignIn={onSignIn} />
  return (
    <>
      <div className="mx-pr-bar">
        <span role="status">{answer.more ? `First ${String(answer.items.length)} open` : `${String(answer.items.length)} open`}</span>
        <IconButton label="Refresh pull requests" disabled={loading} onClick={onRefresh}><RotateCw /></IconButton>
      </div>
      {answer.items.length === 0
        ? <PullNote title="No open pull requests" />
        : (
          <ul className="mx-pr-list" aria-label="Pull requests">
            {orderPulls(answer.items).map((pull) => <PullRow key={pull.number} pull={pull} open={pull.number === openNumber} onOpen={onOpen} />)}
          </ul>
        )}
      {answer.more && <p className="mx-inspect-note">The rest are on GitHub.</p>}
    </>
  )
}
