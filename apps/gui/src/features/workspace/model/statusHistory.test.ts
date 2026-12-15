import { describe, expect, it } from 'vitest'
import { statusHistory } from './statusHistory'

describe('a session’s status history', () => {
  it('lists every change newest first, with what set it', () => {
    const lines = statusHistory([
      { at: 100, kind: 'Working', detail: 'hook: UserPromptSubmit' },
      { at: 130, kind: 'NeedsYou', detail: 'hook: PermissionRequest' },
      { at: 200, kind: 'Done', detail: 'hook: Stop' },
    ], [])
    expect(lines.map((line) => [line.label, line.detail, line.tone])).toEqual([
      ['Finished the turn', 'hook: Stop', 'done'],
      ['Stopped for you', 'hook: PermissionRequest', 'needs'],
      ['Started working', 'hook: UserPromptSubmit', 'plain'],
    ])
  })

  it('shows a refused report as ignored in its place in time, after a change of the same second', () => {
    const lines = statusHistory(
      [{ at: 100, kind: 'Working', detail: 'hook: UserPromptSubmit' }, { at: 200, kind: 'Done', detail: 'hook: Stop' }],
      [{ at: 150, why: 'hook: Stop from an agent this one started' }, { at: 200, why: 'a status report without the pane’s secret' }],
    )
    expect(lines.map((line) => [line.at, line.label])).toEqual([[200, 'Ignored'], [200, 'Finished the turn'], [150, 'Ignored'], [100, 'Started working']])
    expect(lines[0]).toMatchObject({ detail: 'a status report without the pane’s secret', tone: 'ignored' })
  })

  it('says a failed command’s exit and a value this version does not know as not known', () => {
    const lines = statusHistory([{ at: 1, kind: 'CommandFinished', detail: '2' }, { at: 2, kind: 'Unknown', detail: '' }], [])
    expect(lines.map((line) => [line.label, line.tone])).toEqual([['Something this version does not know', 'plain'], ['Command finished (exit 2)', 'err']])
  })

  it('is empty when nothing has happened', () => {
    expect(statusHistory([], [])).toEqual([])
  })
})
