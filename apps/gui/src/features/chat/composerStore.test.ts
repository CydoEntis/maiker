import { beforeEach, describe, expect, it, vi } from 'vitest'
import { conversationKey } from '@/api/conversationKey'
import { readComposerDrafts } from '@/data/composerDrafts'
import { followComposer, forgetComposers, peekComposer, updateComposer } from './composerStore'

beforeEach(() => { forgetComposers() })

describe('what a message box holds when its session\'s chat gets a new number', () => {
  it('goes with the session to the new chat', () => {
    followComposer('pane-1', 7)
    updateComposer(7, (state) => ({ ...state, draft: 'half a message' }))

    followComposer('pane-1', 9)

    expect(peekComposer(9).draft).toBe('half a message')
    expect(peekComposer(7).draft).toBe('')
  })

  it('stays where it is while the number is the same, and for another session', () => {
    followComposer('pane-1', 7)
    updateComposer(7, (state) => ({ ...state, draft: 'mine' }))

    followComposer('pane-1', 7)
    followComposer('pane-2', 9)

    expect(peekComposer(7).draft).toBe('mine')
    expect(peekComposer(9).draft).toBe('')
  })

  it('does not replace text already written in the new chat', () => {
    followComposer('pane-1', 7)
    updateComposer(7, (state) => ({ ...state, draft: 'old' }))
    updateComposer(9, (state) => ({ ...state, draft: 'new' }))

    followComposer('pane-1', 9)

    expect(peekComposer(9).draft).toBe('new')
  })
})

describe('the note a restore leaves for the next message', () => {
  it('stays with the box while it holds the message, and goes when the box is emptied', () => {
    updateComposer(7, (state) => ({ ...state, draft: 'Fix it', note: 'restored' }))
    updateComposer(7, (state) => ({ ...state, draft: 'Fix it again' }))
    expect(peekComposer(7).note).toBe('restored')

    updateComposer(7, (state) => ({ ...state, draft: '' }))
    expect(peekComposer(7).note).toBeNull()
  })

  it('is kept on its own when it is set in an empty box', () => {
    updateComposer(7, (state) => ({ ...state, note: 'restored' }))
    expect(peekComposer(7).note).toBe('restored')
  })
})

describe("another machine's unsent text", () => {
  it('is kept by its session, not by the number its machine has in this run', () => {
    vi.useFakeTimers()
    try {
      const key = conversationKey(1, 12) ?? 0
      followComposer('build/c12', key)
      updateComposer(key, (state) => ({ ...state, draft: 'there' }))
      vi.runAllTimers()
      expect([...readComposerDrafts(Date.now()).keys()]).toEqual(['build/c12'])
    } finally {
      vi.useRealTimers()
      localStorage.clear()
    }
  })
})
