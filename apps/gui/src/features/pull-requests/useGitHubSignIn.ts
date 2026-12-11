import { useEffect, useRef } from 'react'
import { LOCAL_MACHINE } from '@/api/machines'
import { useAgentSignIn } from '@/features/signin/useAgentSignIn'

/**
 * GitHub's sign-in from the pull request views. On this computer it runs through the daemon and `view` is what its card
 * shows; another machine's runs in a terminal there (`onSignInThere`), where this window cannot show its code. `refresh`
 * runs when either one ends.
 */
export function useGitHubSignIn(machine: number, onSignInThere: () => void, signInsEnded: number, refresh: () => void) {
  const signIn = useAgentSignIn(refresh)
  const seenSignIns = useRef(signInsEnded)
  useEffect(() => {
    if (seenSignIns.current === signInsEnded) return
    seenSignIns.current = signInsEnded
    refresh()
  }, [signInsEnded, refresh])
  const start = () => { if (machine === LOCAL_MACHINE) signIn.begin('github'); else onSignInThere() }
  return { ...signIn, start }
}
