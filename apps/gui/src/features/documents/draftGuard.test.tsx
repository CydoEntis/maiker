import { act, render, renderHook, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { QueryClient } from '@tanstack/react-query'
import { useClosing } from '@/features/workspace/useClosing'
import { openArrangement, openDocumentBeside, type Layout } from '@/features/workspace/model/layout'
import { DocumentView } from './DocumentView'
import { DraftGuardHost } from './DraftGuardHost'
import { fakeDisk } from './documentTestIO'
import { discardAll, draftsMatching, guardDrafts, hasDrafts, inPane, ofSessions } from './draftGuard'

afterEach(() => { act(() => { discardAll(draftsMatching(() => true)) }) })

const view = (disk: ReturnType<typeof fakeDisk>, extra: Partial<React.ComponentProps<typeof DocumentView>> = {}) => (
  <DocumentView term={3} machine={0} path="README.md" root="/p" owner={{ paneId: 'pane9', sessionId: 'chat' }} onOpenPath={() => undefined} io={disk.io} ask={{ mode: 'edit', key: 0 }} {...extra} />
)
const open = (text = 'a\n', extra: Partial<React.ComponentProps<typeof DocumentView>> = {}) => {
  const disk = fakeDisk(text)
  const shown = render(<>{view(disk, extra)}<DraftGuardHost /></>)
  return { disk, ...shown }
}
const editor = () => screen.findByRole('textbox', { name: 'Edit README.md' })
const unsaved = () => screen.queryByRole('img', { name: 'Unsaved changes' })

describe('editing a markdown file', () => {
  it('shows that there are unsaved edits, and saves them with Ctrl+S', async () => {
    const user = userEvent.setup()
    const { disk } = open()
    const box = await editor()
    expect(unsaved()).toBeNull()
    expect(screen.getByRole('button', { name: 'Save' })).toBeDisabled()
    await user.type(box, 'b')
    expect(unsaved()).toBeInTheDocument()
    await user.keyboard('{Control>}s{/Control}')
    await waitFor(() => { expect(unsaved()).toBeNull() })
    expect(disk.disk.text).toBe('a\nb')
    expect(box).toHaveValue('a\nb')
    expect(screen.queryByText(/changed on disk/)).toBeNull()
  })

  it('saves with the Save button and with Cmd+S, keeping the file’s CRLF line endings', async () => {
    const user = userEvent.setup()
    const { disk } = open('a\r\nb\r\n')
    await user.type(await editor(), 'c{Enter}')
    await user.click(screen.getByRole('button', { name: 'Save' }))
    await waitFor(() => { expect(disk.disk.text).toBe('a\r\nb\r\nc\r\n') })
    await user.type(await editor(), 'd')
    await user.keyboard('{Meta>}s{/Meta}')
    await waitFor(() => { expect(disk.disk.text).toBe('a\r\nb\r\nc\r\nd') })
  })

  it('draws the unsaved text in Preview, and comes back to it in Edit', async () => {
    const user = userEvent.setup()
    open('')
    await user.type(await editor(), '## Draft')
    await user.click(screen.getByRole('radio', { name: 'Preview' }))
    expect(await screen.findByRole('heading', { name: 'Draft' })).toBeInTheDocument()
    expect(unsaved()).toBeInTheDocument()
    await user.click(screen.getByRole('radio', { name: 'Edit' }))
    expect(await editor()).toHaveValue('## Draft')
  })

  it('keeps the edits when the viewer is drawn again somewhere else', async () => {
    const user = userEvent.setup()
    const { disk, unmount } = open()
    await user.type(await editor(), 'b')
    unmount()
    render(view(disk, { ask: { mode: 'preview', key: 1 } }))
    expect(await editor()).toHaveValue('a\nb')
  })

  it('refuses a save over a file that changed on disk, and Overwrite writes the draft', async () => {
    const user = userEvent.setup()
    const { disk } = open()
    await user.type(await editor(), 'b')
    disk.agentEdits('the agent wrote this\n')
    await user.keyboard('{Control>}s{/Control}')
    expect(await screen.findByRole('alert')).toHaveTextContent('Nothing was saved')
    expect(disk.disk.text).toBe('the agent wrote this\n')
    await user.click(screen.getByRole('button', { name: 'Overwrite' }))
    await waitFor(() => { expect(disk.disk.text).toBe('a\nb') })
    expect(screen.queryByRole('alert')).toBeNull()
  })

  it('takes the file on disk on Reload', async () => {
    const user = userEvent.setup()
    const { disk } = open()
    await user.type(await editor(), 'b')
    disk.agentEdits('theirs\n')
    act(() => { window.dispatchEvent(new Event('focus')) })
    expect(await screen.findByText(/changed on disk while you were editing/)).toBeInTheDocument()
    expect(await editor()).toHaveValue('a\nb')
    await user.click(screen.getByRole('button', { name: 'Reload' }))
    await waitFor(async () => { expect(await editor()).toHaveValue('theirs\n') })
    expect(unsaved()).toBeNull()
  })

  it('says why a save failed, keeps the draft, and tries again on Retry', async () => {
    const user = userEvent.setup()
    const { disk } = open()
    vi.mocked(disk.io.save).mockRejectedValueOnce(new Error('the disk is full'))
    await user.type(await editor(), 'b')
    await user.keyboard('{Control>}s{/Control}')
    expect(await screen.findByRole('alert')).toHaveTextContent('the disk is full')
    expect(unsaved()).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: 'Retry' }))
    await waitFor(() => { expect(disk.disk.text).toBe('a\nb') })
  })

  it('offers no editor to a file that is not markdown, or whose service cannot check a version', async () => {
    const code = fakeDisk('x\n')
    const first = render(view(code, { path: 'src/a.ts', ask: undefined }))
    await screen.findByLabelText('Text of src/a.ts')
    expect(screen.queryByRole('radio', { name: 'Edit' })).toBeNull()
    first.unmount()
    const older = fakeDisk('x\n')
    vi.mocked(older.io.read).mockResolvedValue({ text: 'x\n', version: null })
    render(view(older))
    expect(await screen.findByText(/service is older/)).toBeInTheDocument()
    expect(screen.queryByRole('radio', { name: 'Edit' })).toBeNull()
  })
})

