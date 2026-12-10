import { act, renderHook } from '@testing-library/react'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { activeArrangement, openArrangement, openDocumentBeside, type Layout } from './model/layout'
import { useDocuments } from './useDocuments'

vi.mock('@/lib/toast', () => ({ toast: { failed: vi.fn(), info: vi.fn(), error: vi.fn() } }))
vi.mock('@/features/inspect/api', () => ({ repoTree: vi.fn(), repoLocate: vi.fn() }))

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
