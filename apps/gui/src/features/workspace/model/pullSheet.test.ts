import { describe, expect, it } from 'vitest'
import { pullDismissed, type OpenPull } from './pullSheet'

const PULL: OpenPull = { sessionId: 'a', machine: 0, folder: '/code/app', number: 12, url: 'https://github.com/o/r/pull/12', max: false, over: 'pane\nold.ts\n1' }

describe('an open pull request', () => {
  it('stays while its panel is open and nothing was opened over it', () => {
    expect(pullDismissed(PULL, { sessionId: 'a', panelOpen: true, under: PULL.over })).toBe(false)
    // The file that was under it was closed.
    expect(pullDismissed(PULL, { sessionId: 'a', panelOpen: true, under: '' })).toBe(false)
  })

  it('goes when the panel is closed, or a file is opened after it', () => {
    expect(pullDismissed(PULL, { sessionId: 'a', panelOpen: false, under: PULL.over })).toBe(true)
    expect(pullDismissed(PULL, { sessionId: 'a', panelOpen: true, under: 'pane\nnew.ts\n2' })).toBe(true)
  })

  it('waits while another session is in front', () => {
    expect(pullDismissed(PULL, { sessionId: 'b', panelOpen: false, under: 'pane\nnew.ts\n2' })).toBe(false)
  })
})
