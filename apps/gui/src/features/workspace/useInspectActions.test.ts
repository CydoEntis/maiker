import { act, renderHook } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'
import { toast } from '@/lib/toast'
import type { SessionView } from './model/session'
import { useInspectActions, useTurnDiff } from './useInspectActions'

vi.mock('@/lib/toast', () => ({ toast: { failed: vi.fn(), info: vi.fn() } }))

const TURN = { startedAtMs: 1_000, endedAtMs: 9_000 }

function mount() {
  const terminal = { kind: 'terminal' }
  const here = { id: 'here', machine: 0, machineName: null, pane: 1, conversation: terminal } as unknown as SessionView
  const other = { id: 'other', machine: 0, machineName: null, pane: 2, conversation: terminal } as unknown as SessionView
  // A chat on another machine with no terminal of its own: its daemon has no pane to be asked about.
  const far = { id: 'far', machine: 2, machineName: 'build', pane: null, conversation: { kind: 'claude', execution: 'Structured', chat: {} } } as unknown as SessionView
  const spies = { setInspectOpen: vi.fn(), changePanel: vi.fn(), openSurface: vi.fn(), setTurnDiff: vi.fn(), showSessionById: vi.fn(), setLayout: vi.fn() }
  const { result } = renderHook(() => useInspectActions({
    ...spies,
    focusedSession: here,
    inspectOpen: false,
    sessionMap: new Map([['here', here], ['other', other], ['far', far]]),
  }))
  return { actions: result.current, ...spies }
}

describe('showing a session’s changes from its chat', () => {
  it('ties a turn to the session whose row was clicked and focuses its pane, keeping a helper chat open there', () => {
    const { actions, setTurnDiff, showSessionById, setLayout, openSurface } = mount()
    actions.showChanges('pane-2', 'other', 'a.ts', TURN)
    // showSessionById would close an open helper agent's chat; focusing the pane leaves it be.
    expect(showSessionById).not.toHaveBeenCalled()
    expect(setLayout).toHaveBeenCalledTimes(1)
    expect(setTurnDiff).toHaveBeenCalledWith({ sessionId: 'other', turn: TURN })
    expect(openSurface).toHaveBeenCalledWith('other', 'changes')
  })

  it('refuses a session on another machine and keeps no turn', () => {
    const { actions, setTurnDiff, openSurface } = mount()
    actions.showChanges('pane-3', 'far', 'a.ts', TURN)
    expect(toast.info).toHaveBeenCalled()
    expect(setTurnDiff).not.toHaveBeenCalled()
    expect(openSurface).not.toHaveBeenCalled()
  })
})

describe('the turn a diff was opened for', () => {
  it('stays while its session has the focus and goes when another session takes it', () => {
    const { result, rerender } = renderHook(({ focused }: { focused: string | null }) => useTurnDiff(focused), { initialProps: { focused: 'here' } })
    act(() => { result.current[1]({ sessionId: 'other', turn: TURN }) })
    rerender({ focused: 'other' })
    expect(result.current[0]).toEqual({ sessionId: 'other', turn: TURN })
    rerender({ focused: 'here' })
    expect(result.current[0]).toBeNull()
  })
})

describe('the side panel button', () => {
  it('opens the panel on its first screen, the list of surfaces, keeping the tabs to come back to', () => {
    const { actions, setInspectOpen, changePanel } = mount()
    act(() => { actions.toggleInspect() })
    expect(setInspectOpen).toHaveBeenCalledWith(true)
    const [id, change] = changePanel.mock.calls[0] as [string, (panel: unknown) => unknown]
    expect(id).toBe('here')
    const tabs = [{ kind: 'files', id: 'files' }]
    expect(change({ tabs, active: 'files', pinned: [] })).toEqual({ tabs, active: null, pinned: [] })
  })
})
