import { act, cleanup, render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { FAKE_CONVERSATION, FakeDaemonHistory } from '../fakeDaemonHistory'
import { forgetComposers } from '../composerStore'
import { forgetFirstMessages } from '../firstMessage'
import { announceOutsideSend } from '../outsideSends'
import { ACTIVE_POLL_MS, forgetChatFeeds, IDLE_POLL_MS } from '../useChatFeed'
import type { SessionStatus } from '@/features/workspace/model/session'
import { ChatSession } from './ChatSession'

const fake = vi.hoisted(() => ({
  current: null as null | { read: (cursor: never) => Promise<unknown> },
  submitMessage: vi.fn<(conversation: { id: string; generation: number }, operation: number, text: string) => Promise<unknown>>(),
}))

vi.mock('@/api/daemon', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/api/daemon')>()),
  submitMessage: fake.submitMessage,
  readConversationPage: (_id: number, cursor: unknown) => {
    if (fake.current === null) throw new Error('no fake daemon')
    return fake.current.read(cursor as never)
  },
}))

beforeEach(() => {
  vi.useFakeTimers({ shouldAdvanceTime: true })
  forgetChatFeeds()
  forgetComposers()
  forgetFirstMessages()
  fake.submitMessage.mockReset().mockResolvedValue({})
})

afterEach(() => {
  cleanup()
  vi.useRealTimers()
  fake.current = null
})

/** Long enough for any reply in these tests to be typed in: the reply catches up within a few seconds. */
const TYPED_IN_MS = 3_000

const LINK = { conversation: FAKE_CONVERSATION, generation: 1 }

async function settle(ms = 0) {
  await act(async () => { await vi.advanceTimersByTimeAsync(ms) })
}

function open(status: 'Idle' | 'Working' = 'Idle') {
  const daemon = new FakeDaemonHistory()
  daemon.status = status
  daemon.upsert(daemon.message('t1', 'u1', 'User', 'earlier'))
  fake.current = daemon
  const user = userEvent.setup({ advanceTimers: (ms) => vi.advanceTimersByTime(ms) })
  const element = (paneStatus?: SessionStatus, helpersOnly = 0) => <ChatSession link={LINK} agent="claude" online helpersOnly={helpersOnly} {...(paneStatus === undefined ? {} : { paneStatus })} />
  const view = render(element())
  return { daemon, user, setPaneStatus: (paneStatus: SessionStatus, helpersOnly = 0) => { view.rerender(element(paneStatus, helpersOnly)) } }
}

