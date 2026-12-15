import { describe, expect, it } from 'vitest'
import { LOCAL_MACHINE } from '@/api/machines'
import type { MachineHead } from './machines'
import { moveTargets, moveToMachineRefusal } from './moveToMachine'
import type { SessionView } from './session'

const server = { machine: 2, name: 'server', label: 'Server' }

function session(over: Partial<SessionView> = {}): SessionView {
  return { id: 's1', pane: 4, machine: LOCAL_MACHINE, machineName: null, process: 'claude', repoRoot: '/code/app', branch: 'feat/x', agentSession: 'abc', status: 'idle', ...over } as SessionView
}

describe('moving an agent to another machine', () => {
  it('lists the connected machines other than this computer', () => {
    const heads = [
      { machine: LOCAL_MACHINE, name: 'this', label: 'This computer', down: false },
      { machine: 2, name: 'server', label: 'Server', down: false },
      { machine: 3, name: 'laptop', label: 'laptop', down: true },
      { machine: -1, name: 'new', label: 'new', down: false },
    ] as MachineHead[]
    expect(moveTargets(heads)).toEqual([server])
  })

  it('lets an idle Claude or Codex in a repository on this computer move while a machine is connected', () => {
    expect(moveToMachineRefusal(session(), [server])).toBeNull()
    expect(moveToMachineRefusal(session({ process: 'codex', status: 'done' }), [server])).toBeNull()
  })

  it('says why any other session cannot move', () => {
    const cases: Array<[Partial<SessionView>, string]> = [
      [{ machine: 2, machineName: 'server' }, 'from this computer'],
      [{ process: 'shell' }, 'no agent running'],
      [{ process: 'gemini' }, 'not supported yet'],
      [{ repoRoot: null }, 'not in a git repository'],
      [{ agentSession: null }, 'not known yet'],
      [{ status: 'working' }, 'middle of a turn'],
      [{ status: 'needs' }, 'middle of a turn'],
    ]
    for (const [over, why] of cases) expect(moveToMachineRefusal(session(over), [server])).toContain(why)
    expect(moveToMachineRefusal(session(), [])).toContain('No other machine')
  })
})
