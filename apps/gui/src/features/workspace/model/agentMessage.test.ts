import { beforeEach, describe, expect, it, vi } from 'vitest'
import { sendTerminalInput, submitMessage } from '@/api/daemon'
import type { Conversation } from '@/data/preview'
import { sendAgentMessage, suggestedCommitMessage, takesAgentMessages } from './agentMessage'
import { toSessionView } from './session'

vi.mock('@/api/daemon', () => ({
  terminalOf: () => 1,
  sendTerminalInput: vi.fn(() => Promise.resolve()),
  submitMessage: vi.fn(() => Promise.resolve({})),
}))

function session(extra: Partial<Conversation> = {}, terminal = true) {
  return toSessionView(
    { id: 't1', generation: 0, ...(terminal ? { kind: 'terminal' as const } : {}), title: '', project: '', folder: '/home/me/app', cwd: '/home/me/app', repo: null, branch: 'main', provider: 'Claude', status: 'idle', updated: null, model: '', permission: '', context: null, nativePane: 1, hasDiff: false, agent: 'claude', ...extra },
    '/home/me',
  )
}

beforeEach(() => { vi.clearAllMocks() })

describe('a message to an agent from outside its message box', () => {
  it('is pasted into a terminal agent as one message, and its Enter typed on its own', async () => {
    await sendAgentMessage(session(), 'About a.ts, line 3:\n> x\n\nrename it')
    // Together, a busy agent takes the Enter for part of the paste and the message sits unsent in its box.
    expect(vi.mocked(sendTerminalInput).mock.calls).toEqual([
      [{ id: 't1', generation: 0 }, '\x1b[200~About a.ts, line 3:\n> x\n\nrename it\x1b[201~'],
      [{ id: 't1', generation: 0 }, '\r'],
    ])
    expect(submitMessage).not.toHaveBeenCalled()
  })

  it('is never typed into a shell or another program, which would run it as a command', async () => {
    for (const shell of [session({ agent: null, process: 'bash' }), session({ agent: null, process: 'vim' })]) {
      expect(takesAgentMessages(shell)).toBe(false)
      await expect(sendAgentMessage(shell, 'rm -rf build')).rejects.toThrow('No agent runs here')
    }
    expect(sendTerminalInput).not.toHaveBeenCalled()
    expect(takesAgentMessages(session())).toBe(true)
  })

  it('is not typed into an agent that is asking something', async () => {
    await expect(sendAgentMessage(session({ status: 'needs-you' }), 'hello')).rejects.toThrow('Claude is asking something')
    expect(sendTerminalInput).not.toHaveBeenCalled()
  })

  it('asks for the chat to be opened first when a chat session has not been read yet', async () => {
    const chat = session({ id: '7', execution: 'Structured', chat: { conversation: 7, generation: 2 } }, false)
    await expect(sendAgentMessage(chat, 'hello')).rejects.toThrow('Open the chat once')
    expect(submitMessage).not.toHaveBeenCalled()
  })
})

describe('a suggested commit message', () => {
  it('is the session’s name, else the first line of its last prompt, cut to a subject’s length', () => {
    expect(suggestedCommitMessage({ name: 'Add refunds', lastPrompt: 'something else' })).toBe('Add refunds')
    expect(suggestedCommitMessage({ name: null, lastPrompt: 'fix the parser\nand more' })).toBe('fix the parser')
    expect(suggestedCommitMessage({ name: null, lastPrompt: '' })).toBe('')
    const long = suggestedCommitMessage({ name: 'x'.repeat(100), lastPrompt: '' })
    expect(long).toHaveLength(72)
    expect(long.endsWith('…')).toBe(true)
  })
})
