import type { ReactNode } from 'react'
import { ExternalLink, RotateCw } from 'lucide-react'
import { Button } from '@/components/ui/button'
import { IconButton } from '@/components/ui/icon-button'
import type { PullRemark, PullRequestAnswer, PullRequestDetail } from '@/api/pullRequests'
import { Markdown } from '@/features/markdown/components/Markdown'
import { Icon } from '@/features/workspace/components/glyphs'
import { CHECK_MARKS } from './checkMarks'
import { checkCounts, checkStanding, dayOf, orderChecks, REMARK_WORDS, stateWord } from './model'
import { githubParts, type GitHubPart } from './githubText'
import { PullFiles } from './PullFiles'
import { PullPageSkeleton } from './PullSkeletons'
import { PullsUnavailable } from './PullStates'
import './pull-requests.css'

function Parts({ parts }: { parts: readonly GitHubPart[] }) {
  return parts.map((part, index) => (part.kind === 'text'
    ? <Markdown key={index} text={part.text} className="mx-prv-text" />
    : <details key={index} className="mx-prv-fold" open={part.open}><summary>{part.summary}</summary><Parts parts={part.parts} /></details>))
}

/** Markdown someone on GitHub wrote, drawn by the reader that makes elements and never HTML. */
function Written({ text, cut, empty }: { text: string; cut: boolean; empty: string }) {
  const parts = githubParts(text)
  return (
    <>
      {parts.length === 0 ? (empty === '' ? null : <p className="mx-prv-quiet">{empty}</p>) : <Parts parts={parts} />}
      {cut && <p className="mx-prv-quiet">The rest of this is on GitHub.</p>}
    </>
  )
}

function Checks({ checks }: { checks: PullRequestDetail['checks'] }) {
  return (
    <section className="mx-prv-section" aria-label="Checks">
      <h3>Checks <span>{checks.length === 0 ? 'None' : checkCounts(checks)}</span></h3>
      {checks.length > 0 && (
        <ul className="mx-prv-checks">
          {orderChecks(checks).map((check, index) => {
            const standing = checkStanding({ checks: check.state })
            const Mark = CHECK_MARKS[standing.tone]
            return (
              <li key={`${check.name}-${String(index)}`} className={`mx-pr-checks is-${standing.tone}`}>
                <Mark role="img" aria-label={check.state} />
                <span>{check.name === '' ? 'Unnamed check' : check.name}</span>
              </li>
            )
          })}
        </ul>
      )}
    </section>
  )
}

function Remark({ remark }: { remark: PullRemark }) {
  const day = dayOf(remark.at)
  return (
    <li className="mx-prv-remark">
      <p className="mx-prv-remark-who">
        <b>{remark.author === '' ? 'Someone' : remark.author}</b> <span className={`is-${remark.kind}`}>{REMARK_WORDS[remark.kind]}</span>
        {day !== '' && <span> · {day}</span>}
      </p>
      <Written text={remark.body} cut={remark.bodyCut} empty="" />
    </li>
  )
}

function Detail({ pull }: { pull: PullRequestDetail }) {
  const state = stateWord(pull)
  const opened = dayOf(pull.createdAt)
  return (
    <article className="mx-prv-page">
      <h2 className="mx-prv-title">{pull.title === '' ? `Pull request ${String(pull.number)}` : pull.title} <span>#{pull.number}</span></h2>
      <p className="mx-prv-meta">
        <span className={`mx-prv-state is-${state.tone}`}>{state.text}</span>
        <span><b>{pull.author === '' ? 'Someone' : pull.author}</b>{opened === '' ? '' : ` opened this on ${opened}`}</span>
      </p>
      <p className="mx-prv-meta">
        <code>{pull.head}</code>
        <span aria-label="into">→</span>
        <code>{pull.base}</code>
        {pull.conflicting && <span className="mx-prv-warn">Has conflicts</span>}
        {pull.review === 'approved' && <span>Approved</span>}
        {pull.review === 'changes-requested' && <span className="mx-prv-warn">Changes requested</span>}
        {pull.review === 'required' && <span>Waiting for review</span>}
      </p>
      <section className="mx-prv-section" aria-label="Description">
        <h3>Description</h3>
        <Written text={pull.body} cut={pull.bodyCut} empty="No description." />
      </section>
      <Checks checks={pull.checks} />
      <section className="mx-prv-section" aria-label="Comments and reviews">
        <h3>Comments and reviews <span>{pull.remarks.length + pull.remarksLeftOut}</span></h3>
        {pull.remarksLeftOut > 0 && <p className="mx-prv-quiet">{pull.remarksLeftOut} older ones are on GitHub.</p>}
        {pull.remarks.length === 0
          ? <p className="mx-prv-quiet">No comments or reviews yet.</p>
          : <ul className="mx-prv-remarks">{pull.remarks.map((remark, index) => <Remark key={`${remark.at}-${String(index)}`} remark={remark} />)}</ul>}
      </section>
      <PullFiles pull={pull} />
    </article>
  )
}

type Props = {
  number: number
  /** What the project's machine last said of it; null before its first answer. */
  answer: PullRequestAnswer | null
  /** It is being asked now. */
  loading: boolean
  /** The project's machine as a sentence names it: "this computer", or the machine's name. */
  where: string
  /** Opens its page on GitHub, in the browser. */
  onOpenOnGitHub: () => void
  onRefresh: () => void
  onSignIn: () => void
  onClose: () => void
  /** The sheet's full screen button. */
  expand: { on: boolean; toggle: () => void }
  /** The close button takes the keys as the reader opens, where Esc would otherwise go elsewhere. */
  takeKeys?: boolean
  /** The sign-in's card, while one runs. */
  notice?: ReactNode
}

/** One pull request, to read: nothing here comments, approves or merges. */
export function PullRequestReader({ number, answer, loading, where, onOpenOnGitHub, onRefresh, onSignIn, onClose, expand, takeKeys = false, notice }: Props) {
  return (
    <section className="mx-pane is-doc mx-prv" aria-label={`Pull request ${String(number)}`} aria-busy={loading}>
      <header className="mx-prv-bar">
        <h3 className="mx-pane-title">Pull request #{number}</h3>
        <span className="mx-spacer" />
        <Button type="button" variant="ghost" size="sm" className="bg-(--m-card)" onClick={onOpenOnGitHub}><ExternalLink aria-hidden="true" />Open on GitHub</Button>
        <IconButton label="Refresh pull request" disabled={loading} onClick={onRefresh}><RotateCw /></IconButton>
        <IconButton label={expand.on ? 'Narrow the pull request' : 'Widen the pull request'} tip={expand.on ? 'Exit full screen' : 'Full screen'} aria-pressed={expand.on} onClick={expand.toggle}><Icon name="maximize" /></IconButton>
        <IconButton label="Close pull request" tip="Close (Esc)" autoFocus={takeKeys} onClick={onClose}><Icon name="close" /></IconButton>
      </header>
      <div className="mx-prv-scroll">
        {notice}
        {answer === null
          ? <PullPageSkeleton />
          : answer.state === 'read'
            ? <Detail key={answer.pull.number} pull={answer.pull} />
            : <PullsUnavailable answer={answer} loading={loading} where={where} onRefresh={onRefresh} onSignIn={onSignIn} />}
      </div>
    </section>
  )
}
