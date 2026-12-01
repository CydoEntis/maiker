import { render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import type { ReactNode } from 'react'
import { afterEach, describe, expect, it, vi } from 'vitest'
import ErrorBoundary from './ErrorBoundary'

describe('ErrorBoundary', () => {
  afterEach(() => vi.restoreAllMocks())

  it('shows a reload action when a child crashes', () => {
    vi.spyOn(console, 'error').mockImplementation(() => undefined)
    function BrokenWidget(): ReactNode {
      throw new Error('private internal details')
    }

    render(<ErrorBoundary><BrokenWidget /></ErrorBoundary>)

    expect(screen.getByRole('alert')).toHaveTextContent('Maiker hit a problem')
    expect(screen.getByRole('button', { name: 'Reload app' })).toBeInTheDocument()
    expect(screen.queryByText('private internal details')).not.toBeInTheDocument()
  })

  it('names the problem by its code and opens its report', async () => {
    vi.spyOn(console, 'error').mockImplementation(() => undefined)
    function BrokenWidget(): ReactNode {
      throw new Error('private internal details')
    }
    render(<ErrorBoundary><BrokenWidget /></ErrorBoundary>)

    expect(screen.getByText(/^Problem code: E-[0-9A-F]{4}$/)).toBeInTheDocument()
    await userEvent.click(screen.getByRole('button', { name: 'Report problem' }))
    expect(screen.getByText('The window could not be drawn')).toBeInTheDocument()
    // Outside the desktop app there are no logs to read; the problem itself can still be copied.
    expect(await screen.findByText(/logs could not be read/)).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Copy report' })).toBeEnabled()
  })
})
