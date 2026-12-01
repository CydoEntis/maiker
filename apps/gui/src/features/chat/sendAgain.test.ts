import { describe, expect, it } from 'vitest'
import { canSendAgain } from './sendAgain'

describe('canSendAgain', () => {
  it('is for a message kept as it was sent', () => {
    expect(canSendAgain('fix the test')).toBe(true)
    expect(canSendAgain('  ')).toBe(false)
  })

  it.each(['use [redacted] as the key', 'key: [redacted private key]', 'look at [image]', '[attachment] read this'])('is not for %s', (text) => {
    expect(canSendAgain(text)).toBe(false)
  })
})
