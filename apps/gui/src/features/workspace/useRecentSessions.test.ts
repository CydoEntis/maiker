import { act, renderHook } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { type ClosedSession } from '@/api/daemon'
import { toast } from '@/lib/toast'
import { useRecentSessions } from './useRecentSessions'

vi.mock('@/lib/toast', () => ({ toast: { failed: vi.fn(), error: vi.fn(), info: vi.fn(), success: vi.fn(), warning: vi.fn() } }))
vi.mock('@/api/daemon', () => ({ readyClosedFolder: vi.fn(), reopenClosedSession: vi.fn(), closedSessions: vi.fn(), stopElsewhere: vi.fn(() => Promise.resolve(true)) }))

beforeEach(() => { vi.clearAllMocks() })

const parser: ClosedSession = { agent: 'claude', session: 'abc-123', cwd: '/dev/app', branch: null, title: 'Fix the parser', at: 1, folder_present: true, worktree: null, repo: null }

function listOpen(starting: boolean) {
  const startNewChat = vi.fn(() => Promise.resolve())
  const confirm = vi.fn((_ask: unknown, run: () => void) => { run() })
  const hook = renderHook(() => useRecentSessions(startNewChat, starting, confirm))
  act(() => { hook.result.current.setRecentOpen(true) })
  return { hook, startNewChat, confirm }
}

describe('reopening from Recent sessions', () => {
  it('closes the list and starts the session', () => {
    const { hook, startNewChat } = listOpen(false)
    act(() => { hook.result.current.reopenSession(parser) })
    expect(startNewChat).toHaveBeenCalledWith(expect.objectContaining({ folder: '/dev/app', resume: 'abc-123' }))
    expect(hook.result.current.recentOpen).toBe(false)
  })

  it('says so, and keeps the list open, while another session is starting', () => {
    const { hook, startNewChat } = listOpen(true)
    act(() => { hook.result.current.reopenSession(parser) })
    expect(startNewChat).not.toHaveBeenCalled()
    expect(toast.info).toHaveBeenCalledWith('A session is already starting')
    expect(hook.result.current.recentOpen).toBe(true)
  })
})

describe('bringing in a session running elsewhere', () => {
  it('asks once, naming it and where it runs, then stops it there before it resumes here', async () => {
    const { stopElsewhere } = await import('@/api/daemon')
    const { hook, startNewChat, confirm } = listOpen(false)
    const running = { agent: 'claude', folder: '/dev/app', saved: { id: 'abc-123', first_message: 'Fix it', title: 'Login bug', last_active: 1 }, running: { pid: 42, started: 7, host: 'herdr' } }
    await act(async () => { hook.result.current.importSessions([running]); await Promise.resolve() })
    expect(confirm).toHaveBeenCalledWith(expect.objectContaining({ kind: 'stop-elsewhere', title: 'Move “Login bug” here?', body: 'Login bug stops in herdr and continues in Maiker.' }), expect.any(Function))
    expect(stopElsewhere).toHaveBeenCalledWith(running.running)
    await vi.waitFor(() => { expect(startNewChat).toHaveBeenCalledWith(expect.objectContaining({ folder: '/dev/app', resume: 'abc-123' }), { background: true }) })
  })
})
