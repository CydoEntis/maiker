import { describe, expect, it } from 'vitest'
import { excerptOf, parseQuoteMessage, type MessageSegment } from '@/features/agents/quoteMessage'

const quote = (who: string, text: string): MessageSegment => ({ kind: 'quote', who, text })
const words = (text: string): MessageSegment => ({ kind: 'words', text })

describe('parseQuoteMessage', () => {

  it('returns null for text with no quote', () => {
    expect(parseQuoteMessage('just words')).toBeNull()
    expect(parseQuoteMessage('> a plain markdown quote\n> from someone')).toBeNull()
  })

  it('does not take a header with nothing under it, or one inside a line', () => {
    expect(parseQuoteMessage('> Quote from Claude:')).toBeNull()
    expect(parseQuoteMessage('> Quote from Claude:\n\nlater')).toBeNull()
    expect(parseQuoteMessage('so I wrote > Quote from Claude:\n> x')).toBeNull()
    expect(parseQuoteMessage('hello\n> Quote from Claude:\n> x')).toBeNull()
  })

  it('does not take a name with a colon, or a very long one', () => {
    expect(parseQuoteMessage('> Quote from A:B:\n> x')).toBeNull()
    expect(parseQuoteMessage(`> Quote from ${'n'.repeat(41)}:\n> x`)).toBeNull()
  })

  it('reads a message from history with CRLF line ends', () => {
    expect(parseQuoteMessage('> Quote from Claude:\r\n> Which?\r\n\r\nthis one')).toEqual([quote('Claude', 'Which?'), words('this one')])
  })

  it('reads quotes with no words after them', () => {
    expect(parseQuoteMessage('> Quote from Claude:\n> Which?')).toEqual([quote('Claude', 'Which?')])
  })
})

describe('helpers', () => {

  it('cuts an excerpt to one line', () => {
    expect(excerptOf('one\n  two   three', 80)).toBe('one two three')
    expect(excerptOf('abcdefghij', 5)).toBe('abcd…')
  })
})
