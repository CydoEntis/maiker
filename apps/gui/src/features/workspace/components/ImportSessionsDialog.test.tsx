import { render, screen, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { describe, expect, it, vi } from 'vitest'
import type { ImportableChat } from '@/api/daemon'
import { ImportSessionsDialog } from './ImportSessionsDialog'

const NOW = 2_000_000_000
const DAY = 86_400
const HOUR = 3_600

function chat(agent: 'claude' | 'codex', id: string, folder: string, first: string, age: number): ImportableChat {
  return { agent, folder, saved: { id, first_message: first, last_active: NOW - age } }
}

const RUNNING: ImportableChat = { ...chat('claude', 'r', '/code/app', 'Fix the login', 30), running: { pid: 42, started: 7, host: 'herdr' } }
const RECENT = chat('codex', 'b', '/code/app', 'Port the parser', 2 * HOUR)
const LIVE = chat('claude', 'c', '/code/api', 'Add the endpoint', 10)
const NAMED: ImportableChat = { agent: 'claude', folder: '/code/web', saved: { id: 'd', first_message: 'help me with this', title: 'Checkout redesign', last_active: NOW - 3 * DAY } }
const LIST = [RUNNING, RECENT, LIVE, NAMED]

function show(onImport = vi.fn(), list: readonly ImportableChat[] = LIST) {
  render(<div className="mx-app"><ImportSessionsDialog read={{ kind: 'listed', list }} now={NOW} home="" locked={false} onImport={onImport} onCancel={() => undefined} /></div>)
  return onImport
}

describe('Bring in sessions', () => {
  it('lists what runs elsewhere first, ticked and saying where, and brings in the ticked ones', async () => {
    const onImport = show()
    const running = screen.getByRole('heading', { name: 'Running now' })
    expect(running).toBeInTheDocument()
    expect(screen.getByRole('checkbox', { name: /Fix the login/ })).toBeChecked()
    expect(screen.getByText('Running in herdr: it stops there and continues here')).toBeInTheDocument()
    expect(screen.getByRole('checkbox', { name: /Port the parser/ })).not.toBeChecked()
    await userEvent.click(screen.getByRole('button', { name: 'Bring in 1 session' }))
    expect(onImport).toHaveBeenCalledWith([RUNNING])
  })

  it('lists a worktree under its project, with the worktree\'s own name on the row', () => {
    const tree: ImportableChat = { ...chat('claude', 'w', '/home/me/.trees/app/swift-lynx', 'Try the new layout', 40), running: { pid: 43, started: 8, host: 'tmux' }, project: '/code/app' }
    show(vi.fn(), [RUNNING, tree])
    const app = screen.getByRole('group', { name: 'app' })
    expect(within(app).getByRole('checkbox', { name: /Try the new layout/ })).toBeInTheDocument()
    expect(within(app).getByText('swift-lynx')).toBeInTheDocument()
    expect(screen.queryByRole('group', { name: 'swift-lynx' })).toBeNull()
  })

  it('leaves one used a moment ago that it did not see running unticked, and says to close it where it is open', async () => {
    const onImport = show()
    const api = screen.getByRole('group', { name: 'api' })
    expect(within(api).getByRole('checkbox', { name: /Add the endpoint/ })).not.toBeChecked()
    expect(within(api).getByText('May be open elsewhere: close it there first')).toBeInTheDocument()
    await userEvent.click(within(api).getByRole('checkbox', { name: /Add the endpoint/ }))
    await userEvent.click(screen.getByRole('button', { name: 'Bring in 2 sessions' }))
    expect(onImport).toHaveBeenCalledWith([RUNNING, LIVE])
  })

  it('keeps sessions older than a day behind Show older, with the name its agent gave them', async () => {
    show()
    expect(screen.queryByText('Checkout redesign')).toBeNull()
    await userEvent.click(screen.getByRole('button', { name: 'Show older (1)' }))
    const web = screen.getByRole('group', { name: 'web' })
    expect(within(web).getByText('Checkout redesign')).toBeInTheDocument()
    expect(within(web).getByText('› help me with this')).toBeInTheDocument()
    expect(within(web).getByText('3d ago')).toBeInTheDocument()
  })

  it('says why there is nothing to pick while it looks, when nothing is left, and for an older service', () => {
    const { rerender } = render(<ImportSessionsDialog read={{ kind: 'loading' }} now={NOW} home="" locked={false} onImport={() => undefined} onCancel={() => undefined} />)
    expect(screen.getByRole('status')).toHaveTextContent('Looking for sessions on this computer…')
    rerender(<ImportSessionsDialog read={{ kind: 'listed', list: [] }} now={NOW} home="" locked={false} onImport={() => undefined} onCancel={() => undefined} />)
    expect(screen.getByRole('status')).toHaveTextContent('Every one is already here.')
    rerender(<ImportSessionsDialog read={{ kind: 'older' }} now={NOW} home="" locked={false} onImport={() => undefined} onCancel={() => undefined} />)
    expect(screen.getByRole('status')).toHaveTextContent('needs a restart')
  })
})
