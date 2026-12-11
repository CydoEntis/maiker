import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { render, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { KeptWorktreesDialog, type KeptMachine } from './KeptWorktreesDialog'

const at = (repo: string, path: string, main = false) => ({ path, branch: path.split('/').at(-1) ?? '', main, repo })

const kept = vi.hoisted(() => ({
  0: [] as { path: string; branch: string; main: boolean; repo: string }[],
  4: [] as { path: string; branch: string; main: boolean; repo: string }[],
}))
const clean = { dirty: 0, merged: true, last_commit: '3 weeks ago', inactive_days: null, missing: false, branch: 'x' }
const removeWorktrees = vi.hoisted(() => vi.fn((items: readonly { path: string }[]) => Promise.resolve({ removed: items.map((item) => item.path), kept: [] })))
vi.mock('./api', () => ({
  keptWorktrees: vi.fn((machine: 0 | 4) => Promise.resolve(kept[machine])),
  worktreeStanding: vi.fn(() => Promise.resolve(clean)),
  worktreeOverlaps: vi.fn(() => Promise.resolve([])),
  mergeWorktree: vi.fn(),
  recreateWorktree: vi.fn(),
  removeWorktrees,
}))

const HERE: KeptMachine = { machine: 0, label: 'This computer', ready: true, why: null }
const DEVBOX: KeptMachine = { machine: 4, label: 'devbox', ready: true, why: null }
const BUILD: KeptMachine = { machine: 5, label: 'build', ready: false, why: 'build did not answer.' }

function show(busy: Record<number, string[]> = {}) {
  render(
    <div className="mx-app">
      <QueryClientProvider client={new QueryClient({ defaultOptions: { queries: { retry: false } } })}>
        <KeptWorktreesDialog machines={[HERE, DEVBOX, BUILD]} busyFolders={(machine) => busy[machine] ?? []} onClose={vi.fn()} />
      </QueryClientProvider>
    </div>,
  )
}

beforeEach(() => {
  removeWorktrees.mockClear()
  kept[0] = [at('shop', '/code/shop', true), at('shop', '/w/shop/fix'), at('notes', '/code/notes', true), at('notes', '/w/notes/draft')]
  kept[4] = [at('infra', '/srv/infra', true), at('infra', '/w/infra/rotate')]
})

describe('the Worktrees view', () => {
  it('lists every repository that keeps worktrees, on each machine, and says why a machine cannot be read', async () => {
    show()
    expect(await screen.findByRole('region', { name: 'shop on This computer' })).toBeInTheDocument()
    expect(screen.getByRole('region', { name: 'notes on This computer' })).toBeInTheDocument()
    const infra = await screen.findByRole('region', { name: 'infra on devbox' })
    expect(within(infra).getByText('/srv/infra')).toBeInTheDocument()
    expect(await within(infra).findByText('rotate')).toBeInTheDocument()
    expect(within(screen.getByRole('region', { name: 'build' })).getByText('build did not answer.')).toBeInTheDocument()
  })

  it('offers Merge only for this computer’s worktrees, whose git it runs', async () => {
    show()
    const here = await screen.findByRole('region', { name: 'shop on This computer' })
    const there = await screen.findByRole('region', { name: 'infra on devbox' })
    const notHere = /not offered for another machine/
    expect(await within(there).findByRole('button', { name: 'Merge' })).toBeDisabled()
    expect(within(there).getByRole('button', { name: 'Merge' })).toHaveAttribute('title', expect.stringMatching(notHere))
    expect(await within(here).findByRole('button', { name: 'Merge' })).not.toHaveAttribute('title', expect.stringMatching(notHere))
  })

  it('cleans up a machine’s stale worktrees on that machine, and never one a session works in', async () => {
    const user = userEvent.setup()
    show({ 0: ['/w/shop/fix'] })
    const there = await screen.findByRole('region', { name: 'infra on devbox' })
    await user.click(await within(there).findByRole('button', { name: 'Clean up 1 stale…' }))
    await waitFor(() => { expect(within(there).getByRole('button', { name: 'Remove 1 worktree' })).toBeEnabled() })
    await user.click(within(there).getByRole('button', { name: 'Remove 1 worktree' }))
    expect(removeWorktrees).toHaveBeenCalledWith([{ path: '/w/infra/rotate', force: false }], 4)

    const busy = screen.getByRole('region', { name: 'shop on This computer' })
    expect(within(busy).queryByRole('button', { name: /Clean up/ })).toBeNull()
  })

  it('says so when a machine keeps no worktrees', async () => {
    kept[4] = [at('infra', '/srv/infra', true)]
    show()
    expect(await within(screen.getByRole('region', { name: 'devbox' })).findByText('No worktrees kept here.')).toBeInTheDocument()
  })
})
