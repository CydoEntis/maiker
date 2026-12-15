import { act, fireEvent, render, renderHook, screen } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import type { Conversation } from '@/data/preview'
import { AwayDialog } from './components/AwayDialog'
import { toSessionView, type SessionView } from './model/session'
import { useAwaySummary } from './useAwaySummary'

const START = new Date('2026-12-15T10:00:00Z')
const MINUTE_MS = 60_000

/** A Claude session whose last turn ended `endedAt` (unix seconds), having changed `files` files. */
function agent(id: string, endedAt: number, files: number, status: Conversation['status'] = 'done'): SessionView {
  return toSessionView(
    {
      id, generation: 0, kind: 'terminal', title: id, project: '', folder: '/home/me/app', cwd: '/home/me/app', repo: 'app', branch: 'main', provider: 'Claude', status, updated: null, model: '', permission: '', context: null, nativePane: 1, hasDiff: false, agent: 'claude', summary: '',
      details: { asking: '', interrupted: null, usage: { context: null, cost: null, tokens: null }, timeline: [{ at: endedAt - 30, kind: 'Working', detail: '' }, { at: endedAt, kind: 'Done', detail: 'hook: Stop', files }] },
    },
    '/home/me',
  )
}

const seconds = () => Math.floor(Date.now() / 1000)

describe('coming back to the window', () => {
  beforeEach(() => { vi.useFakeTimers({ toFake: ['Date'] }); vi.setSystemTime(START); localStorage.clear() })
  afterEach(() => { vi.useRealTimers() })

  it('shows what happened once you were away long enough, and nothing for a short while', () => {
    let sessions = [agent('a', seconds() - 600, 1)]
    const { result, rerender } = renderHook(() => useAwaySummary(sessions, 15, true))
    act(() => { window.dispatchEvent(new Event('blur')) })
    vi.setSystemTime(START.getTime() + 5 * MINUTE_MS)
    act(() => { window.dispatchEvent(new Event('focus')) })
    expect(result.current.shown).toBeNull()

    act(() => { window.dispatchEvent(new Event('blur')) })
    vi.setSystemTime(START.getTime() + 40 * MINUTE_MS)
    sessions = [agent('a', seconds() - 60, 3)]
    rerender()
    act(() => { window.dispatchEvent(new Event('focus')) })
    expect(result.current.shown?.rows.map((row) => [row.id, row.turns, row.files])).toEqual([['a', 1, 3]])
    act(() => { result.current.close() })
    expect(result.current.shown).toBeNull()
  })

  it('counts the next start as coming back when the app was closed, and never with the setting off', () => {
    const sessions = [agent('a', seconds() + 60, 2)]
    const first = renderHook(() => useAwaySummary(sessions, 15, true))
    act(() => { window.dispatchEvent(new Event('pagehide')) })
    first.unmount()
    vi.setSystemTime(START.getTime() + 60 * MINUTE_MS)
    const later = [agent('a', seconds() - 60, 2)]
    const { result } = renderHook(() => useAwaySummary(later, 15, true))
    expect(result.current.shown?.rows.map((row) => row.id)).toEqual(['a'])

    act(() => { window.dispatchEvent(new Event('blur')) })
    vi.setSystemTime(START.getTime() + 180 * MINUTE_MS)
    const off = renderHook(() => useAwaySummary(later, 0, true))
    act(() => { window.dispatchEvent(new Event('focus')) })
    expect(off.result.current.shown).toBeNull()
  })

  it('lists those that need you first, and a number goes to that session', () => {
    const asking = agent('ask', seconds() - 30, 0, 'needs-you')
    const busy = agent('busy', seconds() - 60, 4)
    const onJump = vi.fn()
    const onClose = vi.fn()
    render(<AwayDialog rows={[
      { id: 'ask', turns: 0, files: null, cost: null, needs: 'Allow Bash?', last: 1 },
      { id: 'busy', turns: 1, files: 4, cost: 0.5, needs: null, last: 2 },
    ]} gone={45 * 60} sessions={new Map([['ask', asking], ['busy', busy]])} onJump={onJump} onClose={onClose} />)
    expect(screen.getByText('While you were away · 45m')).toBeInTheDocument()
    expect(screen.getByText('Needs you: Allow Bash?')).toBeInTheDocument()
    expect(screen.getByText('1 turn finished · 4 files changed · $0.50')).toBeInTheDocument()
    fireEvent.keyDown(screen.getByLabelText('While you were away'), { key: '2' })
    expect(onJump).toHaveBeenCalledWith('busy')
    expect(onClose).toHaveBeenCalled()
  })
})
