import { describe, expect, it } from 'vitest'
import type { ImportableChat } from '@/api/daemon'
import { bringable, byWhen, importKey, importStart, maybeOpenElsewhere, OPEN_ELSEWHERE_SECONDS, RECENT_SECONDS, tickedAtFirst } from './importSessions'

const NOW = 2_000_000_000

function chat(agent: 'claude' | 'codex', id: string, folder: string, age: number): ImportableChat {
  return { agent, folder, saved: { id, first_message: `Task ${id}`, last_active: NOW - age } }
}

describe('bringing in sessions', () => {
  it('starts each as its agent resumed in its folder, under its own name and last use, so the sidebar says which it is and how old', () => {
    const named: ImportableChat = { agent: 'claude', folder: '/code/app', saved: { id: 'a', first_message: 'Fix it', title: 'Login bug', last_active: NOW - 90 } }
    const plain: ImportableChat = { agent: 'codex', folder: '/code/api', saved: { id: 'b', first_message: 'Add it', last_active: NOW - 5 } }
    expect(importStart(named)).toMatchObject({ folder: '/code/app', agent: 'claude', resume: 'a', name: 'Login bug', lastActive: NOW - 90 })
    expect(importStart(plain)).toMatchObject({ resume: 'b', name: 'Add it', lastActive: NOW - 5 })
  })

  it('ticks what runs elsewhere now, and parts the rest into the last day and older', () => {
    const running: ImportableChat = { ...chat('claude', 'r', '/code/app', 30), running: { pid: 42, started: 7, host: 'herdr' } }
    const recent = chat('claude', 'a', '/code/app', 3_600)
    const old = chat('codex', 'b', '/code/app', RECENT_SECONDS + 1)
    const live = chat('claude', 'c', '/code/api', OPEN_ELSEWHERE_SECONDS - 1)
    expect([...tickedAtFirst([recent, running, old, live])]).toEqual([importKey(running)])
    expect(byWhen([recent, running, old, live], NOW)).toEqual({ running: [running], recent: [recent, live], older: [old] })
    // One the service saw running is not guessed at; one written a moment ago that it did not see may be open elsewhere.
    expect(maybeOpenElsewhere(live, NOW)).toBe(true)
    expect(maybeOpenElsewhere({ ...live, running: running.running }, NOW)).toBe(false)
    expect(maybeOpenElsewhere(recent, NOW)).toBe(false)
  })

  it('keys a session by its agent too, as two agents can use the same id', () => {
    expect(importKey(chat('claude', 'x', '/a', 0))).not.toBe(importKey(chat('codex', 'x', '/a', 0)))
  })


  it('leaves out an agent this app cannot resume and an id that cannot go on a command line', () => {
    const fine = chat('claude', 'abc-1', '/code/app', 10)
    const other: ImportableChat = { agent: 'gemini', folder: '/code/app', saved: { id: 'g', first_message: 'Hi', last_active: NOW } }
    const unsafe = chat('codex', 'x; rm -rf ~', '/code/app', 10)
    expect(bringable([fine, other, unsafe])).toEqual([fine])
    expect(importStart(other)).toBeNull()
  })
})
