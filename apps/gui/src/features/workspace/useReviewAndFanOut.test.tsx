import { act, renderHook, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { toSessionView, type SessionView } from './model/session'

const closeSession = vi.fn<(conversation: unknown) => Promise<void>>(() => Promise.resolve())
const removeWorktrees = vi.fn<(items: unknown, machine: number) => Promise<{ removed: string[]; kept: { path: string; why: string }[] }>>(() => Promise.resolve({ removed: [], kept: [] }))
vi.mock('@/api/daemon', async (actual) => ({ ...await actual<typeof import('@/api/daemon')>(), closeSession: (conversation: unknown) => closeSession(conversation) }))
vi.mock('@/features/worktrees/api', async (actual) => ({ ...await actual<typeof import('@/features/worktrees/api')>(), removeWorktrees: (items: unknown, machine: number) => removeWorktrees(items, machine) }))

const { useReviewAndFanOut } = await import('./useReviewAndFanOut')

function agentOn(id: string, branch: string): SessionView {
  const view = toSessionView(
    { id, generation: 0, kind: 'terminal', title: id, project: '', folder: `/wt/${id}`, cwd: `/wt/${id}`, repo: 'app', branch, provider: 'Claude', status: 'done', updated: null, model: '', permission: '', context: null, nativePane: 1, hasDiff: false, agent: 'claude', summary: '', details: { asking: '', interrupted: null, timeline: [], usage: { context: null, cost: null, tokens: null } } },
    '/home/me',
  )
  return { ...view, worktree: true, checkout: `/wt/${id}` }
}

describe('keeping one agent of a fan-out', () => {
  beforeEach(() => { localStorage.clear(); closeSession.mockClear(); removeWorktrees.mockClear() })

  it('asks, then stops the others and removes their worktrees with their changes, and forgets the fan-out', async () => {
    const sessions = [agentOn('s1', 'fan/fix-it-1'), agentOn('s2', 'fan/fix-it-2'), agentOn('s3', 'fan/fix-it-3')]
    const asked: string[] = []
    const confirm = vi.fn((ask: { title: string }, yes: () => void) => { asked.push(ask.title); yes() })
    const { result } = renderHook(() => useReviewAndFanOut({ sessions, sessionMap: new Map(sessions.map((s) => [s.id, s])), startNewChat: () => Promise.resolve(), openTurnChanges: vi.fn(), confirm }))
    const fan = { id: 'f', prompt: 'fix it', folder: '/code/app', branches: ['fan/fix-it-1', 'fan/fix-it-2', 'fan/fix-it-3'], at: 1 }

    act(() => { result.current.keep(fan, 's2') })
    expect(asked).toEqual(['Keep fan/fix-it-2 and remove the other 2?'])
    await waitFor(() => { expect(removeWorktrees).toHaveBeenCalledTimes(1) })
    expect(closeSession.mock.calls.map(([conversation]) => (conversation as { id: string }).id)).toEqual(['s1', 's3'])
    expect(removeWorktrees).toHaveBeenCalledWith([{ path: '/wt/s1', force: true }, { path: '/wt/s3', force: true }], 0)
    expect(result.current.fans).toEqual([])
  })

  it('removes nothing when the question is turned down', () => {
    const sessions = [agentOn('s1', 'fan/x-1'), agentOn('s2', 'fan/x-2')]
    const { result } = renderHook(() => useReviewAndFanOut({ sessions, sessionMap: new Map(sessions.map((s) => [s.id, s])), startNewChat: () => Promise.resolve(), openTurnChanges: vi.fn(), confirm: vi.fn() }))
    act(() => { result.current.keep({ id: 'f', prompt: 'x', folder: '/code/app', branches: ['fan/x-1', 'fan/x-2'], at: 1 }, 's1') })
    expect(closeSession).not.toHaveBeenCalled()
    expect(removeWorktrees).not.toHaveBeenCalled()
  })

  it('starts each agent in its own new worktree, one after another', async () => {
    const started: { branch: unknown; agent: string }[] = []
    const startNewChat = vi.fn((request: { branch: unknown; agent: string }) => { started.push(request); return Promise.resolve() })
    const { result } = renderHook(() => useReviewAndFanOut({ sessions: [], sessionMap: new Map(), startNewChat, openTurnChanges: vi.fn(), confirm: vi.fn() }))
    act(() => { result.current.startFanOut({ folder: '/code/app', project: 'app' }, 'Add search', ['claude', 'codex']) })
    await waitFor(() => { expect(started).toHaveLength(2) })
    expect(started).toMatchObject([
      { agent: 'claude', branch: { name: 'fan/add-search-1', create: true, worktree: true } },
      { agent: 'codex', branch: { name: 'fan/add-search-2', create: true, worktree: true } },
    ])
    expect(result.current.comparing?.branches).toEqual(['fan/add-search-1', 'fan/add-search-2'])
  })
})
