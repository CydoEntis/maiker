import { useCallback, useState } from 'react'
import type { ClosedSession } from '@/api/daemon'
import { toast } from '@/lib/toast'
import type { NewChatRequest } from './model/startRequest'
import type { SessionView } from './model/session'
import { endedResume, reopenRequest } from './model/recentSessions'

/** The Recent sessions list: whether it is open, and starting a pick from it or from an ended session. */
export function useRecentSessions(startNewChat: (request: NewChatRequest) => Promise<void>, starting: boolean) {
  const [recentOpen, setRecentOpen] = useState(false)
  const begin = useCallback((request: NewChatRequest, close: () => void) => {
    // A start already under way would drop this one without a word, so the list stays and says why.
    if (starting) {
      toast.info('A session is already starting')
      return
    }
    close()
    startNewChat(request).catch((error: unknown) => { toast.failed('Could not reopen the session', error) })
  }, [startNewChat, starting])
  const reopenSession = useCallback((closed: ClosedSession) => {
    const request = reopenRequest(closed)
    if (request !== null) begin(request, () => { setRecentOpen(false) })
  }, [begin])
  // The Resume on an ended session: the same resume start, from what the app remembers of the session.
  const resumeEnded = useCallback((session: SessionView) => {
    const resume = endedResume(session)
    if (resume.kind === 'refused') toast.info(resume.why)
    else begin(resume.request, () => undefined)
  }, [begin])
  return { recentOpen, setRecentOpen, reopenSession, resumeEnded }
}
