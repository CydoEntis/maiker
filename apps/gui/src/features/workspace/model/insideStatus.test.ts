import { describe, expect, it } from 'vitest'
import { withInsideStatus } from './insideStatus'
import type { SessionView } from './session'

const pane = (status: SessionView['status'], agent: string | null = 'claude'): SessionView => ({ status, ended: false, conversation: { agent } }) as SessionView

describe('a session with agents in its splits', () => {
  it('says one of them needs you, over anything else', () => {
    expect(withInsideStatus(pane('working'), [pane('working'), pane('needs')]).status).toBe('needs')
  })

  it('says one is working when it is itself idle', () => {
    expect(withInsideStatus(pane('idle', null), [pane('working')]).status).toBe('working')
  })

  it('keeps its own status when nothing inside is more urgent, and ignores plain shells', () => {
    const own = pane('needs')
    expect(withInsideStatus(own, [pane('working')])).toBe(own)
    const quiet = pane('idle')
    expect(withInsideStatus(quiet, [pane('working', null)])).toBe(quiet)
  })
})
