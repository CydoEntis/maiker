import { act, cleanup, render, screen, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { FAKE_CONVERSATION, FakeDaemonHistory } from '../fakeDaemonHistory'
import { forgetComposers } from '../composerStore'
import { forgetChoices } from '../agentChoice'
import { forgetChatFeeds, IDLE_POLL_MS } from '../useChatFeed'
import { ChatSession } from './ChatSession'

const fake = vi.hoisted(() => ({ current: null as null | { read: (cursor: never) => Promise<unknown> } }))

vi.mock('@/api/daemon', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/api/daemon')>()),
  readConversationPage: (_id: number, cursor: unknown) => {
    if (fake.current === null) throw new Error('no fake daemon')
    return fake.current.read(cursor as never)
  },
  loadAgentModels: () => Promise.resolve([{ id: 'claude-opus-5-5', label: 'Opus 5.5', blurb: 'The most capable' }, { id: 'claude-sonnet-5-5', label: 'Sonnet 5.5', blurb: 'Fast' }]),
}))

beforeEach(() => {
  vi.useFakeTimers({ shouldAdvanceTime: true })
  forgetChatFeeds()
  forgetComposers()
  forgetChoices()
  window.localStorage.clear()
})

afterEach(() => {
  cleanup()
  vi.useRealTimers()
  fake.current = null
})

async function settle(ms = 0) {
  await act(async () => { await vi.advanceTimersByTimeAsync(ms) })
}

function open(status: 'Idle' | 'Working' = 'Idle') {
  const daemon = new FakeDaemonHistory()
  daemon.status = status
  daemon.meta = { mode: null, model: 'claude-sonnet-5-5' }
  fake.current = daemon
  const user = userEvent.setup({ advanceTimers: vi.advanceTimersByTime })
  const chat = (effort: string) => <ChatSession link={{ conversation: FAKE_CONVERSATION, generation: 1 }} agent="claude" online sessionId="s1" effort={effort} />
  const { rerender } = render(chat('medium'))
  return { daemon, user, agentSaysEffort: (effort: string) => { rerender(chat(effort)) } }
}

const picker = () => screen.getByRole('button', { name: /^Agent, model and reasoning/ })

describe('the model and reasoning of a chat', () => {
  it('cannot be changed while the agent works, and the button says when they can', async () => {
    const { user } = open('Working')
    await settle(IDLE_POLL_MS)

    expect(picker()).toHaveAttribute('aria-disabled', 'true')
    // The reason is in the button's name, so it is read out and not only shown on hover.
    expect(picker()).toHaveAccessibleName(/when Claude finishes/)
    await user.click(picker())
    expect(screen.queryByRole('radio', { name: /^Opus 5\.5/ })).not.toBeInTheDocument()
  })

  it('are the ones picked here, until the agent says it runs others', async () => {
    const { daemon, user, agentSaysEffort } = open()
    await settle(IDLE_POLL_MS)
    expect(picker()).toHaveAccessibleName(/Sonnet 5.5 · Medium/)

    await user.click(picker())
    await user.click(within(screen.getByRole('radiogroup', { name: 'Reasoning' })).getByRole('radio', { name: /^High/ }))
    expect(picker()).toHaveAccessibleName(/· High/)

    agentSaysEffort('low')
    daemon.meta = { mode: null, model: 'claude-opus-5-5' }
    await settle(IDLE_POLL_MS)
    expect(picker()).toHaveAccessibleName(/Opus 5.5 · Low/)
  })
})
