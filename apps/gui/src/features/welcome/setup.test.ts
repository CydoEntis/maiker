import { describe, expect, it } from 'vitest'
import { agentGroups, detectProjectsFolder, installableAgent, settingsFromSetup } from './setup'

describe('the projects folder offered', () => {
  const found = [{ path: '/home/ada/code', projects: ['api', 'web'] }, { path: '/home/ada/dev', projects: ['one'] }, { path: '/home/ada/src', projects: [] }]

  it('is the saved folder when there is one', () => {
    expect(detectProjectsFolder('/work', '/home/ada', found)).toEqual({ path: '/work', origin: 'saved' })
  })

  it('is the folder with the most git projects, and home when none holds any', () => {
    expect(detectProjectsFolder('', '/home/ada', found)).toEqual({ path: '/home/ada/code', origin: 'detected' })
    expect(detectProjectsFolder('', '/home/ada', [{ path: '/home/ada/src', projects: [] }])).toEqual({ path: '/home/ada', origin: 'home' })
  })
})

describe('the agent list', () => {
  const programs = (rows: ReadonlyArray<{ agent: { program: string } }>) => rows.map((row) => row.agent.program)

  it('is unknown until the scan answers', () => {
    expect(agentGroups(null, {})).toBeNull()
  })

  it('lists the installed agents first, and moves one up when it is installed from here', () => {
    const before = agentGroups(['claude'], {})
    expect(programs(before?.installed ?? [])).toEqual(['claude'])
    expect(programs(before?.missing ?? [])).toContain('gemini')
    const after = agentGroups(['claude'], { gemini: '0.6.1' })
    expect(after?.installed.find((row) => row.agent.program === 'gemini')?.version).toBe('0.6.1')
    expect(programs(after?.missing ?? [])).not.toContain('gemini')
  })

  it('offers an install only for the agents the desktop shell can install', () => {
    expect(installableAgent('codex')).toBe('codex')
    expect(installableAgent('cursor-agent')).toBeNull()
  })
})

describe('what the button saves', () => {
  it('saves the folder, and the home folder as no folder set', () => {
    expect(settingsFromSetup({ folder: '/home/ada/code', home: '/home/ada' })).toEqual({ startFolder: '/home/ada/code' })
    expect(settingsFromSetup({ folder: '/home/ada', home: '/home/ada' })).toEqual({ startFolder: '' })
  })
})
