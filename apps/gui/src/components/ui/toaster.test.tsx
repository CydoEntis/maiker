import { act, render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { resetToasts, toast, TOAST_HIDE_MS } from '@/lib/toast'
import { Toaster } from './toaster'

/** A little over the toaster's fold delay. */
const FOLD_WAIT_MS = 200

describe('the toaster', () => {
  beforeEach(() => { vi.useFakeTimers({ shouldAdvanceTime: true }); resetToasts() })
  afterEach(() => { resetToasts(); vi.useRealTimers() })

  it('opens the whole stack while the pointer is on it and closes it after', async () => {
    const user = userEvent.setup({ advanceTimers: vi.advanceTimersByTime })
    render(<Toaster />)
    act(() => { toast.error('One'); toast.error('Two'); toast.error('Three'); toast.error('Four') })
    await user.hover(screen.getByText('Four'))
    expect(screen.getAllByRole('alert')).toHaveLength(4)
    expect(screen.queryByText(/more, hover to see all/)).not.toBeInTheDocument()
    await user.unhover(screen.getByText('Four'))
    act(() => { vi.advanceTimersByTime(FOLD_WAIT_MS) })
    expect(screen.getAllByRole('alert')).toHaveLength(1)
    expect(screen.getByText('3 more, hover to see all')).toBeInTheDocument()
  })

  it('stays open when the pointer is off the stack for a moment and back, so a gap does not make it flicker', async () => {
    const user = userEvent.setup({ advanceTimers: vi.advanceTimersByTime })
    render(<Toaster />)
    act(() => { toast.error('One'); toast.error('Two'); toast.error('Three'); toast.error('Four') })
    await user.hover(screen.getByText('Four'))
    await user.unhover(screen.getByText('Four'))
    expect(screen.getAllByRole('alert')).toHaveLength(4)
    await user.hover(screen.getByText('Three'))
    act(() => { vi.advanceTimersByTime(FOLD_WAIT_MS * 2) })
    expect(screen.getAllByRole('alert')).toHaveLength(4)
  })

  it('does not hide a note while the pointer is on the stack', async () => {
    const user = userEvent.setup({ advanceTimers: vi.advanceTimersByTime })
    render(<Toaster />)
    act(() => { toast.info('Put away Parser fix') })
    await user.hover(screen.getByText('Put away Parser fix'))
    act(() => { vi.advanceTimersByTime(TOAST_HIDE_MS * 2) })
    expect(screen.getByText('Put away Parser fix')).toBeInTheDocument()
    await user.unhover(screen.getByText('Put away Parser fix'))
    act(() => { vi.advanceTimersByTime(FOLD_WAIT_MS) })
    act(() => { vi.advanceTimersByTime(TOAST_HIDE_MS) })
    expect(screen.queryByRole('status')).not.toBeInTheDocument()
    // It fades out for a moment, then is gone.
    act(() => { vi.advanceTimersByTime(TOAST_HIDE_MS) })
    expect(screen.queryByText('Put away Parser fix')).not.toBeInTheDocument()
  })

  it('marks a toast that never hides itself, so its dismiss button shows at rest', () => {
    render(<Toaster />)
    act(() => { toast.warning('kingdom is not connected') })
    expect(screen.getByText('kingdom is not connected').closest('.mx-toast')).toHaveClass('is-sticky')
    expect(screen.getByRole('button', { name: 'Dismiss' })).toBeInTheDocument()
    act(() => { toast.info('Put away Parser fix') })
    expect(screen.getByText('Put away Parser fix').closest('.mx-toast')).not.toHaveClass('is-sticky')
  })

  it('keeps what needs you at the bottom of the stack, and shows it when the stack is folded', () => {
    render(<Toaster />)
    act(() => { toast.needs('Login bug'); toast.error('One'); toast.error('Two') })
    expect(screen.getByText('2 more, hover to see all')).toBeInTheDocument()
    expect(screen.getByText('Login bug')).toBeInTheDocument()
    expect(screen.queryByText('Two')).not.toBeInTheDocument()
  })

  it('marks a confirmation with a green dot', () => {
    render(<Toaster />)
    act(() => { toast.success('Committed') })
    expect(screen.getByText('Committed').closest('.mx-toast')?.querySelector('.mx-toast-dot')).not.toBeNull()
  })
})
