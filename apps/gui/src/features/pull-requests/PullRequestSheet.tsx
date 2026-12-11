import { useQuery } from '@tanstack/react-query'
import { useCallback, useRef } from 'react'
import { loadPullRequest } from '@/api/pullRequests'
import { followLink } from '@/features/markdown/followLink'
import { SignInCard } from '@/features/signin/SignInCard'
import { PullRequestReader } from './PullRequestReader'
import { useGitHubSignIn } from './useGitHubSignIn'

/** How long a pull request that was read shows again without asking: the daemon keeps it that long too. */
const FRESH_FOR_MS = 60_000

type Props = {
  /** The project's folder on its own machine. */
  folder: string
  machine: number
  number: number
  /** Its github.com address, known from the list, so the way to GitHub is there whatever the read does. */
  url: string
  where: string
  onSignInThere: () => void
  signInsEnded: number
  onClose: () => void
  expand: { on: boolean; toggle: () => void }
  takeKeys?: boolean
}

/** The reader of one pull request, asking the project's machine for it. */
export function PullRequestSheet({ folder, machine, number, url, where, onSignInThere, signInsEnded, onClose, expand, takeKeys = false }: Props) {
  // Set for the one read that must go past the answer the daemon keeps for a minute.
  const fresh = useRef(false)
  const query = useQuery({
    queryKey: ['pull-request', machine, folder, number],
    queryFn: () => {
      const past = fresh.current
      fresh.current = false
      return loadPullRequest(machine, folder, number, past)
    },
    staleTime: FRESH_FOR_MS,
  })
  const { refetch } = query
  const refresh = useCallback(() => {
    fresh.current = true
    void refetch()
  }, [refetch])
  const signIn = useGitHubSignIn(machine, onSignInThere, signInsEnded, refresh)
  const shown = signIn.view
  return (
    <PullRequestReader
      number={number}
      answer={query.data ?? null}
      loading={query.isFetching}
      where={where}
      onOpenOnGitHub={() => { followLink(url) }}
      onRefresh={refresh}
      onSignIn={signIn.start}
      onClose={onClose}
      expand={expand}
      takeKeys={takeKeys}
      notice={shown === null ? undefined : <SignInCard view={shown} signedInNote="" onCancel={() => { signIn.cancel(shown.agent) }} onClose={signIn.close} onRetry={() => { signIn.begin(shown.agent) }} />}
    />
  )
}
