import { useCallback, useState } from 'react'
import { stopElsewhere, type ClosedSession, type ImportableChat } from '@/api/daemon'
import { confirmAsk } from '@/features/confirm/confirm'
import type { Confirm } from '@/features/confirm/useConfirm'
import { toast } from '@/lib/toast'
import { hostOf, importStart, savedName } from './model/importSessions'
import type { NewChatRequest, NewChatStartOptions } from './model/startRequest'
import type { SessionView } from './model/session'
import { endedResume, reopenRequest } from './model/recentSessions'

/**
 * The Recent sessions list and Bring in sessions: whether each is open, and starting a pick from them or from an ended
 * session.
 */
export function useRecentSessions(startNewChat: (request: NewChatRequest, options?: NewChatStartOptions) => Promise<void>, starting: boolean, confirm: Confirm) {
  const [recentOpen, setRecentOpen] = useState(false)
  const [importOpen, setImportOpen] = useState(false)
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
  // Each picked session starts in the background, one after another, so the window stays where it is; one that fails is
  // counted and the rest still start. One running elsewhere is stopped there first, after one question naming them all:
  // two copies of a conversation would write to one file.
  const importSessions = useCallback((picked: readonly ImportableChat[]) => {
    if (starting) {
      toast.info('A session is already starting')
      return
    }
    const bringIn = () => {
      setImportOpen(false)
      void (async () => {
        let failed = 0
        let lastError: unknown = null
        for (const chat of picked) {
          const request = importStart(chat)
          try {
            if (request === null) throw new Error('This session cannot be resumed from here')
            if (chat.running != null && !await stopElsewhere(chat.running)) throw new Error('The Maiker service needs a restart to stop a session running elsewhere')
            await startNewChat(request, { background: true })
          } catch (error) {
            failed += 1
            lastError = error
          }
        }
        const brought = picked.length - failed
        if (failed > 0) toast.failed(failed === picked.length ? 'Could not bring in the sessions' : `Brought in ${String(brought)}, but ${String(failed)} could not start`, lastError)
        else toast.success(brought === 1 ? 'Brought in 1 session' : `Brought in ${String(brought)} sessions`)
      })()
    }
    const moving = picked.filter((chat) => chat.running != null)
    if (moving.length === 0) bringIn()
    else confirm(confirmAsk('stop-elsewhere', { names: moving.map((chat) => savedName(chat.saved)), hosts: [...new Set(moving.map(hostOf))] }), bringIn)
  }, [startNewChat, starting, confirm])
  return { recentOpen, setRecentOpen, reopenSession, resumeEnded, importOpen, setImportOpen, importSessions }
}
