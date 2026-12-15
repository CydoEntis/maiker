import { act, renderHook } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import type { Conversation } from '@/data/preview'
import type { MachineHead, RemoteMachine } from './model/machines'
import type { SessionView } from './model/session'

const moveAgentToMachine = vi.fn<(term: number, machine: number) => Promise<{ folder: string; branch: string; committed: boolean }>>()
const closeSession = vi.fn<(conversation: { id: string }) => Promise<void>>()
vi.mock('@/api/machines', async (actual) => ({ ...(await actual<typeof import('@/api/machines')>()), moveAgentToMachine }))
vi.mock('@/api/daemon', async (actual) => ({ ...(await actual<typeof import('@/api/daemon')>()), closeSession }))
vi.mock('@/lib/toast', () => ({ toast: { success: vi.fn(), failed: vi.fn(), info: vi.fn(), error: vi.fn() } }))

const { useMoveToMachine } = await import('./useMoveToMachine')

const heads = [{ machine: 2, name: 'server', label: 'Server', down: false }] as MachineHead[]
const original = { id: 'local-4', pane: 4, machine: 0 } as SessionView
const target = { machine: 2, name: 'server', label: 'Server' }

function machinesWith(ids: string[]): ReadonlyMap<number, RemoteMachine> {
  return new Map([[2, { conversations: ids.map((id) => ({ id, kind: 'terminal' }) as Conversation), heard: true, listedAt: 1 } as unknown as RemoteMachine]])
}

describe('useMoveToMachine', () => {
  beforeEach(() => {
    moveAgentToMachine.mockReset()
    closeSession.mockReset().mockResolvedValue(undefined)
  })

  it('closes the original only once the other machine lists the new session, then shows it', async () => {
    const machinesRef = { current: machinesWith(['server-1']) }
    moveAgentToMachine.mockImplementation(() => {
      machinesRef.current = machinesWith(['server-1', 'server-9'])
      return Promise.resolve({ folder: '/srv/app-worktrees/feat-x', branch: 'feat/x', committed: true })
    })
    const open = vi.fn<(id: string) => void>()
    const { result } = renderHook(() => useMoveToMachine({ heads, machinesRef, open }))
    await act(() => result.current.move(original, target))
    expect(moveAgentToMachine).toHaveBeenCalledWith(4, 2)
    expect(closeSession).toHaveBeenCalledWith({ id: 'local-4' })
    expect(open).toHaveBeenCalledWith('server-9')
  })

  it('leaves the original running when the move fails', async () => {
    moveAgentToMachine.mockRejectedValue(new Error('server could not carry it on: this machine has no checkout'))
    const { result } = renderHook(() => useMoveToMachine({ heads, machinesRef: { current: machinesWith([]) }, open: vi.fn() }))
    await expect(result.current.move(original, target)).rejects.toThrow('no checkout')
    expect(closeSession).not.toHaveBeenCalled()
  })

  it('leaves the original running when the new session is never listed', async () => {
    vi.useFakeTimers()
    try {
      moveAgentToMachine.mockResolvedValue({ folder: '/srv/x', branch: 'feat/x', committed: false })
      const { result } = renderHook(() => useMoveToMachine({ heads, machinesRef: { current: machinesWith([]) }, open: vi.fn() }))
      const moving = result.current.move(original, target)
      const failed = expect(moving).rejects.toThrow('keeps running')
      await vi.runAllTimersAsync()
      await failed
      expect(closeSession).not.toHaveBeenCalled()
    } finally {
      vi.useRealTimers()
    }
  })
})
