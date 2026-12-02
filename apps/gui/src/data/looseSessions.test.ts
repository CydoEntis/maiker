import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { readLooseSessions, writeLooseSessions } from './looseSessions'

describe('the sessions kept under No project', () => {
  beforeEach(() => {
    localStorage.clear()
    vi.spyOn(console, 'warn').mockImplementation(() => undefined)
  })

  afterEach(() => { vi.restoreAllMocks() })

  it('are read back as they were kept', () => {
    writeLooseSessions(new Set(['t1', 'm4:t2']))
    expect(readLooseSessions()).toEqual(new Set(['t1', 'm4:t2']))
  })

  it('are none when nothing is kept, or what is kept cannot be read', () => {
    expect(readLooseSessions().size).toBe(0)
    localStorage.setItem('maiker.gui.loose-sessions.v1', '{"t1": true}')
    expect(readLooseSessions().size).toBe(0)
    localStorage.setItem('maiker.gui.loose-sessions.v1', 'not json')
    expect(readLooseSessions().size).toBe(0)
  })
})
