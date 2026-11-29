import { type Dispatch, type SetStateAction, useCallback } from 'react'
import { displayName, type SessionView } from './model/session'
import { toast } from '@/lib/toast'
import { sendTerminalInput } from '@/api/daemon'
import { isChatSession } from './model/chatSession'
import { abilitiesOf } from './model/agentAbilities'
import { interruptedStart } from './model/recentSessions'
import type { NewChatRequest } from './components/NewChatPage'

/** Answering a session that asks, resuming one that was interrupted, and typing into a session. */
export function useSessionReplies({ sessionMap, flash, showSessionById, setDismissedRestores, startAsChat }: {
  sessionMap: Map<string, SessionView>
  flash: (text: string) => void
  showSessionById: (sessionId: string) => void
  setDismissedRestores: Dispatch<SetStateAction<ReadonlySet<string>>>
  /** Opens a conversation as a chat; null in the Terminal view, where an agent is resumed in its terminal. */
  startAsChat: ((request: NewChatRequest) => Promise<void>) | null
}) {
  const sendTo = useCallback((target: SessionView, data: string) => {
    // A chat session has no terminal to type into; its answers go through the chat, by request id.
    if (isChatSession(target.conversation)) return Promise.reject(new Error('A chat session has no terminal. Use its chat.'))
    return sendTerminalInput({ id: target.id, generation: target.conversation.generation ?? 0 }, data)
  }, [])

  const answerSession = useCallback((sessionId: string, answer: 'y' | 'a' | 'n') => {
    const target = sessionMap.get(sessionId)
    if (!target) return
    // A card can outlast the question. Typing into a session that is not asking would land in its shell.
    if (target.status !== 'needs') {
      flash(`${displayName(target)} is not asking any more`)
      return
    }
    // The answer is typed into the session's own prompt; the GUI never decides for it.
    // Claude Code's permission menu numbers its choices and ignores a bare `y`; only that key is verified.
    const abilities = abilitiesOf(target.process)
    const keys = abilities.sidebarAnswerKeys[answer]
    // A key with no verified meaning, or a prompt the daemon did not mark answerable, is left to the person.
    if (keys === undefined || (abilities.sidebarNeedsAnswerable && target.ask?.answerable !== true)) {
      flash(`Answer ${displayName(target)} in its chat or terminal`)
      return
    }
    void sendTo(target, keys)
      .then(() => { flash(`Sent “${answer}” to ${displayName(target)}`) })
      .catch((error: unknown) => { toast.failed('Could not answer the session', error) })
  }, [sessionMap, sendTo, flash])


  // In the Chat view its conversation opens as a chat; otherwise the resume command is typed into the session, as you
  // would. Nothing resumes without this click.
  const resumeInterrupted = useCallback((target: SessionView) => {
    const command = target.interrupted?.resume
    if (!command) return
    const chat = startAsChat === null ? null : interruptedStart(target)
    if (startAsChat !== null && chat !== null) {
      // Only a name a person gave: the shell that came back is otherwise called after its branch.
      startAsChat(target.name === null ? chat : { ...chat, name: target.name })
        .then(() => { setDismissedRestores((current) => new Set(current).add(target.id)) })
        .catch((error: unknown) => { toast.failed('Could not resume the agent', error) })
      return
    }
    showSessionById(target.id)
    void sendTo(target, `${command}
`)
      .then(() => { setDismissedRestores((current) => new Set(current).add(target.id)) })
      .catch((error: unknown) => { toast.failed('Could not resume the agent', error) })
  }, [sendTo, setDismissedRestores, showSessionById, startAsChat])

  return { answerSession, sendTo, resumeInterrupted }
}
