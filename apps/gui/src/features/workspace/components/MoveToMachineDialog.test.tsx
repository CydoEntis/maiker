import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'
import { toSessionView, type SessionView } from '../model/session'
import { MoveToMachineDialog } from './MoveToMachineDialog'

function idle(status: 'idle' | 'working' = 'idle'): SessionView {
  const view = toSessionView(
    { id: 'a', generation: 0, kind: 'terminal', title: 'Login fix', project: '', folder: '/code/app', cwd: '/code/app', repo: 'app', branch: 'feat/x', provider: 'Claude', status, updated: null, model: '', permission: '', context: null, nativePane: 4, hasDiff: false, agent: 'claude', summary: '', details: { asking: '', interrupted: null, timeline: [], usage: { context: null, cost: null, tokens: null } } },
    '/home/me',
  )
  return { ...view, agentSession: 'abc' }
}

const server = { machine: 2, name: 'server', label: 'Server' }

describe('the move to another machine window', () => {
  it('moves to the machine picked and closes once the move is done', async () => {
    const onMove = vi.fn<(target: typeof server) => Promise<void>>().mockResolvedValue(undefined)
    const onClose = vi.fn()
    render(<MoveToMachineDialog session={idle()} targets={[server]} onMove={onMove} onClose={onClose} />)
    fireEvent.click(screen.getByRole('button', { name: 'Move' }))
    expect(onMove).toHaveBeenCalledWith(server)
    await waitFor(() => { expect(onClose).toHaveBeenCalled() })
  })

  it('keeps a failed move open with its reason, to try again', async () => {
    const onMove = vi.fn<(target: typeof server) => Promise<void>>().mockRejectedValue(new Error('Server could not carry it on: this machine has no checkout'))
    const onClose = vi.fn()
    render(<MoveToMachineDialog session={idle()} targets={[server]} onMove={onMove} onClose={onClose} />)
    fireEvent.click(screen.getByRole('button', { name: 'Move' }))
    expect(await screen.findByRole('alert')).toHaveTextContent('no checkout')
    expect(onClose).not.toHaveBeenCalled()
    expect(screen.getByRole('button', { name: 'Move' })).toBeEnabled()
  })

  it('says why an agent mid-turn cannot move, and offers no move', () => {
    render(<MoveToMachineDialog session={idle('working')} targets={[server]} onMove={vi.fn()} onClose={vi.fn()} />)
    expect(screen.getByText(/middle of a turn/)).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Move' })).toBeDisabled()
  })
})
