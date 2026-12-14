import { describe, expect, it } from 'vitest'
import { saysNotConnected, saysPaneGone } from './serviceLine'

describe('what a failed ask of the service says', () => {
  it('knows the window has no line to the service', () => {
    expect(saysNotConnected('not connected to the daemon')).toBe(true)
    expect(saysNotConnected('That terminal is not running')).toBe(false)
  })

  it('knows the pane it asked for is gone, in any case, and nothing else', () => {
    expect(saysPaneGone('That terminal is not running')).toBe(true)
    expect(saysPaneGone('request refused: that terminal is not running.')).toBe(true)
    expect(saysPaneGone('not connected to the daemon')).toBe(false)
    expect(saysPaneGone('')).toBe(false)
  })
})
