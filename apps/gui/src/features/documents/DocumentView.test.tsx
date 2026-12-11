import { describe, expect, it, vi } from 'vitest'
import { useState } from 'react'
import { act, cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { DocumentView } from './DocumentView'
import { fakeDisk } from './documentTestIO'
import type { DocumentIO } from './useDocument'

const open = (io: DocumentIO, extra: Partial<React.ComponentProps<typeof DocumentView>> = {}) =>
  render(<DocumentView term={3} machine={0} path="README.md" root="/project" onOpenPath={() => undefined} io={io} ask={{ mode: 'preview', key: 0 }} {...extra} />)

describe('the document viewer', () => {

  it('never runs the file: raw HTML is text, a javascript link is only its label, an image is not loaded', async () => {
    const { io } = fakeDisk('<script>window.__ran = true</script>\n\n<img src="x" onerror="window.__ran = true">\n\n[click](javascript:alert(1)) ![pic](https://example.test/p.png)\n')
    const { container } = open(io)
    await screen.findByText(/click/)
    expect(container.querySelector('script, img, iframe')).toBeNull()
    expect(screen.queryByRole('link')).toBeNull()
    expect((window as unknown as { __ran?: boolean }).__ran).toBeUndefined()
    expect(container.textContent).toContain('<script>window.__ran = true</script>')
    expect(screen.getByText(/click/).closest('button')).toBeNull()
  })

  it('draws a very large file without a link or an element it should not have', async () => {
    const big = `${'word '.repeat(60_000)}\n\n[ok](docs/a.md)\n`
    const { io } = fakeDisk(big)
    const { container } = open(io)
    await waitFor(() => { expect(container.textContent).toContain('ok') })
    expect(container.querySelector('script')).toBeNull()
  })

  it('opens a link to another markdown file of the project in the same viewer, and leaves web links to the browser path', async () => {
    const user = userEvent.setup()
    const onOpenPath = vi.fn()
    const { io } = fakeDisk('[the setup](docs/setup.md) and [up](../outside.md) and [bad](/etc/x.md)\n')
    open(io, { onOpenPath })
    await user.click(await screen.findByRole('button', { name: 'the setup' }))
    expect(onOpenPath).toHaveBeenCalledWith('docs/setup.md')
    await user.click(screen.getByRole('button', { name: 'up' }))
    expect(onOpenPath).toHaveBeenCalledTimes(1)
  })

  it('says a failed read inline with Retry, and reads again on it', async () => {
    const user = userEvent.setup()
    const { io } = fakeDisk('# Back\n')
    vi.mocked(io.read).mockRejectedValueOnce(new Error('README.md is no longer there'))
    open(io)
    expect(await screen.findByRole('alert')).toHaveTextContent('no longer there')
    await user.click(screen.getByRole('button', { name: 'Retry' }))
    expect(await screen.findByRole('heading', { name: 'Back' })).toBeInTheDocument()
  })

  it('takes a change made on disk by something else quietly when no draft is open', async () => {
    const { io, agentEdits } = fakeDisk('# Old\n')
    open(io)
    await screen.findByRole('heading', { name: 'Old' })
    agentEdits('# New\n')
    act(() => { window.dispatchEvent(new Event('focus')) })
    expect(await screen.findByRole('heading', { name: 'New' })).toBeInTheDocument()
  })
})

describe('the file pane’s modes', () => {
  const change = { patch: '@@ -3 +3 @@\n-old\n+new\n', binary: false, deleted: false }
  const modes = () => within(screen.getByRole('radiogroup', { name: 'How to show this file' })).getAllByRole('radio').map((radio) => radio.textContent)

  it('offers Preview only to markdown and Changes only to a changed file', async () => {
    const { io } = fakeDisk('const a = 1\n')
    const { unmount } = open(io, { path: 'src/a.ts', ask: undefined })
    await screen.findByLabelText('Text of src/a.ts')
    expect(screen.queryByRole('radiogroup', { name: 'How to show this file' })).toBeNull()
    unmount()
    open(io, { path: 'src/a.ts', ask: undefined, change })
    await screen.findByLabelText('Text of src/a.ts')
    expect(modes()).toEqual(['Changes', 'File'])
    expect(screen.getByRole('radio', { name: 'File' })).toBeChecked()
  })

  it('opens a file asked for from Changes as its diff, and switches to its text', async () => {
    const user = userEvent.setup()
    const { io } = fakeDisk('new\n')
    open(io, { path: 'src/a.ts', ask: { mode: 'changes', key: 1 }, change })
    expect(screen.getByRole('radio', { name: 'Changes' })).toBeChecked()
    expect(screen.getByLabelText('Diff')).toHaveTextContent('new')
    await user.click(await screen.findByRole('radio', { name: 'File' }))
    expect(await screen.findByLabelText('Text of src/a.ts')).toHaveTextContent('new')
    expect(screen.queryByLabelText('Diff')).toBeNull()
  })

  it('shows the diff when the open file is asked for again from Changes', async () => {
    const { io } = fakeDisk('new\n')
    const view = (key: number, mode: 'changes' | null) => <DocumentView term={3} machine={0} path="src/a.ts" root="/project" onOpenPath={() => undefined} io={io} change={change} ask={{ mode, key }} />
    const { rerender } = render(view(1, null))
    await screen.findByLabelText('Text of src/a.ts')
    rerender(view(2, 'changes'))
    expect(await screen.findByLabelText('Diff')).toBeInTheDocument()
  })

  it('brings back the text of a deleted file once it is no longer deleted', async () => {
    const { io } = fakeDisk('back\n')
    const view = (deleted: boolean) => <DocumentView term={3} machine={0} path="src/a.ts" root="/project" onOpenPath={() => undefined} io={io} change={deleted ? { ...change, deleted: true } : null} ask={undefined} />
    const { rerender } = render(view(true))
    expect(io.read).not.toHaveBeenCalled()
    rerender(view(false))
    expect(await screen.findByLabelText('Text of src/a.ts')).toHaveTextContent('back')
  })

  it('shows a deleted file as its last text, taken from its diff, with the diff beside it, and reads nothing', () => {
    const { io } = fakeDisk('x\n')
    open(io, { path: 'src/a.ts', ask: undefined, change: { patch: 'deleted file mode 100644\n@@ -1,2 +0,0 @@\n-first line\n-second line\n', binary: false, deleted: true } })
    expect(modes()).toEqual(['Changes', 'File'])
    expect(screen.getByText('first line')).toBeInTheDocument()
    expect(screen.getByText('second line')).toBeInTheDocument()
    expect(io.read).not.toHaveBeenCalled()
  })

  it('offers the wrap switch on a file\'s text, not on a drawn document, and says whether it is on', async () => {
    const toggle = vi.fn()
    const { io } = fakeDisk('const a = 1\n')
    open(io, { path: 'src/a.ts', ask: { mode: 'file', key: 1 }, wrap: { on: true, toggle } })
    const button = await screen.findByRole('button', { name: 'Wrap long lines' })
    expect(button).toHaveAttribute('aria-pressed', 'true')
    fireEvent.click(button)
    expect(toggle).toHaveBeenCalledTimes(1)
    cleanup()
    open(fakeDisk('# Title\n').io, { wrap: { on: false, toggle } })
    await screen.findByRole('heading', { name: 'Title' })
    expect(screen.queryByRole('button', { name: 'Wrap long lines' })).toBeNull()
  })

  it('reads no file of another machine but its markdown, and says the rest stays there', () => {
    const { io } = fakeDisk('fn main() {}\n')
    open(io, { path: 'main.rs', machine: 1, machineName: 'build', ask: undefined })
    expect(screen.getByRole('status')).toHaveTextContent('Only Markdown documents open from build')
    expect(io.read).not.toHaveBeenCalled()
  })

  it('opens a comment box on a clicked diff line, sends the comment to the agent and keeps it under the line', async () => {
    const onSend = vi.fn(() => Promise.resolve())
    const { io } = fakeDisk('new\n')
    function Pane() {
      const [sent, setSent] = useState<readonly { index: number; text: string }[]>([])
      return <DocumentView term={3} machine={0} path="src/a.ts" root="/project" onOpenPath={() => undefined} io={io} change={change} ask={{ mode: 'changes', key: 1 }} comments={{ path: 'src/a.ts', agent: 'Claude', onSend, sent, onSent: (comment) => { setSent((current) => [...current, comment]) } }} />
    }
    render(<Pane />)
    fireEvent.click(within(screen.getByLabelText('Diff')).getByText('new'))
    const send = screen.getByRole('button', { name: 'Send to Claude' })
    expect(send).toBeDisabled()
    fireEvent.change(screen.getByLabelText('Comment on line 3'), { target: { value: 'call it fresh' } })
    fireEvent.click(send)
    await waitFor(() => { expect(onSend).toHaveBeenCalledWith('About src/a.ts, line 3:\n> new\n\ncall it fresh') })
    expect(await screen.findByText(/sent to Claude/)).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'Send to Claude' })).toBeNull()
  })
})
