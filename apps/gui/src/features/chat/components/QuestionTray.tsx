import type { ApprovalEvent } from '../chatEvents'
import { approvalRows, HELPERS_ROWS, REMEMBER_ROW, type ApprovalRowId, type HelpersChoice } from '../answerRows'
import { AnswerList } from './AnswerList'
import type { ApprovalActions } from './ApprovalCard'
import { FileBadge } from './cardParts'
import { UserInputForm } from './UserInputForm'
import { WaitingCard } from './WaitingCard'
import { agentLabel } from '@/features/workspace/model/session'

const TITLE: Record<ApprovalEvent['approvalKind'], string> = {
  Command: 'Wants to run a command',
  FileChange: 'Wants to change files',
  Permission: 'Is requesting additional permissions',
  UserInput: 'Needs your input',
}

/** What a session wants to start helpers for, and the way to answer. */
export type HelperAsk = {
  readonly tasks: readonly string[]
  readonly answer: (choice: HelpersChoice) => void
}

/**
 * A session asking to start helpers (ADR 0016), in the stack over the message box: the tasks, one numbered line each,
 * what a helper gets, and the answers. Nothing starts until the person answers. The request names no agent per task,
 * so none is drawn: the head says who asks.
 */
export function HelpersTray({ ask, online, agent }: { ask: HelperAsk; online: boolean; agent?: string }) {
  const count = ask.tasks.length
  return (
    <WaitingCard
      label="Wants to start helpers"
      title={`Wants to start ${String(count)} helper${count === 1 ? '' : 's'}`}
      aside={agent === undefined ? undefined : agentLabel(agent)}
      flush
      answers={<AnswerList label="Answers" rows={HELPERS_ROWS} disabled={!online} onPick={ask.answer} />}
    >
      <ol className="mx-waiting-tasks">
        {ask.tasks.map((task, index) => (
          // A task can be asked twice in one request, so its place is part of its key.
          <li key={`${String(index)}-${task}`}><span className="mx-waiting-task-number" aria-hidden="true">{index + 1}</span><span className="mx-waiting-task-text">{task}</span></li>
        ))}
      </ol>
      <p className="mx-waiting-tasks-note">Each gets its own worktree and branch. They work at the same time.</p>
    </WaitingCard>
  )
}

/** What a request would run or touch: the command on a well, or one badge per file. */
function RequestDetail({ event }: { event: ApprovalEvent }) {
  if (event.command !== null && event.command !== '') {
    return <pre className="mx-waiting-command"><span className="mx-step-prompt" aria-hidden="true">$ </span>{event.command}</pre>
  }
  if (event.changes.length === 0) return null
  return <div className="mx-waiting-files">{event.changes.map((change) => <FileBadge key={change.path} path={change.path} />)}</div>
}

/** A request the daemon holds for a chat it runs: answered by its id, never by typing. */
export function ApprovalTray({ event, actions, agent }: { event: ApprovalEvent; actions: ApprovalActions | null; agent?: string }) {
  const reason = event.reason !== null && event.reason !== '' ? <p className="mx-waiting-text">{event.reason}</p> : null
  const label = `Approval: ${TITLE[event.approvalKind]}`
  if (event.approvalKind === 'UserInput') {
    return (
      <WaitingCard label={label} title={agent === undefined ? TITLE.UserInput : `${agentLabel(agent)} needs your input`}>
        {reason}
        {actions !== null && event.questions.length > 0
          ? <UserInputForm questions={event.questions} busy={actions.busy} onSubmit={(answers) => { actions.answerInput(event.requestId, answers) }} />
          : <p className="mx-waiting-note">Only the agent's terminal can take this answer.</p>}
      </WaitingCard>
    )
  }
  const hasCommand = event.command !== null && event.command !== ''
  const pick = (id: ApprovalRowId) => {
    if (actions === null) return
    if (id === REMEMBER_ROW) actions.remember?.(event.requestId)
    else actions.answer(event.requestId, id)
  }
  return (
    <WaitingCard
      label={label}
      title={event.approvalKind === 'FileChange' && event.changes.length > 0 ? `Wants to change ${String(event.changes.length)} ${event.changes.length === 1 ? 'file' : 'files'}` : TITLE[event.approvalKind]}
      aside={agent === undefined ? undefined : agentLabel(agent)}
      flush={hasCommand && reason === null}
      answers={actions === null ? undefined : <AnswerList label="Answers" rows={approvalRows(event, actions.remember !== undefined)} disabled={actions.busy} onPick={pick} />}
      foot={actions === null ? <span className="mx-waiting-note">Only the agent's terminal can take this answer.</span> : undefined}
    >
      {reason}
      <RequestDetail event={event} />
    </WaitingCard>
  )
}
