import { render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import type { FolderListing } from '@/api/folders'
import { OpenProjectPalette } from './OpenProjectPalette'
import type { PaletteMachine } from './openPalette'
import type { PaletteServices } from './paletteShell'

/** The clone the palette started: how to end it, and the cancel it was given. */
const machine = vi.hoisted(() => ({
  end: null as ((outcome: { folder: string } | { refused: string }) => void) | null,
  cancel: vi.fn<() => Promise<void>>(),
}))

vi.mock('@/api/cloneRepository', async (original) => ({
  ...(await original<typeof import('@/api/cloneRepository')>()),
  cloneRepository: (_machine: number, _address: string, _parent: string, _onProgress: unknown, onStarted?: (cancel: () => Promise<void>) => void) =>
    new Promise<string>((resolve, reject) => {
      machine.end = (outcome) => { if ('folder' in outcome) resolve(outcome.folder); else reject(new Error(outcome.refused)) }
      onStarted?.(machine.cancel)
    }),
}))

const LOCAL: PaletteMachine = { machine: 0, name: null, label: 'This computer', address: null, ready: true, why: null, start: '/home/me/code' }

const services: PaletteServices = {
  list: (_machine, path) => Promise.resolve<FolderListing>({ path, exists: true, entries: [], truncated: false, can_create: true }),
  create: (_machine, parent, name) => Promise.resolve({ kind: 'created', path: `${parent}/${name}` }),
  closed: () => Promise.resolve([]),
  chooseSystemFolder: null,
}

function cloneFromUrl() {
  const onClose = vi.fn()
  const onTake = vi.fn(() => Promise.resolve())
  render(<OpenProjectPalette mode="open" start={{ kind: 'url' }} machines={[LOCAL]} localOs="linux" home="/home/me" opened={[]} onTake={onTake} onClose={onClose} services={services} />)
  return { onClose, onTake, user: userEvent.setup(), field: () => screen.getByRole('combobox') }
}

beforeEach(() => {
  machine.end = null
  machine.cancel.mockReset().mockImplementation(() => {
    machine.end?.({ refused: 'The clone was cancelled' })
    return Promise.resolve()
  })
})

describe('cancelling a clone in the palette', () => {
  it('offers Cancel while it runs, and goes back to the address when the machine has stopped it', async () => {
    const { user, field, onClose, onTake } = cloneFromUrl()
    await user.type(field(), 'github.com/owner/repo{Enter}')
    expect(await screen.findByText('Cloning owner/repo')).toBeInTheDocument()

    await user.click(screen.getByRole('button', { name: 'Cancel' }))

    expect(machine.cancel).toHaveBeenCalledOnce()
    await waitFor(() => { expect(screen.queryByText('Cloning owner/repo')).toBeNull() })
    // Nothing is said to have failed: the person asked for it to stop.
    expect(screen.queryByText('Could not clone the repository')).toBeNull()
    expect(screen.getByRole('option', { name: /Clone owner\/repo/ })).toBeInTheDocument()
    expect(onTake).not.toHaveBeenCalled()
    expect(onClose).not.toHaveBeenCalled()
  })

  it('stops the clone on Escape and keeps the palette open', async () => {
    const { user, field, onClose } = cloneFromUrl()
    await user.type(field(), 'github.com/owner/repo{Enter}')
    await screen.findByText('Cloning owner/repo')

    await user.keyboard('{Escape}')

    expect(machine.cancel).toHaveBeenCalledOnce()
    await waitFor(() => { expect(screen.queryByText('Cloning owner/repo')).toBeNull() })
    expect(onClose).not.toHaveBeenCalled()
  })

  it('says why when the machine cannot cancel, and the clone runs on to its end', async () => {
    machine.cancel.mockReset().mockRejectedValue(new Error('the Maiker service running is older than this app'))
    const { user, field, onTake } = cloneFromUrl()
    await user.type(field(), 'github.com/owner/repo{Enter}')
    await screen.findByText('Cloning owner/repo')

    await user.click(screen.getByRole('button', { name: 'Cancel' }))

    expect(await screen.findByText(/Could not cancel: the Maiker service running is older than this app/)).toBeInTheDocument()
    machine.end?.({ folder: '/home/me/code/repo' })
    await waitFor(() => { expect(onTake).toHaveBeenCalledWith({ machine: 0, folder: '/home/me/code/repo' }) })
  })
})
