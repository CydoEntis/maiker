import { act, renderHook } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { readMarkdownFile } from '@/api/markdownFile'
import { showOutsideDocument } from '@/features/documents/outsideDocument'
import { repoLocate } from '@/features/inspect/api'
import { toast } from '@/lib/toast'
import type { SessionView } from './model/session'
import { activeArrangement, openArrangement, openDocumentBeside, type Layout } from './model/layout'
import { useDocuments } from './useDocuments'

vi.mock('@/lib/toast', () => ({ toast: { failed: vi.fn(), info: vi.fn(), error: vi.fn() } }))
vi.mock('@/features/inspect/api', () => ({ repoTree: vi.fn(), repoLocate: vi.fn() }))
vi.mock('@/api/markdownFile', () => ({ readMarkdownFile: vi.fn() }))
vi.mock('@/features/documents/outsideDocument', () => ({ showOutsideDocument: vi.fn() }))

const ids = () => { let next = 0; return (prefix: string) => `${prefix}${String(next++)}` }
const forgotten: (() => void)[] = []
afterEach(() => { for (const forget of forgotten.splice(0)) forget() })

function setup() {
  const makeId = ids()
  const opened = openArrangement({ arrangements: [], activeId: null }, 'chat', makeId)
  const layout = openDocumentBeside(opened, 'chat', 'README.md', makeId) ?? opened
  let current: Layout = layout
  const setLayout = vi.fn((change: Layout | ((was: Layout) => Layout)) => { current = typeof change === 'function' ? change(current) : change })
  const hook = renderHook(() => useDocuments({ layout, setLayout, showSessionById: vi.fn() }))
  const doc = activeArrangement(layout)?.panes.find((pane) => pane.doc)
  return { ...hook, setLayout, layout, doc, now: () => current }
}

describe('opening another document', () => {

  it('opens at once, and takes no layout change for a session that has no pane', () => {
    const { result, setLayout } = setup()
    act(() => { result.current.openDocument('build/chat', 'docs/other.md') })
    act(() => { result.current.openDocument('chat', 'docs/other.md') })
    expect(setLayout).toHaveBeenCalledTimes(1)
  })
})

describe('a file name clicked in a terminal', () => {
  const session = { id: 'chat', pane: 3, machine: 0, machineName: null, cwd: '/home/me/project' } as SessionView
  const click = async (path: string, line?: number) => {
    const set = setup()
    await act(async () => { set.result.current.openPath(session, path, line); await new Promise((done) => setTimeout(done)) })
    return set
  }
  const openedDoc = (layout: Layout) => activeArrangement(layout)?.panes.find((pane) => pane.doc)?.doc

  beforeEach(() => { vi.resetAllMocks() })

  it('opens a Markdown file of the project in the file pane, as a preview', async () => {
    vi.mocked(repoLocate).mockResolvedValue('docs/plan.md')
    const { now } = await click('docs/plan.md')
    expect(openedDoc(now())).toMatchObject({ path: 'docs/plan.md', ask: { mode: 'preview' } })
    expect(readMarkdownFile).not.toHaveBeenCalled()
  })

  it('opens a Markdown file outside the project over the window', async () => {
    vi.mocked(repoLocate).mockRejectedValue(new Error('That file is outside this repository'))
    vi.mocked(readMarkdownFile).mockResolvedValue({ path: '/home/me/.claude/plans/a.md', text: '' })
    const { setLayout } = await click('~/.claude/plans/a.md')
    expect(readMarkdownFile).toHaveBeenCalledWith('~/.claude/plans/a.md')
    expect(showOutsideDocument).toHaveBeenCalledWith('/home/me/.claude/plans/a.md', undefined)
    expect(setLayout).not.toHaveBeenCalled()
  })

  it('asks the host for a relative name under the folder the terminal is in', async () => {
    vi.mocked(repoLocate).mockRejectedValue(new Error('outside'))
    vi.mocked(readMarkdownFile).mockResolvedValue({ path: '/home/me/notes.md', text: '' })
    await click('../notes.md', 4)
    expect(readMarkdownFile).toHaveBeenCalledWith('/home/me/project/../notes.md')
    expect(showOutsideDocument).toHaveBeenCalledWith('/home/me/notes.md', 4)
  })

  it('reads no other kind of file outside the project, and nothing on a network path', async () => {
    vi.mocked(repoLocate).mockRejectedValue(new Error('outside'))
    await click('/etc/hosts.conf')
    await click('\\\\server\\share\\a.md')
    expect(readMarkdownFile).not.toHaveBeenCalled()
    expect(toast.failed).toHaveBeenCalledTimes(1)
    expect(repoLocate).toHaveBeenCalledTimes(1)
  })
})
