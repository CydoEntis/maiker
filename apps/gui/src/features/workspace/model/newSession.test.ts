import { describe, expect, it, vi } from 'vitest'
import { nameFromMessage } from './newSession'

vi.mock('@/api/daemon', () => ({ terminalOf: (id: string) => Number(id.slice(1)) }))

describe('a session named from its first message', () => {
  it('takes the first three words and drops a closing mark', () => {
    expect(nameFromMessage('  Add draft routes, with tests.')).toBe('Add draft routes')
    expect(nameFromMessage('Fix it.')).toBe('Fix it')
  })
})