describe('the unsaved-work guard', () => {
  const typed = async () => {
    const user = userEvent.setup()
    const shown = open()
    await user.type(await editor(), 'b')
    return { user, ...shown }
  }

  it('goes at once when nothing is unsaved, or the draft is another pane’s', async () => {
    await typed()
    const go = vi.fn()
    guardDrafts(inPane('other'), go)
    guardDrafts(ofSessions(new Set(['elsewhere'])), go)
    expect(go).toHaveBeenCalledTimes(2)
  })

  it('opens on Keep editing, and Escape keeps the draft too', async () => {
    const { user } = await typed()
    const go = vi.fn()
    act(() => { guardDrafts(inPane('pane9'), go) })
    expect(await screen.findByRole('heading', { name: 'Discard changes to README.md?' })).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Keep editing' })).toHaveFocus()
    await user.keyboard('{Escape}')
    await waitFor(() => { expect(screen.queryByRole('alertdialog')).toBeNull() })
    expect(go).not.toHaveBeenCalled()
    expect(await editor()).toHaveValue('a\nb')
  })

  it('goes on after Discard, with nothing written', async () => {
    const { user, disk } = await typed()
    const go = vi.fn()
    act(() => { guardDrafts(inPane('pane9'), go) })
    await user.click(await screen.findByRole('button', { name: 'Discard' }))
    await waitFor(() => { expect(go).toHaveBeenCalledTimes(1) })
    expect(disk.disk.text).toBe('a\n')
    expect(hasDrafts()).toBe(false)
  })

  it('saves first on Save, and stays when the save is turned away', async () => {
    const { user, disk } = await typed()
    disk.agentEdits('theirs\n')
    const go = vi.fn()
    act(() => { guardDrafts(inPane('pane9'), go) })
    await user.click(within(await screen.findByRole('alertdialog')).getByRole('button', { name: 'Save' }))
    expect(await screen.findByText(/Nothing was saved/)).toBeInTheDocument()
    expect(go).not.toHaveBeenCalled()
    expect(hasDrafts()).toBe(true)
  })

  it('asks before the file pane closes', async () => {
    const { user } = await typed()
    let next = 0
    const makeId = () => (next++ === 0 ? 'tab' : `pane${String(next + 7)}`)
    const opened = openArrangement({ arrangements: [], activeId: null }, 'chat', makeId)
    const layout: Layout = openDocumentBeside(opened, 'chat', 'README.md', () => 'pane9') ?? opened
    const setLayout = vi.fn()
    const { result } = renderHook(() => useClosing({ setLayout, queryClient: new QueryClient(), layout, sessions: [], flash: vi.fn(), paneSessions: new Map(), agentTerminals: new Map(), confirm: vi.fn() }))
    act(() => { result.current.closePaneById('pane9') })
    expect(setLayout).not.toHaveBeenCalled()
    await user.click(await screen.findByRole('button', { name: 'Discard' }))
    await waitFor(() => { expect(setLayout).toHaveBeenCalledTimes(1) })
  })
})
