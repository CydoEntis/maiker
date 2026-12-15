import { describe, expect, it } from 'vitest'
import { awayFor, didWords, summarizeAway, type AwayRow } from './away'

type Kind = 'Working' | 'Done' | 'NeedsYou' | 'Idle' | 'CommandFinished'
const event = (at: number, kind: Kind, files: number | null = null) => ({ at, kind, detail: '', files })

function session(id: string, status: 'done' | 'needs' | 'idle', timeline: ReturnType<typeof event>[], cost: number | null, agent = 'claude') {
  return { id, status, asking: '', statusWhy: '', timeline, usage: { context: null, cost, tokens: null }, conversation: { agent } }
}

const first = (rows: AwayRow[], at: number): AwayRow => {
  const row = rows[at]
  if (row === undefined) throw new Error(`no row ${String(at)}`)
  return row
}

describe('while you were away', () => {
  it('says what each agent did since you left, with those that need you first', () => {
    const left = { at: 1_000, costs: new Map([['busy', 1.0], ['asking', 2.0]]) }
    const busy = session('busy', 'done', [event(900, 'Done', 9), event(1_100, 'Working'), event(1_200, 'Done', 2), event(1_300, 'Working'), event(1_400, 'Done', 3)], 1.42)
    const asking = { ...session('asking', 'needs', [event(1_050, 'NeedsYou')], 2.001), asking: 'Allow Bash: cargo test?' }
    const quiet = session('quiet', 'idle', [event(500, 'Done', 1)], 9)
    const shell = session('shell', 'idle', [event(1_500, 'CommandFinished')], null, '')
    const rows = summarizeAway(left, [busy, asking, quiet, shell])
    expect(rows.map((row) => row.id)).toEqual(['asking', 'busy'])
    expect(first(rows, 0)).toMatchObject({ needs: 'Allow Bash: cargo test?', cost: null })
    expect(first(rows, 1)).toMatchObject({ turns: 2, files: 5 })
    expect(didWords(first(rows, 1))).toBe('2 turns finished · 5 files changed · $0.42')
    expect(didWords(first(rows, 0))).toBe('no turn finished')
  })

  it('leaves out a count or a cost it does not know instead of saying none', () => {
    const rows = summarizeAway({ at: 0, costs: new Map() }, [session('a', 'done', [event(10, 'Done')], 5)])
    expect(first(rows, 0)).toMatchObject({ files: null, cost: null })
    expect(didWords(first(rows, 0))).toBe('1 turn finished')
  })

  it('says how long you were away', () => {
    expect(awayFor(42 * 60 + 5)).toBe('42m')
    expect(awayFor(3 * 3_600 + 5 * 60)).toBe('3h 5m')
  })
})
