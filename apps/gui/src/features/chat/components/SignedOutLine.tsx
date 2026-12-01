import { CopyDetails, FeedbackButton, ProblemLine } from '@/components/ui/feedback'
import { copyText } from '@/lib/clipboard'

/** Who can sign the agent in: this window, or the person in a terminal, and where. */
export type SignInWay = { kind: 'here'; onSignIn: () => void } | { kind: 'terminal'; machine: string | null }

/**
 * The agent's latest turn failed because nobody is signed in to it (the service says so, `signed_out`). Claude and Codex on
 * this computer sign in right here; any other agent, or one on another machine, has only its own terminal to sign in from.
 * Once signed in, the message that failed is one click from going out again: both agents read the new sign-in on their
 * next message, without a restart (seen on Claude Code 2.1.333 and Codex 0.166).
 */
export function SignedOutLine({ agent, error, way, signingIn, signedIn, onSendAgain }: {
  agent: string
  error: string | null
  way: SignInWay
  /** The sign-in is under way, in the card above. */
  signingIn: boolean
  signedIn: boolean
  /** Null when there is no message to send again, or the chat cannot take one now. */
  onSendAgain: (() => void) | null
}) {
  const sendAgain = (kind: 'primary' | 'text') => onSendAgain === null ? null : <FeedbackButton kind={kind} onClick={onSendAgain}>Send again</FeedbackButton>
  if (signedIn) {
    return <ProblemLine tone="ok" title={`Signed in to ${agent}`} reason={onSendAgain === null ? 'Send your message again.' : 'Your last message did not go through.'} actions={sendAgain('primary')} />
  }
  if (signingIn) return <ProblemLine tone="working" running title={`Signing in to ${agent}…`} reason="Finish in your browser." />
  const reason = way.kind === 'here'
    ? 'Your message was not answered. Sign in, then send it again.'
    : `Your message was not answered. Run ${agent} in a terminal${way.machine === null ? '' : ` on ${way.machine}`}, sign in there, then send it again.`
  return (
    <ProblemLine
      tone="error"
      title={`${agent} is not signed in`}
      reason={reason}
      actions={(
        <>
          {way.kind === 'here' ? <><FeedbackButton kind="primary" onClick={way.onSignIn}>Sign in</FeedbackButton>{sendAgain('text')}</> : sendAgain('primary')}
          {error !== null && <CopyDetails text={error} copy={copyText} className="mx-fb-end" />}
        </>
      )}
    />
  )
}
