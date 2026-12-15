import { useCallback, useMemo, useState } from 'react'
import { closeSession, markSeenOnDaemon, sendWhenAgentReady } from '@/api/daemon'
import { LOCAL_MACHINE } from '@/api/machines'
import { terminalSendOperation } from '@/features/agents/sendOperation'
import { confirmAsk } from '@/features/confirm/confirm'
import type { Confirm } from '@/features/confirm/useConfirm'
import type { TurnSpan } from '@/features/inspect/turnRange'
import { mergeWorktree, removeWorktrees } from '@/features/worktrees/api'
import { toast } from '@/lib/toast'
import { fanOutBranches, fanOutRequests, membersOf, othersOf, readFanOuts, writeFanOuts, type FanOut, type FanOutAgent } from './model/fanOut'
import { reviewQueue } from './model/reviewQueue'
import type { SessionView } from './model/session'
import { rowTitle } from './model/sidebar'
import type { NewChatRequest, NewChatStartOptions } from './model/startRequest'

/** Where a fan-out starts: a project's folder on this computer, and its name. */
export type FanOutTarget = { folder: string; project: string }

/**
 * The review queue and fan-out (MAITTY-694): what is open, and each step, done against the daemons and this computer's
 * git. Every failure is said with its reason; nothing is retried behind the person's back.
 */
export function useReviewAndFanOut({ sessions, sessionMap, startNewChat, openTurnChanges, confirm }: {
  sessions: SessionView[]
  sessionMap: Map<string, SessionView>
  startNewChat: (request: NewChatRequest, options?: NewChatStartOptions) => Promise<void>
  openTurnChanges: (sessionId: string, turn: TurnSpan | null) => void
  confirm: Confirm
}) {
  const [reviewOpen, setReviewOpen] = useState(false)
  const [fanOutAt, setFanOutAt] = useState<FanOutTarget | null>(null)
  const [comparing, setComparing] = useState<FanOut | null>(null)
  const [fans, setFans] = useState<FanOut[]>(() => readFanOuts())
  const reviewItems = useMemo(() => reviewQueue(sessions), [sessions])

  const approve = useCallback((id: string) => {
    void markSeenOnDaemon({ id }).catch((error: unknown) => { toast.failed('Could not mark it reviewed', error) })
  }, [])

  const merge = useCallback((id: string) => {
    const session = sessionMap.get(id)
    if (session?.checkout == null) return
    void mergeWorktree(session.checkout, LOCAL_MACHINE).then((said) => {
      toast.success(said)
      approve(id)
    }, (error: unknown) => { toast.failed(`Could not merge ${session.branch ?? 'its branch'}`, error) })
  }, [sessionMap, approve])

  const feedback = useCallback((id: string, text: string) => {
    const name = sessionMap.get(id)
    void sendWhenAgentReady(id, text, terminalSendOperation()).then(
      () => { toast.success(`Sent to ${name === undefined ? 'the agent' : rowTitle(name)}`) },
      (error: unknown) => { toast.failed('Could not send the feedback', error) },
    )
  }, [sessionMap])

  const startFanOut = useCallback((target: FanOutTarget, prompt: string, agents: FanOutAgent[]) => {
    setFanOutAt(null)
    const taken = sessions.flatMap((session) => (session.branch === null ? [] : [session.branch]))
    const branches = fanOutBranches(prompt, agents.length, taken)
    const fan: FanOut = { id: `fan-${String(Date.now())}`, prompt, folder: target.folder, branches, at: Date.now() }
    const kept = [...fans, fan]
    setFans(kept)
    writeFanOuts(kept)
    setComparing(fan)
    void (async () => {
      let failed = 0
      let lastError: unknown = null
      // One after another: each makes a worktree of the same repository, and git takes one at a time.
      for (const request of fanOutRequests(target.folder, prompt, agents, branches)) {
        try {
          await startNewChat(request, { background: true })
        } catch (error) {
          failed += 1
          lastError = error
        }
      }
      if (failed > 0) toast.failed(failed === agents.length ? 'Could not start the fan-out' : `Started ${String(agents.length - failed)} of ${String(agents.length)} agents`, lastError)
    })()
  }, [sessions, fans, startNewChat])

  const keep = useCallback((fan: FanOut, id: string) => {
    const kept = sessionMap.get(id)
    const others = othersOf(fan, id, sessions)
    const otherBranches = membersOf(fan, sessions).filter((member) => member.id !== id).flatMap((member) => (member.branch === null ? [] : [member.branch]))
    const forget = () => {
      const left = fans.filter((f) => f.id !== fan.id)
      setFans(left)
      writeFanOuts(left)
      setComparing(null)
    }
    if (others.folders.length === 0) {
      forget()
      return
    }
    confirm(confirmAsk('keep-fan-out', { kept: kept?.branch ?? 'this one', others: otherBranches }), () => {
      forget()
      void (async () => {
        // Its sessions first: a worktree something runs in is never removed.
        for (const sessionId of others.sessions) {
          const session = sessionMap.get(sessionId)
          if (session !== undefined) await closeSession(session.conversation)
        }
        const removed = await removeWorktrees(others.folders.map((path) => ({ path, force: true })), LOCAL_MACHINE)
        const stayed = removed?.kept ?? []
        if (stayed.length > 0) toast.warning(`Not removed: ${stayed.map((stay) => `${stay.path} (${stay.why})`).join(', ')}`)
        else toast.success(`Kept ${kept?.branch ?? 'one'}; removed ${String(others.folders.length)} other ${others.folders.length === 1 ? 'worktree' : 'worktrees'}`)
      })().catch((error: unknown) => { toast.failed('Could not remove the other worktrees', error) })
    })
  }, [sessionMap, sessions, fans, confirm])

  const readChanges = useCallback((id: string) => {
    setComparing(null)
    openTurnChanges(id, null)
  }, [openTurnChanges])

  // One object while nothing in it changes: the command palette's list is worked out again only when it does.
  return useMemo(() => ({
    reviewOpen, setReviewOpen, reviewItems, approve, merge, feedback, readTurn: openTurnChanges,
    fanOutAt, setFanOutAt, startFanOut, fans, comparing, setComparing, keep, readChanges,
  }), [reviewOpen, reviewItems, approve, merge, feedback, openTurnChanges, fanOutAt, startFanOut, fans, comparing, keep, readChanges])
}
