import { describe, expect, it } from 'vitest'
import { openFileOf, panelPlacement, sheetInPanel, sheetOf } from './filePane'
import { activeArrangement, openArrangement, openDocumentBeside, toggleMaximize, type Layout } from './layout'

const ids = () => { let next = 0; return (prefix: string) => `${prefix}${String(next++)}` }

function withFile(): Layout {
  const makeId = ids()
  const opened = openArrangement({ arrangements: [], activeId: null }, 'chat', makeId)
  return openDocumentBeside(opened, 'chat', 'src/a.ts', makeId, { mode: 'changes', key: 1 }) ?? opened
}

describe('the file pane and the side panel', () => {
  it('docks the panel beside the panes, a file pane too, and floats it only in a narrow window', () => {
    expect(panelPlacement(false)).toBe('floating')
    expect(panelPlacement(true)).toBe('floating')
    expect(panelPlacement(false, true)).toBe('docked')
    expect(panelPlacement(true, true)).toBe('floating')
  })

  it('names the file a session’s file pane shows, with what it was asked to open as', () => {
    const shown = activeArrangement(withFile())
    expect(openFileOf(shown, 'chat')).toBe('src/a.ts')
    expect(shown?.panes.find((pane) => pane.doc)?.doc?.ask?.mode).toBe('changes')
    expect(openFileOf(shown, 'other')).toBeNull()
    expect(openFileOf(undefined, 'chat')).toBeNull()
  })

  it('counts no file as open while the session’s own pane is maximised over it', () => {
    const layout = withFile()
    const session = activeArrangement(layout)?.panes.find((pane) => !pane.doc)
    const maximised = toggleMaximize(layout, session?.id ?? '')
    expect(openFileOf(activeArrangement(maximised), 'chat')).toBeNull()
  })
})

describe('a file as a sheet', () => {
  const term = { id: 'p1', sessionId: 's1', col: 0 }
  const file = { id: 'p2', sessionId: 's1', col: 1, doc: { path: 'README.md' } }
  const tab = (max: string | null) => ({ id: 'a', panes: [term, file], focus: 'p2', max }) as unknown as Parameters<typeof sheetOf>[0]

  it('takes the file out of the columns, so the terminals keep their size', () => {
    const { sheet, sheetMax, terminals } = sheetOf(tab(null))
    expect(sheet?.id).toBe('p2')
    expect(sheetMax).toBe(false)
    expect(terminals.panes.map((pane) => pane.id)).toEqual(['p1'])
  })

  it('is the maximised one when the file was maximised, and keeps a maximised terminal', () => {
    expect(sheetOf(tab('p2'))).toMatchObject({ sheetMax: true, terminals: { max: null } })
    expect(sheetOf(tab('p1'))).toMatchObject({ sheetMax: false, terminals: { max: 'p1' } })
  })
})

describe('a file’s sheet and the side panel', () => {
  const showing = { open: true, focusMode: false, session: true, refused: false, narrow: false, pinned: false }

  it('is part of the panel while the panel shows and floats', () => {
    expect(sheetInPanel(showing)).toBe(true)
    expect(sheetInPanel({ ...showing, narrow: true, pinned: true })).toBe(true)
  })

  it('floats over the terminals on its own while the panel is pinned, away, refused or hidden by focus mode', () => {
    expect(sheetInPanel({ ...showing, pinned: true })).toBe(false)
    expect(sheetInPanel({ ...showing, open: false })).toBe(false)
    expect(sheetInPanel({ ...showing, refused: true })).toBe(false)
    expect(sheetInPanel({ ...showing, focusMode: true })).toBe(false)
    expect(sheetInPanel({ ...showing, session: false })).toBe(false)
  })
})
