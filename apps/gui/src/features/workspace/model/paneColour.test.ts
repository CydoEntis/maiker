import { describe, expect, it } from 'vitest'
import { chooseColour, machineColourKey } from '@/data/colourChoices'
import { paneColour, paneColourProps } from './paneColour'
import type { SessionView } from './session'
import { machineColor, projectColor } from './sidebar'

const session = (machineName: string | null): SessionView => ({ repoName: 'shop', cwd: '/home/me/shop', machineName }) as SessionView

describe('the colour of a pane', () => {
  it('by machine marks another machine and leaves this computer plain', () => {
    expect(paneColour(session('devbox'), 'machine')).toBe(machineColor('devbox'))
    expect(paneColour(session(null), 'machine')).toBeNull()
  })

  it('by project is the colour of the project’s badge, on any machine', () => {
    expect(paneColour(session(null), 'project')).toBe(projectColor('shop'))
    expect(paneColour(session('devbox'), 'project')).toBe(projectColor('shop'))
  })

  it('takes the colour picked for it, and none for one set to None', () => {
    chooseColour(machineColourKey('DevBox'), 'red')
    expect(paneColour(session('devbox'), 'machine')).toBe('var(--proj-red)')
    chooseColour(machineColourKey('devbox'), 'none')
    expect(paneColour(session('devbox'), 'machine')).toBeNull()
    chooseColour(machineColourKey('devbox'), null)
    expect(paneColour(session('devbox'), 'machine')).toBe(machineColor('devbox'))
  })

  it('is nothing when switched off, and tints only a pane that has a colour', () => {
    expect(paneColour(session('devbox'), 'off')).toBeNull()
    expect(paneColourProps(null, true)).toEqual({ className: '', style: undefined })
    expect(paneColourProps('red', true).className).toBe(' is-coloured is-tinted')
  })
})
