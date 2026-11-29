import { describe, expect, it } from 'vitest'
import { shownAs } from './chatView'

const LINK = { conversation: 7, generation: 2 }
const CHAT = { execution: 'Structured', agent: 'claude', chat: LINK } as const

describe('how a session is shown', () => {
  it('is a chat when the daemon runs its conversation, on any machine', () => {
    expect(shownAs({ conversation: CHAT })).toEqual({ view: 'chat', agent: 'claude', link: LINK })
    const remote = { conversation: 2 * 2 ** 32 + 7, generation: 2, machine: 'build' }
    expect(shownAs({ conversation: { ...CHAT, chat: remote } })).toEqual({ view: 'chat', agent: 'claude', link: remote })
  })

  it('is a chat over ACP whatever the agent is', () => {
    expect(shownAs({ conversation: { ...CHAT, agent: 'opencode', chat: { ...LINK, acp: true } } })).toMatchObject({ view: 'chat', agent: 'opencode' })
  })

  it('is a terminal for an agent started in one, though the daemon follows its conversation', () => {
    const followed = { kind: 'terminal', execution: 'Native', agent: 'claude', chat: { ...LINK, readOnly: true } } as const
    expect(shownAs({ conversation: followed })).toEqual({ view: 'terminal' })
    expect(shownAs({ conversation: { kind: 'terminal', execution: 'Native', agent: 'codex' } })).toEqual({ view: 'terminal' })
  })

  it('is a terminal for a plain shell', () => {
    expect(shownAs({ conversation: { kind: 'terminal', execution: 'Native', agent: null } })).toEqual({ view: 'terminal' })
  })
})
