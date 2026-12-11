import { render, screen, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { describe, expect, it, vi } from 'vitest'
import type { SessionView } from '../model/session'
import { ResumeDialog } from './ResumeDialog'

const session = (id: string, repoName: string, name: string): SessionView => ({
  id, name, repoName, repoRoot: `/home/ada/${repoName}`, cwd: `/home/ada/${repoName}`, machine: 0, machineName: null, worktree: false, interrupted: { agent: 'claude', resume: 'claude --resume x' }, conversation: {},
} as unknown as SessionView)

const SESSIONS = [session('1', 'maiker', 'Fix login'), session('2', 'maiker', 'Write docs'), session('3', 'shop', 'Add cart')]

function setup() {
  const props = { sessions: SESSIONS, home: '/home/ada', onResume: vi.fn(), onCloseAll: vi.fn() }
  render(<ResumeDialog {...props} />)
  return props
}

const ids = (picked: readonly SessionView[]) => picked.map((item) => item.id)

describe('the Resume sessions window', () => {
  it('lists every paused session by project, all picked, with Resume focused', () => {
    setup()
    expect(screen.getByRole('dialog', { name: 'Resume sessions' })).toHaveTextContent('3 of 3 selected')
    expect(within(screen.getByRole('region', { name: 'maiker' })).getAllByRole('listitem')).toHaveLength(2)
    expect(screen.getByRole('region', { name: 'maiker' })).toHaveTextContent('~/maiker')
    expect(screen.getByRole('button', { name: 'Resume 3' })).toHaveFocus()
  })

  it('resumes only what stays ticked', async () => {
    const user = userEvent.setup()
    const props = setup()
    await user.click(screen.getByRole('checkbox', { name: /Write docs/ }))
    expect(screen.getByRole('checkbox', { name: 'All in maiker' })).toBePartiallyChecked()
    expect(screen.getByRole('status')).toHaveTextContent('2 of 3 selected, 1 will close')
    await user.click(screen.getByRole('button', { name: 'Resume 2' }))
    expect(ids(props.onResume.mock.calls[0]?.[0] as SessionView[])).toEqual(['1', '3'])
    expect(props.onResume.mock.calls[0]?.[1]).toBe(false)
  })

  it('ticks and unticks a whole project, and everything', async () => {
    const user = userEvent.setup()
    setup()
    await user.click(screen.getByRole('checkbox', { name: 'All in maiker' }))
    expect(screen.getByRole('button', { name: 'Resume 1' })).toBeEnabled()
    await user.click(screen.getByRole('button', { name: 'Select all' }))
    await user.click(screen.getByRole('button', { name: 'Select none' }))
    expect(screen.getByRole('button', { name: 'Resume' })).toBeDisabled()
  })

  it('passes on "Always resume"', async () => {
    const user = userEvent.setup()
    const props = setup()
    await user.click(screen.getByRole('checkbox', { name: 'Always resume after a restart' }))
    await user.click(screen.getByRole('button', { name: 'Resume 3' }))
    expect(props.onResume.mock.calls[0]?.[1]).toBe(true)
  })

  it('closes every one on Close all', async () => {
    const user = userEvent.setup()
    const props = setup()
    await user.click(screen.getByRole('button', { name: 'Close all' }))
    expect(props.onCloseAll).toHaveBeenCalledOnce()
    expect(props.onResume).not.toHaveBeenCalled()
  })

  it('has no cross and stays open on Escape: every session is resumed or closed here', async () => {
    const user = userEvent.setup()
    const props = setup()
    expect(screen.queryByRole('button', { name: 'Close' })).toBeNull()
    await user.keyboard('{Escape}')
    expect(screen.getByRole('dialog', { name: 'Resume sessions' })).toBeInTheDocument()
    expect(props.onCloseAll).not.toHaveBeenCalled()
    expect(props.onResume).not.toHaveBeenCalled()
  })
})
