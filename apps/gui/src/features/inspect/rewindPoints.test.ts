import { describe, expect, it } from 'vitest'
import { BEFORE_RESTORE, rewindPoints } from './rewindPoints'

describe('where a checkout can be rewound to', () => {
  it('lists each turn’s start and each rewind’s undo, newest first, and leaves turn ends out', () => {
    const points = rewindPoints([
      { commit: 'a', at: 100, why: "before claude's turn" },
      { commit: 'b', at: 130, why: "after claude's turn" },
      { commit: 'c', at: 200, why: BEFORE_RESTORE },
      { commit: 'd', at: 150, why: "before codex's turn" },
    ])
    expect(points).toEqual([
      { commit: 'c', at: 200, label: 'Undo the rewind made then', undo: true },
      { commit: 'd', at: 150, label: "Before codex's turn", undo: false },
      { commit: 'a', at: 100, label: "Before claude's turn", undo: false },
    ])
  })

  it('is empty with nothing kept', () => {
    expect(rewindPoints([])).toEqual([])
  })
})
