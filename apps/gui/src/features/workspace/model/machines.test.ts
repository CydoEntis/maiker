import { afterEach, describe, expect, it } from 'vitest'
import { conversationsFromSnapshot } from '@/api/daemon'
import { forgetMachines, parseSessionId, registerMachine } from '@/api/machines'
import type { Layout } from './layout'
import { downSentence, LOCAL_HEAD, versionWord, machineDrops, idsOfMachinesNotHeard, machineHeads, remoteStartRefusal, remoteTargetOf, remoteTerminals, withUnconnected, type MachineHead } from './machines'

afterEach(() => { forgetMachines() })

function term(id: number, cwd: string) {
  return {
    id, cols: 80, rows: 24, title: 't', process: 'bash', agent: null, status: 'Idle', cwd, summary: '', name: 'n',
    label: '', pinned: false, archived: false, model: '', said: '', branch: null, linked: false, helperAsk: [], startedBy: null, subagents: [],
    conversation_id: null, popup: false, remote: null, root: null, top: null, since: 0, asleep: false, win32_input: false,
  }
}

function snapshot(terms: ReturnType<typeof term>[]) {
  return { terms: Object.fromEntries(terms.map((item) => [String(item.id), item])), workspaces: [], conversations: [] }
}

describe('merging the snapshots of several machines', () => {

  it('says a session of this computer is exactly what it was, with one machine', () => {
    const [session] = conversationsFromSnapshot(snapshot([term(12, '/home/me/app')]))
    expect(session?.id).toBe('t12')
    expect(session).not.toHaveProperty('machine')
    expect(session).not.toHaveProperty('machineName')
    expect(remoteTerminals(new Map())).toEqual([])
  })

  it('names the sessions of another machine in its id so a saved layout survives a restart', () => {
    registerMachine('build', 2)
    expect(parseSessionId('t5')).toEqual({ machine: 0, machineName: null, term: 5 })
    expect(parseSessionId('build/t5')).toEqual({ machine: 2, machineName: 'build', term: 5 })
    expect(parseSessionId('BUILD/t5')?.machine).toBe(2)
    // A different run gives the machine another number; the id still finds it.
    registerMachine('build', 7)
    expect(parseSessionId('build/t5')?.machine).toBe(7)
  })
})

describe('a saved layout at launch', () => {
  const layout: Layout = {
    arrangements: [{
      id: 'tab1',
      panes: [
        { id: 'p1', sessionId: 't3', col: 0 },
        { id: 'p2', sessionId: 'box/t4', col: 1 },
        { id: 'p3', sessionId: 'build/t9', col: 2 },
      ],
      focus: 'p1',
      max: null,
    }],
    activeId: 'tab1',
  }

  it('keeps the panes of machines that have not answered yet', () => {
    expect(idsOfMachinesNotHeard(layout, new Map())).toEqual(['box/t4', 'build/t9'])
  })
})

describe('machine headers', () => {
  it('are none while this computer is the only machine', () => {
    expect(machineHeads(new Map())).toEqual([])
  })
})

describe('a machine the config names but the host never reported', () => {
  it('is listed, so it can be seen and removed', () => {
    const heads = machineHeads(withUnconnected(new Map(), ['kingdom']))
    expect(heads.map((head) => head.name)).toEqual([null, 'kingdom'])
    expect(heads[1]?.chip?.tone).toBe('bad')
  })

  it('gives each placeholder its own number, also when added in two rounds', () => {
    const once = withUnconnected(new Map(), ['a'])
    const twice = withUnconnected(once, ['b'])
    expect(new Set(twice.keys())).toEqual(new Set([-1, -2]))
  })
})

describe('where a new session goes', () => {
  it('is the machine of the focused session, and this computer for anything else', () => {
    expect(remoteTargetOf({ machine: 2, machineName: 'build' })).toEqual({ machine: 2, name: 'build' })
    expect(remoteTargetOf({ machine: 0, machineName: null })).toBeNull()
    expect(remoteTargetOf(undefined)).toBeNull()
  })
})

describe('starting a shell from another machine\'s pane', () => {
  it('says why it cannot, naming the machine, so no folder of that machine becomes a local one', () => {
    expect(remoteStartRefusal(true, 'build-box', 'Restarting this pane')).toBe('Restarting this pane is not available on build-box yet')
  })

  it('lets a pane of this computer start a shell', () => {
    expect(remoteStartRefusal(false, null, 'Splitting this pane')).toBeNull()
  })
})

describe('saying that a machine is not connected', () => {
  const devbox: MachineHead = { ...LOCAL_HEAD, key: 'machine-4', machine: 4, name: 'devbox', label: 'devbox' }
  const down: MachineHead = { ...devbox, down: true }

  it('says each drop once, at launch too, and says when the machine is back or gone', () => {
    const first = machineDrops(null, [LOCAL_HEAD, down])
    expect(first.dropped.map((head) => head.name)).toEqual(['devbox'])
    const still = machineDrops(first.seen, [LOCAL_HEAD, down])
    expect([still.dropped, still.back]).toEqual([[], []])
    expect(machineDrops(still.seen, [LOCAL_HEAD, devbox]).back).toEqual(['devbox'])
    expect(machineDrops(still.seen, [LOCAL_HEAD]).back).toEqual(['devbox'])
  })

  it('never says it of this computer', () => {
    expect(machineDrops(null, [{ ...LOCAL_HEAD, down: true }]).dropped).toEqual([])
  })

  it('uses the host\'s own sentence when it gave one, and always says something', () => {
    expect(downSentence({ ...down, why: 'devbox refused the key.' })).toBe('devbox refused the key.')
    expect(downSentence(down)).not.toBe('')
    expect(downSentence({ ...down, updateAction: 'install' })).not.toBe(downSentence(down))
  })
})

describe('a machine down only because of its version', () => {
  const down: MachineHead = { ...LOCAL_HEAD, key: 'machine-3', machine: 3, name: 'server-15', label: 'kingdom', down: true }

  it('is said as what it needs, and any other down machine is not', () => {
    expect(versionWord({ ...down, updateAction: 'update' })).toBe('needs update')
    expect(versionWord({ ...down, updateAction: 'install' })).toBe('not installed')
    expect(versionWord({ ...down, failure: 'update-here' })).toBe('newer than this app')
    expect(versionWord(down)).toBeNull()
    expect(versionWord({ ...down, down: false, updateAction: 'update' })).toBeNull()
  })
})
