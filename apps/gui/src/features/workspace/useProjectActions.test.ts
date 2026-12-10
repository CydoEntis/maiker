import { renderHook } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import type { Conversation } from '@/data/preview'
import { groupByProject, type OpenedProject } from './model/openedProjects'
import { toSessionView, type SessionView } from './model/session'
import { useOpenWorktreeDialog, useProjectActions, type OpenWorktreeFor } from './useProjectActions'

const workspace = vi.hoisted(() => {
  const current: Record<string, unknown> = {}
  return { current }
})
vi.mock('./workspaceContext', () => ({ useWorkspace: () => workspace.current }))
const service = vi.hoisted(() => ({ saveWorkspace: vi.fn<(project: string, sessions: readonly unknown[]) => Promise<boolean>>() }))
vi.mock('@/api/daemon', async (importOriginal) => ({ ...await importOriginal<typeof import('@/api/daemon')>(), saveWorkspace: service.saveWorkspace }))
const toast = vi.hoisted(() => ({ failed: vi.fn(), error: vi.fn() }))
vi.mock('@/lib/toast', () => ({ toast }))

const SHOP: OpenedProject = { machineName: null, folder: '/home/me/shop' }
const WORKTREE = '/home/me/.maiker/shop/feat-x'

/** An agent of this computer in the shop repository's main checkout. */
function onMain(extra: Partial<Conversation> = {}): SessionView {
  return toSessionView(
    { id: 't1', generation: 0, kind: 'terminal', title: 'On main', named: true, project: '', folder: '/home/me/shop', cwd: '/home/me/shop', repo: 'shop', branch: 'main', provider: 'Claude', status: 'idle', updated: null, model: '', permission: '', context: null, nativePane: 1, hasDiff: false, agent: 'claude', ...extra },
    '/home/me',
  )
}

/** The window's parts these hooks use, each a spy, with the Open worktree dialog open for `open` over `sessions`. */
function windowWith(open: OpenWorktreeFor | null, sessions: readonly SessionView[]) {
  const parts = {
    openWorktreeFor: open,
    sessions,
    hiddenShells: [] as readonly SessionView[],
    openedProjects: { opened: [SHOP], machines: groupByProject(sessions, [SHOP]).machines, close: vi.fn() },
    setOpenWorktreeFor: vi.fn(),
    setProjectWorktreeFrom: vi.fn(),
    newTerminal: vi.fn(),
    setWorktreeIn: vi.fn(),
    showSessionById: vi.fn(),
  }
  workspace.current = parts
  return parts
}

beforeEach(() => { workspace.current = {} })

describe('Open worktree in the window', () => {

  it('opens a terminal in the worktree picked, on the project\'s machine, and closes', () => {
    const parts = windowWith({ machine: 0, project: SHOP, name: 'shop' }, [])
    renderHook(() => useOpenWorktreeDialog()).result.current?.onStart(WORKTREE)
    expect(parts.newTerminal).toHaveBeenCalledWith(0, WORKTREE)
    expect(parts.setOpenWorktreeFor).toHaveBeenCalledWith(null)
  })

  it('hands over to New worktree made from the project\'s session, and without one made from the project\'s folder', () => {
    const main = onMain()
    const parts = windowWith({ machine: 0, project: SHOP, name: 'shop' }, [main])
    renderHook(() => useOpenWorktreeDialog()).result.current?.onNewWorktree?.()
    expect(parts.setProjectWorktreeFrom).toHaveBeenCalledWith(main)
    expect(parts.setOpenWorktreeFor).toHaveBeenCalledWith(null)
    const empty = windowWith({ machine: 0, project: SHOP, name: 'shop' }, [])
    renderHook(() => useOpenWorktreeDialog()).result.current?.onNewWorktree?.()
    expect(empty.setProjectWorktreeFrom).not.toHaveBeenCalled()
    expect(empty.setWorktreeIn).toHaveBeenCalledWith({ machine: 0, folder: SHOP.folder, name: 'shop' })
    expect(empty.setOpenWorktreeFor).toHaveBeenCalledWith(null)
  })
})

describe('a project heading\'s starts in the window', () => {
  it('makes a new worktree from the project\'s session, and with none from the project\'s folder', () => {
    const main = onMain()
    const parts = windowWith(null, [main])
    const { result } = renderHook(() => useProjectActions())
    result.current(vi.fn()).onNewWorktree(0, SHOP, main)
    expect(parts.setProjectWorktreeFrom).toHaveBeenCalledWith(main)
    expect(parts.setWorktreeIn).not.toHaveBeenCalled()
    result.current(vi.fn()).onNewWorktree(0, SHOP, null)
    expect(parts.setWorktreeIn).toHaveBeenCalledWith({ machine: 0, folder: SHOP.folder, name: 'shop' })
  })

  it('asks before an empty project closes, by its name, and closes it only on the answer', () => {
    const confirm = vi.fn()
    const close = vi.fn()
    workspace.current = { ...windowWith(null, []), confirm, openedProjects: { opened: [SHOP], machines: [], close, closeOnceEmpty: vi.fn() } }
    renderHook(() => useProjectActions()).result.current(vi.fn()).onClose(SHOP, 'shop')
    expect(close).not.toHaveBeenCalled()
    const [ask, run] = confirm.mock.calls[0] as [{ kind: string; title: string; confirmLabel: string }, () => void]
    expect(ask).toMatchObject({ kind: 'close-project', title: 'Close shop?', confirmLabel: 'Close' })
    run()
    expect(close).toHaveBeenCalledWith(SHOP)
  })

  it('names the sessions running in a project, stops them on the answer, and closes it once they are gone', () => {
    const confirm = vi.fn()
    const endSessions = vi.fn()
    const closeOnceEmpty = vi.fn()
    const running = onMain()
    const gone = { ...onMain({ id: 't9', nativePane: 9 }), ended: true }
    workspace.current = { ...windowWith(null, []), confirm, endSessions, openedProjects: { opened: [SHOP], machines: [{ machineName: null, projects: [{ project: SHOP, sessions: [running, gone] }] }], close: vi.fn(), closeOnceEmpty } }
    renderHook(() => useProjectActions()).result.current(vi.fn()).onClose(SHOP, 'shop')
    const [ask, run] = confirm.mock.calls[0] as [{ body: string }, () => void]
    expect(ask.body).toContain('stops')
    expect(endSessions).not.toHaveBeenCalled()
    run()
    expect(endSessions).toHaveBeenCalledWith([running.id, gone.id])
    expect(closeOnceEmpty).toHaveBeenCalledWith(SHOP)
  })
})
