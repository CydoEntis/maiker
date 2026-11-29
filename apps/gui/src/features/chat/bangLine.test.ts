import { describe, expect, it } from 'vitest'
import { isBangLine } from './slashCommands'

describe('a shell line starting with !', () => {
  it('is a bang line when it is one line with a command after the !', () => {
    expect(isBangLine('!ls')).toBe(true)
    expect(isBangLine('! gh auth refresh -h github.com -s delete_repo')).toBe(true)
    expect(isBangLine('!')).toBe(false)
    expect(isBangLine('! ')).toBe(false)
    expect(isBangLine('!ls\nmore')).toBe(false)
    expect(isBangLine('hello !ls')).toBe(false)
  })
})
