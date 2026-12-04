import type { ChatLink } from '@/features/workspace/model/chatView'
import type { OpenFile } from '../openFile'
import type { ChatItemContext } from './ChatItems'
import type { SecretAsk, SessionStatus } from '@/features/workspace/model/session'
import type { SubagentView } from '@/features/workspace/model/subagents'
import { ChatSession, type WindowActions } from './ChatSession'
import type { HelperAsk } from './QuestionTray'
import type { SessionPlace } from './SessionBar'
import type { EndedActions } from './Composer'
import type { SessionUsage } from '../usageStrip'
import type { ChatProblem } from '../problem'
import type { ForkPlace, RewindPlace } from '../editFromHere'
import type { FileSearchPlace } from '../fileMention'

export type ChatPaneProps = {
  /** The agent as the daemon names it; over ACP it may be any agent. */
  agent: string
  link: ChatLink
  /** The session's folder, so file names read relative to it. */
  root?: string | null
  /** Shows a file's diff, or a turn's, in the Changes panel. */
  onOpenDiff?: ChatItemContext['openDiff']
  /** Opens a file a reply names, at its line when it gave one. */
  onOpenFile?: OpenFile | null
  /** The helpers the session waits on the person to allow (`ChatSession`). */
  helperAsk?: HelperAsk | undefined
  /** The secrets the session's agent asked for, and the machine it is on (`ChatSession`). */
  secretAsks?: readonly SecretAsk[]
  machine?: number
  /** The session's id, so what is typed before its agent is ready is kept for it. */
  sessionId?: string
  /** The pane's live status, from the sidebar's source. */
  paneStatus?: SessionStatus
  /** Helpers keeping the session working after the agent's own turn ended (`Session.helpersOnly`). */
  helpersOnly?: number
  /** A chat whose own turn is over while its sub agents run (`chatFreeForSubagents`). */
  freeForSubagents?: boolean
  /** A chat whose reply has ended while its checks run (`Session.checking`). */
  checking?: boolean
  /** The computer is connected to the daemon. */
  online: boolean
  /** What the session's agent reported using (context, plan limits), for the strip under the message box. */
  usage?: SessionUsage | undefined
  /** A subagent whose own chat shows instead of the session's, and the way back. */
  subagent?: SubagentView | null
  /** What the runtime lists the session's helpers as doing, for the helpers line above the message box. */
  subagents?: readonly SubagentView[]
  onBackToMain?: () => void
  /** What is wrong with the chat, for the banner over its message box. */
  problem?: ChatProblem | null
  /** The effort the agent's own files say it runs at. */
  effort?: string | null | undefined
  /** Where a sent message's Edit from here restores the files from. */
  rewind?: RewindPlace | undefined
  /** Where its messages fork and rewind the agent's conversation. */
  fork?: ForkPlace | undefined
  /** Where an `@` in the message box looks for files. */
  fileSearch?: FileSearchPlace | undefined
  /** Leaves out runs of reads and searches that succeeded (the desktop setting). */
  hideSuccessfulTools?: boolean
  /** The window's screens a command opens instead of Claude Code's menu. */
  windowActions?: WindowActions | undefined
  /** The pane is in a tab kept out of sight: its chat stays mounted but reads nothing. */
  paused?: boolean
  /** Where the session runs, for the row under the message box. */
  place?: SessionPlace | undefined
  /** Set once the session has ended: the message box gives way to a read-only line with Resume and New session here. */
  ended?: EndedActions | undefined
}

/** The chat card of a pane. */
export function ChatPane(props: ChatPaneProps) {
  return (
    <section className="mx-chat-layer" aria-label="Chat">
      <ChatSession
        key={props.link.conversation}
        link={props.link}
        agent={props.agent}
        online={props.online}
        paused={props.paused ?? false}
        root={props.root ?? null}
        onOpenDiff={props.onOpenDiff ?? null}
        onOpenFile={props.onOpenFile ?? null}
        helperAsk={props.helperAsk}
        {...(props.secretAsks === undefined ? {} : { secretAsks: props.secretAsks })}
        {...(props.machine === undefined ? {} : { machine: props.machine })}
        subagent={props.subagent ?? null}
        {...(props.subagents === undefined ? {} : { subagents: props.subagents })}
        {...(props.usage === undefined ? {} : { usage: props.usage })}
        {...(props.onBackToMain === undefined ? {} : { onBackToMain: props.onBackToMain })}
        problem={props.problem ?? null}
        place={props.place}
        ended={props.ended}
        effort={props.effort ?? null}
        hideSuccessfulTools={props.hideSuccessfulTools ?? false}
        {...(props.rewind === undefined ? {} : { rewind: props.rewind })}
        {...(props.fork === undefined ? {} : { fork: props.fork })}
        {...(props.fileSearch === undefined ? {} : { fileSearch: props.fileSearch })}
        {...(props.sessionId === undefined ? {} : { sessionId: props.sessionId })}
        {...(props.paneStatus === undefined ? {} : { paneStatus: props.paneStatus })}
        {...(props.helpersOnly === undefined ? {} : { helpersOnly: props.helpersOnly })}
        {...(props.freeForSubagents === undefined ? {} : { freeForSubagents: props.freeForSubagents })}
        {...(props.checking === undefined ? {} : { checking: props.checking })}
        {...(props.windowActions === undefined ? {} : { windowActions: props.windowActions })}
      />
    </section>
  )
}
