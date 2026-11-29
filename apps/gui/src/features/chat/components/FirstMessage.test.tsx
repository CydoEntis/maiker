import { act, cleanup, render, screen } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { FAKE_CONVERSATION, FakeDaemonHistory } from '../fakeDaemonHistory'
import { forgetComposers } from '../composerStore'
import { forgetFirstMessages, heldFirstMessage, holdFirstMessage, releaseFirstMessage } from '../firstMessage'
import { ACTIVE_POLL_MS, IDLE_POLL_MS, forgetChatFeeds } from '../useChatFeed'
import { chatFindOf } from '../chatSearch'
import { ChatSession } from './ChatSession'

const fake = vi.hoisted(() => ({ current: null as null | { read: (cursor: never) => Promise<unknown> }, submitMessage: vi.fn<() => Promise<unknown>>() }))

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
  fake.submitMessage.mockReset()
})

afterEach(() => {
  cleanup()
  vi.useRealTimers()
  fake.current = null
})

const LINK = { conversation: FAKE_CONVERSATION, generation: 1 }

async function settle(ms = 0) {
  await act(async () => { await vi.advanceTimersByTimeAsync(ms) })
}

function open(status: 'Idle' | 'Working') {
  const daemon = new FakeDaemonHistory()
  daemon.status = status
  fake.current = daemon
  render(<ChatSession link={LINK} agent="claude" online sessionId="s1" />)
  return daemon
}

describe('the first message a chat was started with', () => {
  it('shows as your message with the agent at work on it, and is not sent again', async () => {
    holdFirstMessage('s1', 'hello there')
    open('Idle')
    await settle(ACTIVE_POLL_MS)

    expect(screen.getByLabelText('Sending')).toHaveTextContent('hello there')
    expect(screen.queryByText(/No messages yet/)).not.toBeInTheDocument()
    expect(fake.submitMessage).not.toHaveBeenCalled()
  })

  it('is no longer held once the history has it', async () => {
    holdFirstMessage('s1', 'hello there')
    const daemon = open('Idle')
    await settle()

    daemon.upsert(daemon.message('t1', 'u1', 'User', 'hello there'))
    await settle(IDLE_POLL_MS + 1)

    expect(heldFirstMessage('s1')).toBeNull()
    expect(screen.queryByLabelText('Sending')).not.toBeInTheDocument()
    expect(screen.getAllByText('hello there')).toHaveLength(1)
  })

  it('is no longer shown when its send fails', async () => {
    holdFirstMessage('s1', 'hello there')
    open('Idle')
    await settle()

    act(() => { releaseFirstMessage('s1') })

    expect(screen.queryByLabelText('Sending')).not.toBeInTheDocument()
  })
})

describe('where the cursor is when a chat opens', () => {
  it('puts the cursor in the message box when nothing else has it', async () => {
    open('Idle')
    await settle()

    expect(screen.getByRole('textbox', { name: 'Message Claude' })).toHaveFocus()
  })

  it('leaves the cursor where it is when something else has it', async () => {
    const other = document.createElement('input')
    document.body.append(other)
    other.focus()
    open('Idle')
    await settle()

    expect(other).toHaveFocus()
    other.remove()
  })
})

describe('finding text in the chat a session shows', () => {
  it('marks the row that holds the text, and unmarks it when the search is cleared', async () => {
    const daemon = new FakeDaemonHistory()
    daemon.upsert(daemon.message('t1', 'u1', 'User', 'look at the parser'))
    daemon.upsert(daemon.message('t1', 'a1', 'Assistant', 'It drops the last row.'))
    fake.current = daemon
    render(<ChatSession link={LINK} agent="claude" online sessionId="s1" />)
    await settle()
    const find = chatFindOf('s1')

    let hit = false
    act(() => { hit = find?.find('PARSER', 'next') ?? false })
    expect(hit).toBe(true)
    expect(document.querySelector('[data-found="true"]')).toHaveTextContent('look at the parser')

    act(() => { hit = find?.find('lexer', 'next') ?? true })
    expect(hit).toBe(false)

    act(() => { find?.clear() })
    expect(document.querySelector('[data-found="true"]')).toBeNull()
  })
})
