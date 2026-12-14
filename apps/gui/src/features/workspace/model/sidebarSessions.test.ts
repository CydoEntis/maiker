import { describe, expect, it } from 'vitest'
import { listedInSidebar } from './sidebarSessions'
import type { SessionView } from './session'

const shell = (id: string): SessionView => ({ id, status: 'idle', ended: false, conversation: { agent: null } }) as SessionView
const ids = (sessions: readonly SessionView[]) => sessions.map((session) => session.id)
const NONE = new Set<string>()

describe('the sessions the sidebar lists', () => {
  it('lists a session and keeps its own terminals under it', () => {
    const owned = new Map([['a', ['t']]])
    expect(ids(listedInSidebar([shell('a'), shell('t')], owned, null, NONE))).toEqual(['a'])
  })

  it('lists both shells when stale records make them own each other', () => {
    // A split record says P owns S; an agent-terminal record left from before a daemon restart says S owns P.
    const owned = new Map([['p', ['s']], ['s', ['p']]])
    expect(ids(listedInSidebar([shell('p'), shell('s')], owned, null, new Set(['p'])))).toEqual(['p', 's'])
  })

  it('lists a shell whose owner is not listed', () => {
    expect(ids(listedInSidebar([shell('t')], new Map([['gone', ['t']]]), null, NONE))).toEqual(['t'])
  })

  it('lists a shell whose owner is held back while a start places its pane', () => {
    const owned = new Map([['a', ['t']]])
    expect(ids(listedInSidebar([shell('a'), shell('t')], owned, new Set(['t']), NONE))).toEqual(['t'])
  })

  it('keeps a session a start did not know about off until its pane is open', () => {
    expect(ids(listedInSidebar([shell('old'), shell('new')], new Map(), new Set(['old']), NONE))).toEqual(['old'])
    expect(ids(listedInSidebar([shell('old'), shell('new')], new Map(), new Set(['old']), new Set(['new'])))).toEqual(['old', 'new'])
  })
})
