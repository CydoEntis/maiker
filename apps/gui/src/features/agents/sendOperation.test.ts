import { describe, expect, it } from 'vitest'
import { terminalSendOperation } from '@/features/agents/sendOperation'

describe('terminalSendOperation', () => {
  it('is nonzero and survives JSON as an exact integer, even from the largest random words', () => {
    const words = [[0xffffffff, 0xffffffff], [0, 1], [1, 0]]
    const values = words.map((pair) => terminalSendOperation(() => pair))
    for (const value of values) {
      expect(Number.isSafeInteger(value)).toBe(true)
      expect(value).toBeGreaterThan(0)
      expect(JSON.parse(JSON.stringify(value))).toBe(value)
    }
    expect(values[0]).toBe(Number.MAX_SAFE_INTEGER)
    expect(values[1]).toBe(1)
    expect(values[2]).toBe(0x100000000)
  })

  it('draws again rather than send zero', () => {
    const draws = [[0, 0], [0, 7]]
    expect(terminalSendOperation(() => draws.shift() ?? [0, 0])).toBe(7)
  })

  it('differs from send to send', () => {
    expect(terminalSendOperation()).not.toBe(terminalSendOperation())
  })
})
