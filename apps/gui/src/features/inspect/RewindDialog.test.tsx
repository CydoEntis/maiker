import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { render, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { invoke, isTauri } from '@tauri-apps/api/core'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { RewindDialog } from './RewindDialog'
import { BEFORE_RESTORE } from './rewindPoints'

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn(), isTauri: vi.fn() }))

const BEFORE = '0123456789abcdef0123456789abcdef01234567'
const UNDO = 'fedcba9876543210fedcba9876543210fedcba98'

/** The daemon of machine 2, as the window reaches it: its snapshots, what a rewind changes, and the rewind; each call is kept. */
function daemon(restore: () => Promise<unknown> = () => Promise.resolve({ Restored: 2 })) {
  vi.mocked(isTauri).mockReturnValue(true)
  vi.mocked(invoke).mockReset().mockImplementation((command, args) => {
    if (command === 'restore_snapshot') return restore()
    const question = (args as { question: string | Record<string, unknown> }).question
    if (question === 'Snapshots') {
      return Promise.resolve({ Snapshots: [{ commit: UNDO, at: 1_800_000_300, why: BEFORE_RESTORE }, { commit: BEFORE, at: 1_800_000_100, why: "before claude's turn" }] })
    }
    if (typeof question === 'object' && 'RestoreFiles' in question) return Promise.resolve({ RestoreFiles: { paths: ['src/a.rs', 'src/b.rs'], total: 3 } })
    return Promise.reject(new Error('unexpected question'))
  })
}

function show() {
  const onNotice = vi.fn()
  const onClose = vi.fn()
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  render(<QueryClientProvider client={client}><RewindDialog term={5} machine={2} onNotice={onNotice} onClose={onClose} /></QueryClientProvider>)
  return { onNotice, onClose }
}

describe('rewinding to before a turn', () => {
  beforeEach(() => { vi.mocked(invoke).mockReset() })

  it('lists the turns, says what a rewind changes back, and rewinds on that machine, telling the agent', async () => {
    daemon()
    const { onNotice, onClose } = show()
    const user = userEvent.setup()
    const turns = await screen.findByRole('list', { name: 'Turns kept, newest first' })
    expect(within(turns).getAllByRole('button').map((row) => row.textContent)).toEqual([expect.stringContaining('Undo the rewind'), expect.stringContaining("Before claude's turn")])
    expect(screen.getByRole('button', { name: 'Rewind' })).toBeDisabled()

    await user.click(within(turns).getByRole('button', { name: /Before claude's turn/ }))
    const files = await screen.findByRole('list', { name: 'Files the rewind changes' })
    expect(within(files).getAllByRole('listitem').map((line) => line.textContent)).toEqual(['src/a.rs', 'src/b.rs', 'and 1 more'])
    expect(screen.getByText('3 files change back:')).toBeInTheDocument()
    expect(vi.mocked(invoke)).not.toHaveBeenCalledWith('restore_snapshot', expect.anything())

    await user.click(screen.getByRole('button', { name: 'Rewind' }))
    await waitFor(() => { expect(onClose).toHaveBeenCalled() })
    expect(vi.mocked(invoke)).toHaveBeenCalledWith('restore_snapshot', { machine: 2, term: 5, commit: BEFORE, tellAgent: true })
    expect(onNotice).toHaveBeenCalledWith(expect.stringContaining('Rewound 2 files'))
  })

  it('undoes a rewind from its own row, and can leave the agent untold', async () => {
    daemon()
    show()
    const user = userEvent.setup()
    await user.click(await screen.findByRole('button', { name: /Undo the rewind made then/ }))
    await user.click(screen.getByRole('checkbox', { name: 'Tell the agent its files were rewound' }))
    await user.click(screen.getByRole('button', { name: 'Undo the rewind' }))
    await waitFor(() => { expect(vi.mocked(invoke)).toHaveBeenCalledWith('restore_snapshot', { machine: 2, term: 5, commit: UNDO, tellAgent: false }) })
  })

  it('shows the refusal while an agent works, in the daemon’s words, and stays open', async () => {
    daemon(() => Promise.reject(new Error('An agent is working in this checkout; wait for it to finish before restoring')))
    const { onClose } = show()
    const user = userEvent.setup()
    await user.click(await screen.findByRole('button', { name: /Before claude's turn/ }))
    await user.click(screen.getByRole('button', { name: 'Rewind' }))
    expect(await screen.findByRole('alert')).toHaveTextContent('An agent is working in this checkout')
    expect(onClose).not.toHaveBeenCalled()
  })
})
