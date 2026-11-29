import { renderHook, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import type { SessionView } from './model/session'

const sendTerminalInput = vi.hoisted(() => vi.fn<(...args: unknown[]) => Promise<void>>())
const savedConversations = vi.hoisted(() => vi.fn<() => Promise<unknown>>())
vi.mock('@/api/daemon', async (importOriginal) => ({ ...await importOriginal<typeof import('@/api/daemon')>(), sendTerminalInput, savedConversations }))
vi.mock('@/lib/toast', () => ({ toast: { failed: vi.fn(), error: vi.fn() } }))

import { useSessionReplies } from './useSessionReplies'

function session(process: string, ask: { answerable: boolean } | null): SessionView {
  return { id: 't1', name: null, title: 't', process, status: 'needs', ask, conversation: { generation: 1 } } as unknown as SessionView
}

function answer(target: SessionView, choice: 'y' | 'a' | 'n') {
  const flash = vi.fn()
  const { result } = renderHook(() => useSessionReplies({ sessionMap: new Map([[target.id, target]]), flash, showSessionById: vi.fn(), setDismissedRestores: vi.fn(), startAsChat: null }))
  result.current.answerSession(target.id, choice)
  return flash
}

describe('answering a session from the sidebar or a notification', () => {
  beforeEach(() => { sendTerminalInput.mockReset().mockResolvedValue(undefined) })

  it('sends y to an answerable Codex ask to approve and Esc to decline', () => {
    answer(session('codex', { answerable: true }), 'y')
    answer(session('codex', { answerable: true }), 'n')
    expect(sendTerminalInput.mock.calls.map((call: unknown[]) => call[1] as string)).toEqual(['y', '\x1b'])
  })

  it('never sends a key for a Codex ask the daemon did not mark answerable, or none', () => {
    for (const ask of [{ answerable: false }, null]) for (const choice of ['y', 'a', 'n'] as const) answer(session('codex', ask), choice)
    expect(sendTerminalInput).not.toHaveBeenCalled()
  })

  it('never sends a to Codex, even when answerable', () => {
    answer(session('codex', { answerable: true }), 'a')
    expect(sendTerminalInput).not.toHaveBeenCalled()
  })

  it('keeps Claude as it was: 1 to allow, with no screen check', () => {
    answer(session('claude', { answerable: false }), 'y')
    expect(sendTerminalInput.mock.calls.map((call: unknown[]) => call[1] as string)).toEqual(['1'])
  })
})

describe('resuming a terminal agent a restart cut', () => {
  const cut = { ...session('claude', null), machine: 0, cwd: '/dev/app', interrupted: { agent: 'claude', resume: 'claude --resume abc-1' } } as unknown as SessionView
  const resume = (startAsChat: Parameters<typeof useSessionReplies>[0]['startAsChat'], target = cut) => {
    const { result } = renderHook(() => useSessionReplies({ sessionMap: new Map(), flash: vi.fn(), showSessionById: vi.fn(), setDismissedRestores: vi.fn(), startAsChat }))
    result.current.resumeInterrupted(target)
  }
  beforeEach(() => { sendTerminalInput.mockReset().mockResolvedValue(undefined) })

  it('opens its conversation as a chat in the Chat view, called what the agent saved it as, and types nothing', async () => {
    savedConversations.mockResolvedValue([{ id: 'abc-1', title: null, first_message: 'Fix the parser', last_active: 7, messages: 1 }])
    const start = vi.fn(() => Promise.resolve())
    resume(start)
    await waitFor(() => { expect(start).toHaveBeenCalledWith(expect.objectContaining({ folder: '/dev/app', resume: 'abc-1', name: 'Fix the parser' })) })
    expect(sendTerminalInput).not.toHaveBeenCalled()
  })

  it('keeps the name a person gave, and starts unnamed when the saved list cannot be read', async () => {
    savedConversations.mockRejectedValue(new Error('gone'))
    vi.spyOn(console, 'warn').mockImplementation(() => undefined)
    const start = vi.fn(() => Promise.resolve())
    resume(start, { ...cut, name: 'Billing' })
    await waitFor(() => { expect(start).toHaveBeenCalledWith(expect.objectContaining({ name: 'Billing' })) })
    start.mockClear()
    resume(start)
    await waitFor(() => { expect(start).toHaveBeenCalledWith(expect.not.objectContaining({ name: expect.anything() as unknown })) })
  })

  it('types the command in the Terminal view, and in the Chat view where it names no conversation', () => {
    const start = vi.fn(() => Promise.resolve())
    resume(null)
    resume(start, { ...cut, interrupted: { agent: 'codex', resume: 'codex resume --last' } })
    expect(start).not.toHaveBeenCalled()
    expect(sendTerminalInput).toHaveBeenCalledTimes(2)
  })
})
