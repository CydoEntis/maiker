import { render, screen, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { describe, expect, it, vi } from 'vitest'
import type { Conversation } from '@/data/preview'
import { toSessionView } from '../model/session'
import { StatusHistoryDialog } from './StatusHistoryDialog'

const DETAILS = { asking: '', interrupted: null, usage: { context: null, cost: null, tokens: null } }

function session(details: Partial<NonNullable<Conversation['details']>>) {
  return toSessionView(
    { id: 't1', generation: 0, kind: 'terminal', title: '', project: '', folder: '/home/me/app', cwd: '/home/me/app', repo: 'app', branch: 'feat/x', provider: 'Claude', status: 'done', updated: null, model: '', permission: '', context: null, nativePane: 1, hasDiff: false, agent: 'claude', summary: '', details: { ...DETAILS, timeline: [], ...details } },
    '/home/me',
  )
}

describe('the status history', () => {
  it('says the status now and why, then every change newest first, with a refused report shown as ignored', () => {
    render(<StatusHistoryDialog
      session={session({
        statusWhy: 'hook: Stop',
        since: 1_800_000_200,
        timeline: [
          { at: 1_800_000_000, kind: 'Working', detail: 'hook: UserPromptSubmit' },
          { at: 1_800_000_200, kind: 'Done', detail: 'hook: Stop' },
        ],
        ignored: [{ at: 1_800_000_100, why: 'hook: Stop from an agent this one started' }],
      })}
      onClose={() => {}}
    />)
    expect(screen.getByText('Done')).toBeInTheDocument()
    expect(screen.getByText(/Claude reported “Stop”/)).toBeInTheDocument()
    const lines = within(screen.getByRole('list', { name: 'Status changes, newest first' })).getAllByRole('listitem')
    expect(lines.map((line) => line.textContent)).toEqual([
      expect.stringContaining('Finished the turnhook: Stop'),
      expect.stringContaining('Ignoredhook: Stop from an agent this one started'),
      expect.stringContaining('Started workinghook: UserPromptSubmit'),
    ])
    expect(lines[1]).toHaveClass('is-ignored')
  })

  it('says there is nothing yet, and closes', async () => {
    const onClose = vi.fn()
    render(<StatusHistoryDialog session={session({})} onClose={onClose} />)
    expect(screen.getByRole('status')).toHaveTextContent('Nothing yet')
    await userEvent.setup().click(screen.getAllByRole('button', { name: 'Close' })[0] as HTMLElement)
    expect(onClose).toHaveBeenCalled()
  })
})
