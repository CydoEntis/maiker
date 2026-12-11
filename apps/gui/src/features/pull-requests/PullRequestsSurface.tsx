import { useQuery } from '@tanstack/react-query'
import { useCallback, useRef } from 'react'
import { loadPullRequests, type PullRequest } from '@/api/pullRequests'
import { SignInCard } from '@/features/signin/SignInCard'
import { PullRequestList } from './PullRequestList'
import { useGitHubSignIn } from './useGitHubSignIn'

/** How often the list is read again while it is on screen: five minutes. */
const PULLS_REFRESH_MS = 300_000

/** The list is kept this long after it closes, so opening it again shows it at once while GitHub is asked afresh. */
const PULLS_KEEP_MS = 3_600_000

type Props = {
  /** The project's folder on its own machine. */
  folder: string
  machine: number
  /** The machine as a sentence names it: "this computer", or the machine's name. */
  where: string
  /** Runs GitHub's sign-in in a terminal on another machine, where this window cannot show its code. */
  onSignInThere: () => void
  /** Counts the terminal sign-ins that have ended: each one is a reason to read the list again. */
  signInsEnded: number
  /** The number of the pull request being read; null when none is. */
  openNumber: number | null
  /** Opens a pull request to read. */
  onOpen: (pull: PullRequest) => void
}

/**
 * The side panel's Pull requests surface: the open pull requests of the session's project, read by the project's own
 * machine, where `gh` and its sign-in are. Nothing is asked while the surface is closed. On this computer a sign-in
 * runs through the daemon and shows its code and link here.
 */
export function PullRequestsSurface({ folder, machine, where, onSignInThere, signInsEnded, openNumber, onOpen }: Props) {
  // Set for the one read that must go past the list the daemon keeps for a minute.
  const fresh = useRef(false)
  const pulls = useQuery({
    queryKey: ['pull-requests', machine, folder],
    queryFn: () => {
      const past = fresh.current
      fresh.current = false
      return loadPullRequests(machine, folder, past)
    },
    refetchInterval: PULLS_REFRESH_MS,
    gcTime: PULLS_KEEP_MS,
  })
  const { refetch } = pulls
  const refresh = useCallback(() => {
    fresh.current = true
    void refetch()
  }, [refetch])
  const signIn = useGitHubSignIn(machine, onSignInThere, signInsEnded, refresh)
  const shown = signIn.view
  return (
    <div className="mx-pr" aria-busy={pulls.isFetching}>
      {shown !== null && <SignInCard view={shown} signedInNote="" onCancel={() => { signIn.cancel(shown.agent) }} onClose={signIn.close} onRetry={() => { signIn.begin(shown.agent) }} />}
      <PullRequestList
        answer={pulls.data ?? null}
        loading={pulls.isFetching}
        where={where}
        openNumber={openNumber}
        onOpen={onOpen}
        onRefresh={refresh}
        onSignIn={signIn.start}
      />
    </div>
  )
}
