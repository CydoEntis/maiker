import { render, screen, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { describe, expect, it, vi } from 'vitest'
import type { ImportableChat } from '@/api/daemon'
import { ImportSessionsDialog } from './ImportSessionsDialog'

const NOW = 2_000_000_000
const DAY = 86_400

function chat(agent: 'claude' | 'codex', id: string, folder: string, first: string, age: number): ImportableChat {
  return { agent, folder, saved: { id, first_message: first, last_active: NOW - age } }
}

const LOGIN = chat('claude', 'a', '/code/app', 'Fix the login', DAY)
const OLD = chat('codex', 'b', '/code/app', 'Port the parser', 30 * DAY)
const LIVE = chat('claude', 'c', '/code/api', 'Add the endpoint', 10)
const NAMED: ImportableChat = { agent: 'claude', folder: '/code/web', saved: { id: 'd', first_message: 'help me with this', title: 'Checkout redesign', last_active: NOW - 3 * DAY } }
const LIST = [LOGIN, LIVE, OLD]

function show(onImport = vi.fn()) {
  render(<div className="mx-app"><ImportSessionsDialog read={{ kind: 'listed', list: LIST }} now={NOW} home="" locked={false} onImport={onImport} onCancel={() => undefined} /></div>)
  return onImport
}

describe('Bring in sessions', () => {
  it('lists the sessions by project with the recent ones ticked, and brings in the ticked ones', async () => {
    const onImport = show()

    const app = screen.getByRole('region', { name: 'app' })
    expect(within(app).getByRole('checkbox', { name: /Fix the login/ })).toBeChecked()
    expect(within(app).getByRole('checkbox', { name: /Port the parser/ })).not.toBeChecked()
    await userEvent.click(screen.getByRole('button', { name: 'Bring in 1 session' }))
    expect(onImport).toHaveBeenCalledWith([LOGIN])
  })

  it('leaves a session used a moment ago unticked and says to close it where it is open', async () => {
    const onImport = show()

    const api = screen.getByRole('region', { name: 'api' })
    expect(within(api).getByRole('checkbox', { name: /Add the endpoint/ })).not.toBeChecked()
    expect(within(api).getByText('May be open elsewhere: close it there first')).toBeInTheDocument()
    await userEvent.click(within(api).getByRole('checkbox', { name: /Add the endpoint/ }))
    await userEvent.click(screen.getByRole('button', { name: 'Bring in 2 sessions' }))
    expect(onImport).toHaveBeenCalledWith([LOGIN, LIVE])
  })

  it('shows the name its agent gave a session, its agent and how long ago it was used', () => {
    render(<div className="mx-app"><ImportSessionsDialog read={{ kind: 'listed', list: [NAMED, LOGIN] }} now={NOW} home="" locked={false} onImport={() => undefined} onCancel={() => undefined} /></div>)

    const web = screen.getByRole('region', { name: 'web' })
    expect(within(web).getByText('Checkout redesign')).toBeInTheDocument()
    expect(within(web).queryByText('help me with this')).toBeNull()
    expect(within(web).getByText('3d')).toBeInTheDocument()
    expect(within(web).getByText('Claude')).toBeInTheDocument()
    expect(within(screen.getByRole('region', { name: 'app' })).getByText('Fix the login')).toBeInTheDocument()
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
