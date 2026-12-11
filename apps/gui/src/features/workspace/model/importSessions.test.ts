import { describe, expect, it } from 'vitest'
import type { ImportableChat } from '@/api/daemon'
import { bringable, groupByFolder, importKey, importStart, maybeOpenElsewhere, OPEN_ELSEWHERE_SECONDS, RECENT_SECONDS, tickedAtFirst } from './importSessions'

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

  it('ticks the recent sessions, but not old ones or one that may still be open in another tool', () => {
    const recent = chat('claude', 'a', '/code/app', 3_600)
    const old = chat('codex', 'b', '/code/app', RECENT_SECONDS + 1)
    const live = chat('claude', 'c', '/code/api', OPEN_ELSEWHERE_SECONDS - 1)
    expect([...tickedAtFirst([recent, old, live], NOW)]).toEqual([importKey(recent)])
    expect(maybeOpenElsewhere(live, NOW)).toBe(true)
    expect(maybeOpenElsewhere(recent, NOW)).toBe(false)
  })

  it('keys a session by its agent too, as two agents can use the same id', () => {
    expect(importKey(chat('claude', 'x', '/a', 0))).not.toBe(importKey(chat('codex', 'x', '/a', 0)))
  })

  it('groups by project in the order the newest session of each came, keeping each one newest first', () => {
    const groups = groupByFolder([chat('claude', 'a', '/code/api', 1), chat('claude', 'b', '/code/app', 2), chat('codex', 'c', '/code/api', 3)])
    expect(groups.map((group) => [group.name, group.sessions.map((each) => each.saved.id)])).toEqual([['api', ['a', 'c']], ['app', ['b']]])
  })

  it('leaves out an agent this app cannot resume and an id that cannot go on a command line', () => {
    const fine = chat('claude', 'abc-1', '/code/app', 10)
    const other: ImportableChat = { agent: 'gemini', folder: '/code/app', saved: { id: 'g', first_message: 'Hi', last_active: NOW } }
    const unsafe = chat('codex', 'x; rm -rf ~', '/code/app', 10)
    expect(bringable([fine, other, unsafe])).toEqual([fine])
    expect(importStart(other)).toBeNull()
  })
})
