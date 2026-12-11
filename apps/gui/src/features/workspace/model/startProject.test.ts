import { describe, expect, it } from 'vitest'
import type { MachineProjects, OpenedProject } from './openedProjects'
import type { SessionView } from './session'
import { looseFolderOf, REMOTE_HOME } from './openedProjects'
import { projectOfSession } from './startProject'

const SHOP: OpenedProject = { machineName: null, folder: '/home/me/shop' }
const BLOG: OpenedProject = { machineName: null, folder: '/home/me/blog' }
const THERE: OpenedProject = { machineName: 'devbox', folder: '/srv/api' }

/** Only the id is read here. */
const session = (id: string) => ({ id }) as SessionView

const MACHINES: readonly MachineProjects[] = [
  { machineName: null, projects: [{ project: SHOP, sessions: [session('t1')] }, { project: BLOG, sessions: [] }] },
  { machineName: 'devbox', projects: [{ project: THERE, sessions: [session('m4:t2')] }] },
]

const START = '/home/me'

describe('the folder a session with no project starts in', () => {
  it('is this computer\'s start folder, and another machine\'s home once it said where that is', () => {
    expect(looseFolderOf({ local: START }, null)).toBe(START)
    expect(looseFolderOf({ local: '' }, null)).toBe('')
    expect(looseFolderOf({ local: START, homes: new Map([['devbox', '/home/dev']]) }, 'DevBox')).toBe('/home/dev')
    expect(looseFolderOf({ local: START }, 'devbox')).toBe(REMOTE_HOME)
  })
})

describe('the project a session is placed in', () => {
  it('is found on any machine, and is none for a session nothing lists', () => {
    expect(projectOfSession(MACHINES, 'm4:t2')?.project).toBe(THERE)
    expect(projectOfSession(MACHINES, 't9')).toBeNull()
  })
})