describe('how the chat feels while it waits', () => {

  it('draws a message at once when it is sent, and once only when the history has it', async () => {
    const { daemon, user } = open()
    await settle()

    await user.type(screen.getByRole('textbox', { name: 'Message Claude' }), 'hello there{Enter}')
    await settle()

    expect(fake.submitMessage).toHaveBeenCalledOnce()
    expect(screen.getByLabelText('Sending')).toHaveTextContent('hello there')

    // The agent writes its file: the real message replaces the drawn one, and there is only one.
    daemon.upsert(daemon.message('t1', 'u2', 'User', 'hello there'))
    await settle(IDLE_POLL_MS)

    expect(screen.queryByLabelText('Sending')).not.toBeInTheDocument()
    expect(screen.getAllByText('hello there')).toHaveLength(1)
  })

  it('takes a message the agent joined to the one before it as sent', async () => {
    const { daemon, user } = open()
    await settle()
    await user.type(screen.getByRole('textbox', { name: 'Message Claude' }), 'then the integrations{Enter}')
    await settle()

    daemon.upsert(daemon.message('t1', 'u2', 'User', 'set it up\nthen the integrations'))
    await settle(IDLE_POLL_MS)

    expect(screen.queryByLabelText('Sending')).not.toBeInTheDocument()
  })

  it('stops saying the agent is thinking on a message sent from outside the box after a few seconds, when its own status does not, while the message stays', async () => {
    open()
    await settle()
    act(() => { announceOutsideSend(FAKE_CONVERSATION, 'hello there') })
    await settle()
    expect(screen.getByText('Thinking')).toBeInTheDocument()

    await settle(4_100)

    expect(screen.queryByText('Thinking')).not.toBeInTheDocument()
    expect(screen.getByLabelText('Sending')).toHaveTextContent('hello there')
  })

  it('reads again as a turn ends, so the last words are not left to the slow idle poll', async () => {
    const { daemon } = open('Working')
    await settle()
    expect(screen.getByText('Thinking')).toBeInTheDocument()

    // The turn ends; the agent's last message is written a moment after the status changes.
    daemon.status = 'Idle'
    await settle(ACTIVE_POLL_MS + 1)
    daemon.upsert(daemon.message('t1', 'a1', 'Assistant', 'the answer'))
    await settle(700 + TYPED_IN_MS)

    expect(screen.getByText('the answer')).toBeInTheDocument()
  })

  it('draws the running turn as it streams in: its steps at once and its reply typed in, over one working line', async () => {
    const { daemon } = open('Working')
    daemon.upsert(daemon.message('t2', 'u2', 'User', 'fix the build'))
    await settle()
    // Nothing of the turn yet: the working line alone says what the agent is doing.
    expect(screen.getByText('Thinking')).toBeInTheDocument()

    daemon.upsert(daemon.tool('t2', 'c1', 'pnpm build', 'error: lockfile', 'Running'))
    daemon.upsert(daemon.message('t2', 'a1', 'Assistant', 'The build fails because', 'Running'))
    await settle(ACTIVE_POLL_MS + 1 + TYPED_IN_MS)

    expect(screen.getByText('The build fails because')).toBeInTheDocument()
    expect(document.querySelector('[data-key="t2:c1"]')).not.toBeNull()
    expect(screen.getByText('Esc to stop')).toBeInTheDocument()

    // More of the same message: typed on from where it was.
    daemon.upsert(daemon.message('t2', 'a1', 'Assistant', 'The build fails because the lockfile is stale.', 'Running'))
    await settle(ACTIVE_POLL_MS + 1 + TYPED_IN_MS)
    expect(screen.getByText('The build fails because the lockfile is stale.')).toBeInTheDocument()
    expect(document.querySelectorAll('[data-key="t2:a1"]')).toHaveLength(1)
  })

  it('shows a reply that arrived while the chat was closed whole when it is opened again, and does not type it in', async () => {
    const { daemon } = open()
    await settle()
    cleanup()

    // The agent answered while another view was showing.
    daemon.upsert(daemon.message('t1', 'a1', 'Assistant', 'the answer that came while you were away'))
    render(<ChatSession link={LINK} agent="claude" online />)
    await settle()

    expect(screen.getByText('the answer that came while you were away')).toBeInTheDocument()
  })

  it('shows the agent working as soon as the pane says so, before the conversation has been read again', async () => {
    const { daemon, setPaneStatus } = open('Idle')
    await settle()
    expect(screen.queryByText('Thinking')).not.toBeInTheDocument()

    // A turn another window started: the session's status is live, the chat's own read is still "idle".
    setPaneStatus('working')
    await settle()

    expect(screen.getByText('Thinking')).toBeInTheDocument()
    expect(screen.getByRole('textbox', { name: 'Message Claude' })).toHaveAttribute('placeholder', 'Queue a message for when Claude finishes')

    // And the chat read the conversation at that moment, not at its next idle poll.
    daemon.upsert(daemon.message('t1', 'u3', 'User', 'asked in another window'))
    setPaneStatus('idle')
    await settle(700)
    expect(screen.getByText('asked in another window')).toBeInTheDocument()
    expect(screen.queryByText('Thinking')).not.toBeInTheDocument()
  })

  it('says the agent is free while only its helpers work, and takes a message at once', async () => {
    const { user, setPaneStatus } = open('Idle')
    await settle()

    setPaneStatus('working', 3)
    await settle()

    expect(screen.getByText('Free · 3 sub agents working')).toBeInTheDocument()
    expect(screen.queryByText('Thinking')).not.toBeInTheDocument()
    const box = screen.getByRole('textbox', { name: 'Message Claude' })
    expect(box).not.toHaveAttribute('placeholder', 'Queue a message for when claude finishes')
    await user.type(box, 'and Slack too{Enter}')
    await settle()
    expect(fake.submitMessage).toHaveBeenCalledExactlyOnceWith({ id: String(FAKE_CONVERSATION), generation: 1 }, 1, 'and Slack too')
  })

  it('says it is running checks, with nothing to stop, and takes a message', async () => {
    const daemon = new FakeDaemonHistory()
    daemon.status = 'Working'
    daemon.upsert(daemon.message('t1', 'u1', 'User', 'earlier'))
    fake.current = daemon
    const user = userEvent.setup({ advanceTimers: (ms) => vi.advanceTimersByTime(ms) })
    render(<ChatSession link={LINK} agent="claude" online paneStatus="working" checking />)
    await settle()

    expect(screen.getByText('Running checks')).toBeInTheDocument()
    expect(screen.queryByText(/sub agents/)).not.toBeInTheDocument()
    expect(screen.queryByRole('button', { name: /stop/i })).not.toBeInTheDocument()
    await user.type(screen.getByRole('textbox', { name: 'Message Claude' }), 'next thing{Enter}')
    await settle()
    expect(fake.submitMessage).toHaveBeenCalledOnce()
  })

  it('drops a message the history never showed, rather than leaving it standing as sent', async () => {
    const { user } = open()
    await settle()
    await user.type(screen.getByRole('textbox', { name: 'Message Claude' }), 'lost words{Enter}')
    await settle()
    expect(screen.getByLabelText('Sending')).toBeInTheDocument()

    await settle(21_000)

    expect(screen.queryByLabelText('Sending')).not.toBeInTheDocument()
  })
})
