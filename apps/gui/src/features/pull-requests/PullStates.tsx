import type { ReactNode } from 'react'
import { AlertTriangle, GitPullRequest } from 'lucide-react'
import { Button } from '@/components/ui/button'
import type { PullRequestsAnswer } from '@/api/pullRequests'
import { explainPullsFailure } from './model'

/** Where GitHub gives out its command line. */
const GH_SITE = 'cli.github.com'

/** A state with nothing to show: a mark, a title, one plain paragraph, the raw detail when there is one, and what to do. */
export function PullNote({ title, children, action, detail, failed = false }: { title: string; children?: ReactNode; action?: ReactNode; detail?: string; failed?: boolean }) {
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
  /** What stands in the way, as the project's machine said it. */
  answer: Exclude<PullRequestsAnswer, { state: 'listed' }>
  loading: boolean
  /** The project's machine as a sentence names it: "this computer", or the machine's name. */
  where: string
  onRefresh: () => void
  onSignIn: () => void
}

/** Why pull requests cannot be read, for the list and for a single one, with the way out. */
export function PullsUnavailable({ answer, loading, where, onRefresh, onSignIn }: Props) {
  const again = <Button type="button" variant="ghost" disabled={loading} onClick={onRefresh}>{loading ? 'Checking…' : 'Check again'}</Button>
  const signIn = <Button type="button" onClick={onSignIn}>Sign in to GitHub</Button>
  switch (answer.state) {
    case 'not-installed':
      return <PullNote title="GitHub’s command line is not installed" action={again}>Maiker reads pull requests with gh on {where}. Get it from {GH_SITE}, then sign in.</PullNote>
    case 'not-signed-in':
      return <PullNote title="Not signed in to GitHub" action={<>{signIn}{again}</>}>Nobody is signed in to GitHub on {where}, so its pull requests can’t be read.</PullNote>
    case 'not-on-github':
      return <PullNote title="This project is not on GitHub">Pull requests show here for a project with a GitHub remote.</PullNote>
    case 'failed': {
      const failure = explainPullsFailure(answer.why, where)
      return <PullNote failed title={failure.title} detail={failure.detail} action={<>{failure.signIn && signIn}{again}</>}>{failure.body}</PullNote>
    }
  }
}
