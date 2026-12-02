import { describe, expect, it } from 'vitest'
import { looseSessionIds } from './looseSessions'
import type { MachineProjects } from './openedProjects'
import type { SessionView } from './session'

/** Only the id is read here. */
const session = (id: string) => ({ id }) as SessionView

const MACHINES: readonly MachineProjects[] = [
  { machineName: null, projects: [{ project: { machineName: null, folder: '/code/shop' }, sessions: [session('t1')] }, { project: { machineName: null, folder: '/home/me' }, sessions: [session('t2')], loose: true }] },
  { machineName: 'box', projects: [{ project: { machineName: 'box', folder: '/home/dev' }, sessions: [session('m1:t3')], loose: true }] },
]

describe('the sessions kept under No project', () => {
  it('are the loose groups\' sessions on every machine, with those kept before that are still listed', () => {
    const listed = [session('t1'), session('t2'), session('m1:t3'), session('t4')]
    expect([...looseSessionIds(MACHINES, listed, new Set(['t4', 't9']))].sort()).toEqual(['m1:t3', 't2', 't4'])
  })

  it('give back the same set when nothing changed, so a caller stores it only when it did', () => {
    const kept = new Set(['t2', 'm1:t3'])
    expect(looseSessionIds(MACHINES, [session('t2'), session('m1:t3')], kept)).toBe(kept)
  })

  it('let none go before the list was read', () => {
    expect([...looseSessionIds([], null, new Set(['t9']))]).toEqual(['t9'])
  })
})
