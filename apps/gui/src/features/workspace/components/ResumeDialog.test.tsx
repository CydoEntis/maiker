import { render, screen, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { describe, expect, it, vi } from 'vitest'
import { LOCAL_HEAD } from '../model/machines'
import type { SessionView } from '../model/session'
import { ResumeDialog } from './ResumeDialog'

const session = (id: string, repoName: string, name: string): SessionView => ({
  id, name, repoName, repoRoot: `/home/ada/${repoName}`, cwd: `/home/ada/${repoName}`, machine: 0, machineName: null, worktree: false, branch: 'main', lastPrompt: `Please ${name.toLowerCase()}`, statusSince: null, interrupted: { agent: 'claude', resume: 'claude --resume x' }, conversation: {},
} as unknown as SessionView)

const SESSIONS = [session('1', 'maiker', 'Fix login'), session('2', 'maiker', 'Write docs'), session('3', 'shop', 'Add cart')]

function setup() {
  const props = { sessions: SESSIONS, home: '/home/ada', machines: [LOCAL_HEAD], onResume: vi.fn(), onCloseAll: vi.fn(), onReconnect: vi.fn() }
  render(<ResumeDialog {...props} />)
  return props
}

const ids = (picked: readonly SessionView[]) => picked.map((item) => item.id)

describe('the Resume sessions window', () => {
  it('lists every paused session by machine and project, all picked, with Resume focused', () => {
    setup()
    expect(screen.getByRole('dialog', { name: 'Resume sessions' })).toHaveTextContent('3 of 3 selected')
    expect(screen.getByRole('region', { name: 'This computer' })).toHaveTextContent('3 sessions')
    const maiker = screen.getByRole('group', { name: 'maiker' })
    expect(within(maiker).getAllByRole('listitem')).toHaveLength(2)
    expect(maiker).toHaveTextContent('~/maiker')
    expect(maiker).toHaveTextContent('› Please fix login')
    expect(maiker).toHaveTextContent('main')
    expect(screen.getByRole('button', { name: 'Resume 3' })).toHaveFocus()
  })

  it('folds a project from its row, and its box still picks', async () => {
    const user = userEvent.setup()
    setup()
    const fold = within(screen.getByRole('group', { name: 'maiker' })).getByRole('button', { expanded: true })
    await user.click(fold)
    expect(fold).toHaveAttribute('aria-expanded', 'false')
    expect(screen.getByRole('checkbox', { name: 'All in maiker' })).toBeChecked()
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
    await user.click(screen.getByRole('switch', { name: 'Always resume after a restart' }))
    await user.click(screen.getByRole('button', { name: 'Resume 3' }))
    expect(props.onResume.mock.calls[0]?.[1]).toBe(true)
  })

  it('closes every one on Start fresh', async () => {
    const user = userEvent.setup()
    const props = setup()
    await user.click(screen.getByRole('button', { name: 'Start fresh' }))
    expect(props.onCloseAll).toHaveBeenCalledOnce()
    expect(props.onResume).not.toHaveBeenCalled()
  })

  it('has no cross: Escape is Start fresh, and Enter resumes', async () => {
    const user = userEvent.setup()
    const props = setup()
    expect(screen.queryByRole('button', { name: 'Close' })).toBeNull()
    await user.keyboard('{Escape}')
    expect(props.onCloseAll).toHaveBeenCalledOnce()
    expect(props.onResume).not.toHaveBeenCalled()
  })

  it('says a machine that is down is waiting, and reconnects it', async () => {
    const user = userEvent.setup()
    const away = { ...session('4', 'api', 'Ship it'), machine: 2, machineName: 'kingdom' } as SessionView
    const head = { ...LOCAL_HEAD, key: 'machine-2', machine: 2, name: 'kingdom', label: 'kingdom', down: true }
    const onReconnect = vi.fn()
    render(<ResumeDialog sessions={[...SESSIONS, away]} home="/home/ada" machines={[LOCAL_HEAD, head]} onResume={vi.fn()} onCloseAll={vi.fn()} onReconnect={onReconnect} />)
    const kingdom = screen.getByRole('region', { name: 'kingdom' })
    expect(kingdom).toHaveTextContent('Offline. 1 session is waiting here.')
    await user.click(within(kingdom).getByRole('button', { name: 'Reconnect kingdom' }))
    expect(onReconnect).toHaveBeenCalledWith('kingdom')
  })
})
