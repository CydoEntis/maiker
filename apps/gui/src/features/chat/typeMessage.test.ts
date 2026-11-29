import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { PASTE_END, PASTE_START, PASTE_SUBMIT_GAP_MS, typeMessage } from './typeMessage'

describe("a message typed into an agent's terminal", () => {
  beforeEach(() => { vi.useFakeTimers() })
  afterEach(() => { vi.useRealTimers() })

  async function typed(agent: string, message: string): Promise<string[]> {
    const writes: string[] = []
    const done = typeMessage((text) => { writes.push(text); return Promise.resolve() }, agent, message)
    await vi.runAllTimersAsync()
    await done
    return writes
  }

  it('is one paste, so several lines are one message, with its Enter on its own', async () => {
    expect(await typed('codex', 'one\ntwo')).toEqual([`${PASTE_START}one\ntwo${PASTE_END}`, '\r'])
  })

  it('gets its Enter only after a pause, as a busy agent reads one sent with the paste as part of it', async () => {
    const writes: string[] = []
    void typeMessage((text) => { writes.push(text); return Promise.resolve() }, 'claude', 'hello')
    await vi.advanceTimersByTimeAsync(PASTE_SUBMIT_GAP_MS - 1)
    expect(writes).toEqual([`${PASTE_START}hello${PASTE_END}`])
    await vi.advanceTimersByTimeAsync(1)
    expect(writes).toEqual([`${PASTE_START}hello${PASTE_END}`, '\r'])
  })

  it.each(['claude', 'codex', 'gemini'])("is typed, not pasted, when it is %s's own command, and Enter a moment later", async (agent) => {
    expect(await typed(agent, '/compact')).toEqual(['/compact', '\r'])
  })

  it('is a command and its Enter together for an agent whose commands are not known', async () => {
    expect(await typed('opencode', '/compact')).toEqual(['/compact\r'])
  })

  it('stays an ordinary message when it starts with !', async () => {
    expect(await typed('claude', '!ls')).toEqual([`${PASTE_START}!ls${PASTE_END}`, '\r'])
  })
})
