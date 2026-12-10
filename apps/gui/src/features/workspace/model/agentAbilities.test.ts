import { describe, expect, it } from 'vitest'
import { CODEX_START_MODES, PICKABLE_MODES } from '@/features/agents/chatMeta'
import { abilitiesOf, hasAbility, type StructuredAbility } from './agentAbilities'
import { moveRefusal } from './moveToWorktree'
import { CHAT_AGENTS } from './chatView'
import type { SessionView } from './session'

describe('abilitiesOf', () => {
  it('gives Claude its own commands, Shift+Tab modes, a structured chat, moves, saved conversations, model discovery and hooked asks', () => {
    expect(abilitiesOf('claude')).toEqual({
      slashCommands: { list: 'agent', skillsAfterDollar: false, enterAfterPause: true },
      permissionModes: PICKABLE_MODES,
      structuredChat: true,
      moveToWorktree: true,
      // Claude's menu ignores `n` and `a`; pinned as the sidebar behaves.
      sidebarAnswerKeys: { y: '1', a: 'a', n: 'n' },
      sidebarNeedsAnswerable: false,
      resumeSaved: true, forks: true,
      discoversModels: true,
      hookedAsks: true,
      readModelsAreExtras: true,
      maxEffortNeedsListing: false,
      takesEffort: true,
      yoloExcludesMode: false,
    })
  })

  it('gives Codex the window\'s commands with $ skills, command-switched modes, a structured chat, moves, saved conversations and model discovery, but no hooked asks', () => {
    expect(abilitiesOf('codex')).toEqual({
      slashCommands: { list: 'window', skillsAfterDollar: true, enterAfterPause: true },
      permissionModes: CODEX_START_MODES,
      structuredChat: true,
      moveToWorktree: true,
      sidebarAnswerKeys: { y: 'y', n: '\x1b' },
      sidebarNeedsAnswerable: true,
      resumeSaved: true, forks: false,
      discoversModels: true,
      hookedAsks: false,
      readModelsAreExtras: false,
      maxEffortNeedsListing: true,
      takesEffort: true,
      yoloExcludesMode: true,
    })
  })

  it('gives Gemini the window\'s commands and the sidebar\'s bare letters, and no modes or effort', () => {
    expect(abilitiesOf('gemini')).toEqual({
      slashCommands: { list: 'window', skillsAfterDollar: false, enterAfterPause: true },
      permissionModes: null,
      structuredChat: false,
      moveToWorktree: false,
      sidebarAnswerKeys: { y: 'y', a: 'a', n: 'n' },
      sidebarNeedsAnswerable: false,
      resumeSaved: false, forks: false,
      discoversModels: false,
      hookedAsks: false,
      readModelsAreExtras: false,
      maxEffortNeedsListing: false,
      takesEffort: false,
      yoloExcludesMode: false,
    })
  })

  it('treats another agent, a plain shell and a differently spelled name as Gemini is treated, without its commands', () => {
    for (const name of ['opencode', 'Claude', ' codex', null, undefined, 'toString']) {
      expect(abilitiesOf(name)).toEqual({ ...abilitiesOf('gemini'), slashCommands: null })
    }
  })

  it('allows a move to a worktree exactly where moveRefusal does', () => {
    for (const name of ['claude', 'codex', 'gemini', 'opencode']) {
      const session = { process: name, agentSession: 'abc', status: 'idle' } as SessionView
      expect(abilitiesOf(name).moveToWorktree).toBe(moveRefusal(session) === null)
    }
  })

  it('gives the abilities behind a structured agent\'s daemon calls to Claude and Codex only', () => {
    const structured: readonly StructuredAbility[] = ['structuredChat', 'resumeSaved', 'discoversModels']
    for (const ability of structured) {
      expect(CHAT_AGENTS.filter((agent) => hasAbility(agent, ability))).toEqual(['claude', 'codex'])
    }
  })
})
