import { useCallback, useState } from 'react'
import type { Arrangement } from './model/layout'
import { fileUnder, pullDismissed, type OpenPull } from './model/pullSheet'
import type { SessionView } from './model/session'

/**
 * The pull request open to read. `shownPull` is it while its session and project are the ones in front; another
 * session's waits there until you come back.
 */
export function useOpenPull(tab: Arrangement | undefined, session: SessionView | undefined, panelOpen: boolean) {
  const [pull, setPull] = useState<OpenPull | null>(null)
  const under = fileUnder(tab)
  // Adjusted while rendering, so the sheet never draws for a frame over what replaced it.
  const done = pull !== null && pullDismissed(pull, { sessionId: session?.id, panelOpen, under })
  if (done) setPull(null)
  const shownPull = pull !== null && !done && session !== undefined && pull.sessionId === session.id && pull.machine === session.machine && pull.folder === (session.repoRoot ?? session.cwd) ? pull : null
  const openPull = useCallback((next: Omit<OpenPull, 'max' | 'over'>) => {
    // Another one picked while reading full screen stays full screen.
    setPull((current) => ({ ...next, max: current?.max ?? false, over: under }))
  }, [under])
  const closePull = useCallback(() => { setPull(null) }, [])
  const togglePullMax = useCallback(() => { setPull((current) => (current === null ? null : { ...current, max: !current.max })) }, [])
  return { shownPull, openPull, closePull, togglePullMax }
}
