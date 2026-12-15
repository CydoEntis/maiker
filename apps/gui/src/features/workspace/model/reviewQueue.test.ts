import { beforeEach, describe, expect, it } from 'vitest'
import { reviewQueue } from './reviewQueue'
import { fanOutBranches, membersOf, othersOf, readFanOuts, writeFanOuts, type FanOut } from './fanOut'

type Kind = 'Working' | 'Done' | 'Idle'
const at = (seconds: number, kind: Kind, files: number | null = null) => ({ at: seconds, kind, detail: '', files })

function session(id: string, status: 'done' | 'idle' | 'working', since: number, extra: Record<string, unknown> = {}) {
  return {
    id, status, statusSince: since, timeline: [at(since / 1000 - 30, 'Working'), at(since / 1000, 'Done', 2)],
    worktree: true, checkout: `/wt/${id}`, machineName: null, archived: false, ended: false, conversation: { agent: 'claude' }, ...extra,
  }
}

describe('the review queue', () => {
  it('lists every agent that finished a turn not yet looked at, on every machine, the newest last', () => {
    const queue = reviewQueue([
      session('late', 'done', 300_000),
      session('early', 'done', 100_000, { machineName: 'devbox' }),
      session('seen', 'idle', 200_000),
      session('busy', 'working', 250_000),
      session('shell', 'done', 150_000, { conversation: { agent: '' } }),
      session('gone', 'done', 160_000, { ended: true }),
    ])
    expect(queue.map((item) => item.id)).toEqual(['early', 'late'])
    expect(queue[1]).toMatchObject({ files: 2, turn: { startedAtMs: 270_000, endedAtMs: 300_000 }, mergeable: true })
    expect(queue[0]?.mergeable).toBe(false)
  })
})

describe('a fan-out', () => {
  beforeEach(() => { localStorage.clear() })

  it('names a branch per agent from the prompt, and steps past names already taken', () => {
    expect(fanOutBranches('Add a dark mode, please!', 2)).toEqual(['fan/add-a-dark-mode-1', 'fan/add-a-dark-mode-2'])
    expect(fanOutBranches('…', 2)).toEqual(['fan/try-1', 'fan/try-2'])
    expect(fanOutBranches('fix it', 2, ['fan/fix-it-2'])).toEqual(['fan/fix-it-2-1', 'fan/fix-it-2-2'])
  })

  it('keeps one and gives the others to remove, and is there after a restart', () => {
    const fan: FanOut = { id: 'f1', prompt: 'fix it', folder: '/code/app', branches: ['fan/fix-it-1', 'fan/fix-it-2', 'fan/fix-it-3'], at: 1 }
    const sessions = fan.branches.map((branch, i) => ({ id: `s${String(i)}`, branch, worktree: true, checkout: `/wt/${String(i)}`, machineName: null, ended: false }))
    const unrelated = { id: 'x', branch: 'fan/fix-it-1', worktree: false, checkout: null, machineName: null, ended: false }
    expect(membersOf(fan, [unrelated, ...sessions]).map((member) => member.id)).toEqual(['s0', 's1', 's2'])
    expect(othersOf(fan, 's1', sessions)).toEqual({ folders: ['/wt/0', '/wt/2'], sessions: ['s0', 's2'] })
    writeFanOuts([fan])
    expect(readFanOuts()).toEqual([fan])
    localStorage.setItem('maiker.gui.fan-outs.v1', '[{"id":1}]')
    expect(readFanOuts()).toEqual([])
  })
})
