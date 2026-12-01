import { act, render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import type { DiagnosticsPreview, Reported } from '@/api/diagnostics'
import { InlineNote, ProblemLine } from '@/components/ui/feedback'
import { Toaster } from '@/components/ui/toaster'
import { clearProblems, closeReport, currentProblems, ProblemMachineContext, recordProblem } from '@/lib/problems'
import { resetToasts, toast } from '@/lib/toast'
import { ProblemsPage } from './ProblemsPage'
import { ReportDialog } from './ReportDialog'
import { watchProblems } from './watchProblems'

const mocks = vi.hoisted(() => ({
  prepareDiagnostics: vi.fn<(reported?: Reported) => Promise<DiagnosticsPreview>>(),
  saveDiagnostics: vi.fn<() => Promise<string | null>>(),
  logProblem: vi.fn<(line: string) => Promise<void>>(),
  copyText: vi.fn<(text: string) => Promise<void>>(),
}))
vi.mock('@/api/diagnostics', () => ({ prepareDiagnostics: mocks.prepareDiagnostics, saveDiagnostics: mocks.saveDiagnostics, logProblem: mocks.logProblem }))
vi.mock('@/lib/clipboard', () => ({ copyText: mocks.copyText }))

const PREVIEW: DiagnosticsPreview = {
  parts: [{ title: 'The problem', included: true, note: '1 line' }, { title: 'Desktop app log', included: false, note: 'Left out: there is no app log yet' }],
  summary: 'Maiker app 1.2.3',
  text: 'Maiker problem report',
}

beforeEach(() => {
  vi.clearAllMocks()
  mocks.prepareDiagnostics.mockResolvedValue(PREVIEW)
  mocks.copyText.mockResolvedValue()
  mocks.saveDiagnostics.mockResolvedValue(null)
  mocks.logProblem.mockResolvedValue()
  act(() => { clearProblems(); closeReport(); resetToasts() })
})

describe('reporting a problem', () => {
  it('opens from a line in a chat, with its machine, shows what it holds and copies that text', async () => {
    render(<><ProblemMachineContext.Provider value={3}><ProblemLine tone="error" title="Claude stopped" reason="It crashed (E-7F3A)" /></ProblemMachineContext.Provider><ReportDialog /></>)
    recordProblem({ title: 'Earlier', reason: 'before it' })
    await userEvent.click(screen.getByRole('button', { name: 'Report problem E-7F3A' }))

    expect(screen.getByRole('dialog', { name: 'Report problem' })).toBeVisible()
    expect(await screen.findByText('Left out: there is no app log yet')).toBeInTheDocument()
    expect(mocks.prepareDiagnostics.mock.calls[0]?.[0]).toMatchObject({ machine: 3 })
    expect(mocks.prepareDiagnostics.mock.calls[0]?.[0]?.problem).toContain('E-7F3A Claude stopped: It crashed')
    expect(mocks.copyText).not.toHaveBeenCalled()

    await userEvent.click(screen.getByRole('button', { name: 'Copy report' }))
    expect(mocks.copyText).toHaveBeenCalledWith(PREVIEW.text)
    expect(await screen.findByText(/^Copied/)).toBeInTheDocument()
    await userEvent.click(screen.getByRole('button', { name: 'Save' }))
    expect(mocks.saveDiagnostics).toHaveBeenCalledOnce()
    await userEvent.keyboard('{Escape}')
    expect(screen.queryByRole('dialog')).toBeNull()
  })

  it('still copies the problem itself when the logs cannot be read', async () => {
    mocks.prepareDiagnostics.mockRejectedValue(new Error('disk'))
    render(<><InlineNote title="Could not start" reason="no such agent" /><ReportDialog /></>)
    await userEvent.click(screen.getByRole('button', { name: /^Report problem E-/ }))
    expect(await screen.findByText(/could not be read: disk/)).toBeInTheDocument()
    await userEvent.click(screen.getByRole('button', { name: 'Copy report' }))
    expect(mocks.copyText.mock.calls[0]?.[0]).toContain('Could not start: no such agent')
  })

  it('records and offers a report for an error toast, with its own words, and for no other toast', async () => {
    render(<><Toaster /><ReportDialog /></>)
    act(() => { toast.success('Saved'); toast.failed('Could not open it', new Error('os error 2: no such file or directory')) })
    expect(currentProblems()).toHaveLength(1)
    expect(currentProblems()[0]).toMatchObject({ title: 'Could not open it', reason: 'os error 2: no such file or directory' })
    expect(screen.getAllByRole('button', { name: /^Report problem/ })).toHaveLength(1)
    await userEvent.click(screen.getByRole('button', { name: /^Report problem/ }))
    expect(screen.getByRole('dialog', { name: 'Report problem' })).toBeVisible()
    expect(currentProblems()).toHaveLength(1)
  })

  it('does not record a line that is only news or is fixing itself', () => {
    render(<><ProblemLine tone="working" running title="Reconnecting" reason="" /><ProblemLine tone="error" running title="Restarting" reason="" /><ProblemLine tone="caution" title="Context is full" reason="" /></>)
    expect(currentProblems()).toEqual([])
    expect(screen.queryByRole('button', { name: /^Report problem/ })).toBeNull()
  })
})

describe('what nobody caught', () => {
  it('is recorded and put in the app log', () => {
    const stop = watchProblems()
    window.dispatchEvent(new ErrorEvent('error', { error: new Error('broke'), message: 'broke' }))
    window.dispatchEvent(new ErrorEvent('error', { message: 'ResizeObserver loop completed with undelivered notifications.' }))
    expect(currentProblems()).toHaveLength(1)
    expect(mocks.logProblem).toHaveBeenCalledWith(expect.stringContaining('Something failed inside the window: broke'))
    stop()
  })
})

describe('Settings › Problems', () => {
  it('lists what was shown, opens a report of one, and clears', async () => {
    recordProblem({ title: 'Claude stopped', reason: 'It crashed (E-7F3A)' })
    recordProblem({ title: 'Claude stopped', reason: 'It crashed (E-7F3A)' })
    render(<><ProblemsPage /><ReportDialog /></>)
    expect(screen.getByText('Claude stopped ×2')).toBeInTheDocument()
    await userEvent.click(screen.getByRole('button', { name: 'Report problem E-7F3A' }))
    expect(screen.getByRole('dialog', { name: 'Report problem' })).toBeVisible()
    await userEvent.keyboard('{Escape}')
    await userEvent.click(screen.getByRole('button', { name: 'Clear' }))
    expect(screen.getByText('Nothing has gone wrong lately.')).toBeInTheDocument()
  })
})
