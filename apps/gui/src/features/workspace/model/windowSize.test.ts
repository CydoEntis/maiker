import { describe, expect, it } from 'vitest'
import { dockedSidebarWidth, SLIM_SIDEBAR_PX } from './windowSize'

const SAVED = 320

describe('docked sidebar width', () => {
  it('starts slim in a small window and keeps a dragged width', () => {
    expect(dockedSidebarWidth(SAVED, true, false)).toBe(SLIM_SIDEBAR_PX)
    expect(dockedSidebarWidth(SAVED, true, true)).toBe(SAVED)
    expect(dockedSidebarWidth(SAVED, false, false)).toBe(SAVED)
  })
})
