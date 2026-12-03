import { render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { Toaster } from '@/components/ui/toaster'
import { resetToasts } from '@/lib/toast'
import type { MachineHead } from './model/machines'
import { useMachineToasts } from './useMachineToasts'

const DOWN = {
  key: 'machine-4', machine: 4, name: 'devbox', label: 'devbox', chip: null, why: 'Cannot reach devbox.', failure: null, fixCommand: null,
  said: null, loginCommand: null, target: null, down: true, downSince: null, grants: { clipboard: false, notices: false },
  updateCommand: null, updateAction: null,
} satisfies MachineHead

function Probe({ onRetry }: { onRetry: (name: string) => void }) {
  useMachineToasts({ heads: [DOWN], updating: {}, onRetry, onUpdate: vi.fn() })
  return null
}

describe('the machine not connected toast', () => {
  beforeEach(() => { resetToasts() })
  afterEach(() => { resetToasts() })

  it('has Retry and a Close beside it, and Close closes it without retrying', async () => {
    const onRetry = vi.fn()
    render(<><Toaster /><Probe onRetry={onRetry} /></>)
    expect(await screen.findByText('devbox is not connected')).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Retry' })).toBeInTheDocument()

    await userEvent.click(screen.getByRole('button', { name: 'Close' }))

    await waitFor(() => { expect(screen.queryByText('devbox is not connected')).not.toBeInTheDocument() })
    expect(onRetry).not.toHaveBeenCalled()
  })
})
