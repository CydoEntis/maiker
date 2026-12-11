import { render, screen, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { describe, expect, it, vi } from 'vitest'
import { MachinesSelect, type MachineEntry } from './MachinesSelect'

const LOCAL: MachineEntry = { id: 'local', local: true, name: 'This computer', host: 'This computer', status: 'online', sessions: 4 }
const AWAY: MachineEntry = { id: 'm1', local: false, name: 'kingdom', host: 'me@kingdom', status: 'offline', sessions: 0 }

function show(machines: MachineEntry[] = [LOCAL, AWAY]) {
  const calls = { onSelect: vi.fn(), onAddMachine: vi.fn() }
  render(<div className="mx-app"><button type="button">Elsewhere</button><MachinesSelect machines={machines} currentId="local" {...calls} /></div>)
  return { ...calls, user: userEvent.setup() }
}

const trigger = () => screen.getByRole('button', { name: /Machines$/ })

describe('the Machines button', () => {
  it('marks that one is offline', () => {
    show()
    expect(trigger()).toHaveTextContent('Machines')
    expect(screen.getByRole('img', { name: 'A machine is offline' })).toBeInTheDocument()
  })

  it('lists each with what it is doing, and picking one closes the menu', async () => {
    const { user, onSelect } = show()
    await user.click(trigger())
    const rows = within(screen.getByRole('group', { name: 'Machine list' })).getAllByRole('button')
    expect(rows.map((row) => row.textContent)).toEqual(['This computer4 sessions', 'kingdom, offline'])
    expect(screen.queryByRole('textbox', { name: 'Filter machines' })).not.toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: /kingdom/ }))
    expect(onSelect).toHaveBeenCalledWith('m1')
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument()
  })

  it('closes on Escape and on a click elsewhere', async () => {
    const { user } = show()
    await user.click(trigger())
    await user.keyboard('{Escape}')
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument()
    await user.click(trigger())
    await user.click(screen.getByRole('button', { name: 'Elsewhere' }))
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument()
  })

  it('opens the New machine window from its last row', async () => {
    const { user, onAddMachine } = show()
    await user.click(trigger())
    await user.click(screen.getByRole('button', { name: 'Add machine' }))
    expect(onAddMachine).toHaveBeenCalledOnce()
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument()
  })

  it('reconnects a machine that is down from its row', async () => {
    const onReconnect = vi.fn()
    const user = userEvent.setup()
    render(<div className="mx-app"><MachinesSelect machines={[LOCAL, { ...AWAY, reconnectable: true }]} currentId="local" onSelect={vi.fn()} onAddMachine={vi.fn()} onReconnect={onReconnect} /></div>)
    await user.click(trigger())
    await user.click(screen.getByRole('button', { name: 'Reconnect kingdom' }))
    expect(onReconnect).toHaveBeenCalledExactlyOnceWith('m1')
  })

  it('offers a filter only past eight machines', async () => {
    const many = Array.from({ length: 9 }, (_, index) => ({ ...AWAY, id: `m${String(index)}`, name: `box-${String(index)}` }))
    const { user } = show(many)
    await user.click(trigger())
    await user.type(screen.getByRole('textbox', { name: 'Filter machines' }), 'box-7')
    expect(within(screen.getByRole('group', { name: 'Machine list' })).getAllByRole('button')).toHaveLength(1)
  })
})
