import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { render, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { WorktreesTab } from './WorktreesTab'

const entry = (branch: string, main = false) => ({ path: `/code/${branch}`, branch, main, repo: 'shop' })

vi.mock('@/features/inspect/api', () => ({
  repoWorktrees: vi.fn(() => Promise.resolve([entry('main', true), entry('shipped'), entry('quiet'), entry('unsaved'), entry('open')])),
}))

const standings = vi.hoisted(() => {
  const clean = { dirty: 0, merged: true, last_commit: '3 weeks ago', inactive_days: null, missing: false }
  return {
    shipped: { ...clean, branch: 'shipped' },
    quiet: { ...clean, branch: 'quiet', merged: false, inactive_days: 30 },
    unsaved: { ...clean, branch: 'unsaved', dirty: 2, inactive_days: 40 },
    open: { ...clean, branch: 'open' },
  }
})
const removeWorktrees = vi.hoisted(() => vi.fn((items: readonly { path: string }[]) => Promise.resolve({ removed: items.map((item) => item.path), kept: [] })))
vi.mock('./api', () => ({
  worktreeStanding: vi.fn((_repo: string, folder: string) => Promise.resolve(standings[folder.slice('/code/'.length) as keyof typeof standings])),
  worktreeOverlaps: vi.fn(() => Promise.resolve([])),
  mergeWorktree: vi.fn(),
  recreateWorktree: vi.fn(),
  removeWorktrees,
}))

function show(machine = 0) {
  render(
    <QueryClientProvider client={new QueryClient({ defaultOptions: { queries: { retry: false } } })}>
      <WorktreesTab term={1} machine={machine} machineName={machine === 0 ? null : 'vps'} busyFolders={['/code/open/src']} onNew={vi.fn()} />
    </QueryClientProvider>,
  )
}

const rowOf = async (branch: string) => (await screen.findByText(branch)).closest('li') as HTMLElement

describe('the Worktrees tab', () => {
  beforeEach(() => { removeWorktrees.mockClear() })

  it('says why each worktree is still there, and does not remove one a session works in', async () => {
    show()
    expect(await within(await rowOf('unsaved')).findByText(/2 uncommitted changes/)).toBeInTheDocument()
    const open = await rowOf('open')
    expect(await within(open).findByText(/in use: 1 session/)).toBeInTheDocument()
    expect(within(open).getByRole('button', { name: 'Remove' })).toBeDisabled()
    expect(screen.queryByText('main')).toBeNull()
  })

  it('cleans up only the stale ones, and one that loses commits only when ticked', async () => {
    const user = userEvent.setup()
    show()
    await user.click(await screen.findByRole('button', { name: 'Clean up 2 stale…' }))
    const question = screen.getByRole('region', { name: 'Remove stale worktrees' })
    // Neither uncommitted work nor a worktree in use is ever offered.
    expect(within(question).queryByText('unsaved')).toBeNull()
    expect(within(question).queryByText('open')).toBeNull()
    expect(removeWorktrees).not.toHaveBeenCalled()

    await waitFor(() => { expect(within(question).getByRole('button', { name: 'Remove 1 worktree' })).toBeEnabled() })
    await user.click(within(question).getByRole('checkbox', { name: /quiet/ }))
    await user.click(within(question).getByRole('button', { name: 'Remove 2 worktrees' }))

    expect(removeWorktrees).toHaveBeenCalledWith([{ path: '/code/shipped', force: false }, { path: '/code/quiet', force: false }], 0)
    expect(await screen.findByText('Removed 2 worktrees.')).toBeInTheDocument()
  })

  it('removes nothing when the question is cancelled with Escape', async () => {
    const user = userEvent.setup()
    show()
    await user.click(await screen.findByRole('button', { name: 'Clean up 2 stale…' }))
    await user.keyboard('{Escape}')
    expect(screen.getByRole('list', { name: 'Worktrees' })).toBeInTheDocument()
    expect(removeWorktrees).not.toHaveBeenCalled()
  })

  it('says worktrees of another machine are not managed from here', () => {
    show(1)
    expect(screen.getByRole('status')).toHaveTextContent('Worktrees is local-only in v1')
  })
})
