import { renderHook } from '@testing-library/react'
import { QueryClient } from '@tanstack/react-query'
import { beforeEach, describe, expect, it, vi } from 'vitest'

// The daemon's list: each agent started is a new terminal session in it, numbered in the order it was made.
const listed = vi.hoisted(() => ({ sessions: [] as { id: string; kind: 'terminal'; nativePane: number }[] }))
const daemon = vi.hoisted(() => ({
  startAgentSession: vi.fn<(folder: string, agent: string, words: readonly string[]) => Promise<void>>(() => {
    const pane = listed.sessions.length + 1
    listed.sessions.push({ id: String(pane), kind: 'terminal', nativePane: pane })
    return Promise.resolve()
  }),
  startShellSession: vi.fn<(folder: string) => Promise<void>>(() => {
    const pane = listed.sessions.length + 1
    listed.sessions.push({ id: String(pane), kind: 'terminal', nativePane: pane })
    return Promise.resolve()
  }),
  addWorktree: vi.fn<(folder: string, branch: string) => Promise<string>>((folder: string, branch: string) => Promise.resolve(`${folder}-${branch}`)),
  switchBranch: vi.fn(() => Promise.resolve()),
  renameConversationOnDaemon: vi.fn<(session: { id: string }, name: string) => Promise<void>>(() => Promise.resolve()),
  sendWhenAgentReady: vi.fn(() => Promise.resolve()),
  sendTerminalInput: vi.fn(() => Promise.resolve()),
  archiveConversationOnDaemon: vi.fn<(session: { id: string }, archived: boolean) => Promise<void>>(() => Promise.resolve()),
  startAcpChat: vi.fn<(folder: string, agent: string, machine?: number, session?: string | null) => Promise<{ id: number; generation: number }>>(() => Promise.resolve({ id: 44, generation: 1 })),
  resumeChatSession: vi.fn<(folder: string, agent: string, session: string, permissions: string) => Promise<{ id: number; generation: number }>>(() => Promise.resolve({ id: 44, generation: 1 })),
  startChatSession: vi.fn<(folder: string, agent: string, branch: string | null, permissions: string, machine?: number) => Promise<{ id: number; generation: number }>>(() => Promise.resolve({ id: 44, generation: 1 })),
  submitMessage: vi.fn<(conversation: { id: string; generation: number }, operation: number, text: string, choice?: { model?: string; effort?: string }) => Promise<null>>(() => Promise.resolve(null)),
  prewarmAgentSession: vi.fn(() => Promise.resolve()),
  handoffBrief: vi.fn(() => Promise.resolve('What was done so far')),
  readyClosedFolder: vi.fn<(agent: string, session: string) => Promise<string | null>>(() => Promise.resolve('/dev/app-wt')),
  reopenClosedSession: vi.fn<(agent: string, session: string) => Promise<boolean>>(() => Promise.resolve(true)),
}))
const listFailure = vi.hoisted(() => ({ now: null as Error | null }))
// Another machine: a session started there shows in its next list.
const remote = vi.hoisted(() => ({ machines: new Map<number, { state?: { name: string }; conversations: { id: string; kind?: 'terminal' }[] }>() }))
const startSessionOnMachine = vi.hoisted(() => vi.fn<(machine: number, folder: string) => Promise<void>>((machine) => {
  remote.machines.get(machine)?.conversations.push({ id: `m${String(machine)}-1`, kind: 'terminal' })
  return Promise.resolve()
}))
vi.mock('@/api/machines', async (importOriginal) => ({ ...(await importOriginal<typeof import('@/api/machines')>()), startSessionOnMachine }))
vi.mock('@/api/daemon', async (importOriginal) => ({ ...(await importOriginal<typeof import('@/api/daemon')>()), ...daemon, loadConversations: () => (listFailure.now === null ? Promise.resolve([...listed.sessions]) : Promise.reject(listFailure.now)) }))
const toast = vi.hoisted(() => ({ failed: vi.fn(), error: vi.fn(), info: vi.fn(), success: vi.fn(), warning: vi.fn() }))
vi.mock('@/lib/toast', () => ({ toast }))
vi.mock('./model/agentHooks', () => ({ connectAgentOnce: () => Promise.resolve() }))

import { useSessionStarts } from './useSessionStarts'
import type { SessionView } from './model/session'
import { LOCAL_MACHINE } from '@/api/machines'
import type { NewChatRequest } from './model/startRequest'

const ID = '0d0f5c1e-1111-4222-8333-444455556666'

type Watch = { /** Bypass Permissions off for these; every agent unless a test says otherwise. */ bypassOff?: readonly string[]; setLayout?: () => void; setStartedFrom?: (change: unknown) => void }
function starts(watch: Watch = {}) {
  return renderHook(() => useSessionStarts(propsFor(watch))).result.current
}

function propsFor(watch: Watch = {}) {
  const { bypassOff } = watch
  const setter = vi.fn()
  return {
    queryClient: new QueryClient(), sessions: [], setWorktreeFrom: setter, setLayout: watch.setLayout ?? setter, flash: setter, focusedSession: undefined,
    online: true, starting: false, setStarting: setter, setStartedFrom: watch.setStartedFrom ?? setter, sessionMap: new Map([['old', {}]]),
    preferences: { bypassOff: bypassOff ?? ['claude', 'codex', 'gemini'], startFolder: '' }, setExpectedAgents: setter,
    setSettingsSection: setter, home: '/home/me', machinesRef: { current: remote.machines },
  } as unknown as Parameters<typeof useSessionStarts>[0]
}

const request = (patch: Partial<NewChatRequest>): NewChatRequest => ({
  folder: '/dev/app', agent: 'claude', model: 'default', reasoning: 'medium', mode: 'default', message: '', branch: null, machine: 0, machineName: 'This computer', resume: null, ...patch,
})

beforeEach(() => {
  listed.sessions = []
  for (const call of Object.values(daemon)) call.mockClear()
  toast.error.mockClear()
})

describe('starting a new chat that resumes a saved conversation', () => {
  it('puts Claude\'s resume option first, then the picked flags', async () => {
    await starts().startNewChat(request({ resume: ID }))
    expect(daemon.startAgentSession).toHaveBeenCalledWith('/dev/app', 'claude', ['--resume', ID, '--effort', 'medium'])
  })

  it('starts each agent with its Bypass Permissions flag first while its switch is on', async () => {
    await starts({ bypassOff: [] }).startNewChat(request({ agent: 'codex', resume: ID }))
    expect(daemon.startAgentSession).toHaveBeenCalledWith('/dev/app', 'codex', ['--dangerously-bypass-approvals-and-sandbox', 'resume', ID, '-c', 'model_reasoning_effort=medium'])
    await starts({ bypassOff: ['codex'] }).startNewChat(request({ agent: 'claude' }))
    expect(daemon.startAgentSession).toHaveBeenLastCalledWith('/dev/app', 'claude', ['--dangerously-skip-permissions', '--effort', 'medium'])
  })

  it('starts in the start folder with no Bypass flag when the start made no choice, even with the switch on', async () => {
    await starts({ bypassOff: [] }).startNewChat(request({ folder: '/home/me' }))
    expect(daemon.startAgentSession).toHaveBeenLastCalledWith('/home/me', 'claude', ['--effort', 'medium'])
    await starts({ bypassOff: [] }).startNewChat(request({ folder: '/home/me', bypass: true }))
    expect(daemon.startAgentSession).toHaveBeenLastCalledWith('/home/me', 'claude', ['--dangerously-skip-permissions', '--effort', 'medium'])
  })

  it('puts Codex\'s resume subcommand first, then the picked flags', async () => {
    await starts().startNewChat(request({ agent: 'codex', resume: ID }))
    expect(daemon.startAgentSession).toHaveBeenCalledWith('/dev/app', 'codex', ['resume', ID, '-c', 'model_reasoning_effort=medium'])
  })

  it('refuses to resume a Gemini chat', async () => {
    await expect(starts().startNewChat(request({ agent: 'gemini', resume: ID }))).rejects.toThrow('cannot be resumed')
    expect(daemon.startAgentSession).not.toHaveBeenCalled()
  })

  it('refuses an id that would be read as a flag before any worktree or branch is made', async () => {
    const start = starts()
    await expect(start.startNewChat(request({ resume: '--dangerously-skip-permissions', branch: { name: 'x', create: true, worktree: true } }))).rejects.toThrow('cannot be resumed')
    await expect(start.startNewChat(request({ resume: '-x', branch: { name: 'x', create: false, worktree: false } }))).rejects.toThrow('cannot be resumed')
    expect(daemon.addWorktree).not.toHaveBeenCalled()
    expect(daemon.switchBranch).not.toHaveBeenCalled()
    expect(daemon.startAgentSession).not.toHaveBeenCalled()
  })
})

describe('starting new chats in the background', () => {
  const inWorktree = (name: string) => ({ name, create: true, worktree: true })

  it('starts a second chat while the first is still making its worktree, and gives each its own session', async () => {
    let finishFirstTree: () => void = () => undefined
    daemon.addWorktree.mockImplementationOnce((folder, branch) => new Promise((resolve) => { finishFirstTree = () => { resolve(`${folder}-${branch}`) } }))
    const start = starts()
    const first = start.startNewChat(request({ message: 'first task', branch: inWorktree('bold-otter') }), { background: true })
    await start.startNewChat(request({ message: 'second task', branch: inWorktree('calm-heron') }), { background: true })
    finishFirstTree()
    await first

    expect(daemon.addWorktree.mock.calls).toEqual([['/dev/app', 'bold-otter', LOCAL_MACHINE, undefined], ['/dev/app', 'calm-heron', LOCAL_MACHINE, undefined]])
    expect(daemon.startAgentSession.mock.calls.map(([folder]) => folder)).toEqual(['/dev/app-calm-heron', '/dev/app-bold-otter'])
    expect(daemon.renameConversationOnDaemon.mock.calls).toEqual([[{ id: '1' }, 'second task'], [{ id: '2' }, 'first task']])
  })

  it('leaves the window as it is', async () => {
    const setLayout = vi.fn()
    await starts({ setLayout }).startNewChat(request({ message: 'quietly' }), { background: true })
    expect(daemon.startAgentSession).toHaveBeenCalledTimes(1)
    expect(setLayout).not.toHaveBeenCalled()
  })

  it('refuses a start from elsewhere while a chat is starting', async () => {
    let finishLaunch: () => void = () => undefined
    daemon.startAgentSession.mockImplementationOnce(() => new Promise((resolve) => {
      finishLaunch = () => { listed.sessions.push({ id: '1', kind: 'terminal', nativePane: 1 }); resolve() }
    }))
    const start = starts()
    const chat = start.startNewChat(request({ message: 'busy' }), { background: true })
    await vi.waitFor(() => { expect(daemon.startAgentSession).toHaveBeenCalled() })
    await expect(start.runStart(() => Promise.resolve('/dev/app'), () => undefined)).resolves.toBe(false)
    finishLaunch()
    await chat
  })
})

describe('a start from the New session page', () => {
  it('rejects, so the page keeps the message, when another start runs or nothing was started', async () => {
    daemon.startAgentSession.mockImplementationOnce(() => Promise.resolve())
    await expect(starts().startNewChat(request({ message: 'x' }))).rejects.toThrow()
    daemon.startAgentSession.mockImplementationOnce(() => Promise.reject(new Error('claude was not found')))
    await expect(starts().startNewChat(request({ message: 'x' }))).rejects.toThrow('claude was not found')
  })
})

describe('what a start in the background says, and what it hides', () => {
  /** Follows the sidebar's "sessions there were when a start began" as the hook sets it, keeping every value it took. */
  function startedFromState() {
    let now: ReadonlySet<string> | null = null
    const seen: (ReadonlySet<string> | null)[] = []
    const setStartedFrom = (change: unknown) => {
      now = typeof change === 'function' ? (change as (was: typeof now) => typeof now)(now) : (change as typeof now)
      seen.push(now)
    }
    return { setStartedFrom, seen }
  }

  it('gives the page the real reason a start failed, with no toast', async () => {
    daemon.startAgentSession.mockImplementationOnce(() => Promise.reject(new Error('claude was not found')))
    await expect(starts().startNewChat(request({ message: 'x' }), { background: true })).rejects.toThrow('claude was not found')
    expect(toast.error).not.toHaveBeenCalled()
  })

  it('says another start is running when one that runs alone is under way', async () => {
    let finishShell: () => void = () => undefined
    const start = starts()
    const shell = start.runStart(() => Promise.resolve('/dev/app'), () => undefined, () => new Promise((resolve) => {
      finishShell = () => { listed.sessions.push({ id: '1', kind: 'terminal', nativePane: 1 }); resolve() }
    }))
    await expect(start.startNewChat(request({ message: 'x' }), { background: true })).rejects.toThrow('Another start is running. Try again in a moment.')
    finishShell()
    await expect(shell).resolves.toBe(true)
  })

  it('hides no session from the sidebar while it starts', async () => {
    const { setStartedFrom, seen } = startedFromState()
    await starts({ setStartedFrom }).startNewChat(request({ message: 'quietly' }), { background: true })
    expect(seen.every((value) => value === null)).toBe(true)
  })

  it('still holds new sessions off the sidebar while a chat that opens its pane starts', async () => {
    const { setStartedFrom, seen } = startedFromState()
    await starts({ setStartedFrom }).startNewChat(request({ message: 'open it' }))
    expect(seen[0]).toEqual(new Set(['old']))
    expect(seen.at(-1)).toBeNull()
  })
})

describe('starting a chat on another machine', () => {
  beforeEach(() => {
    remote.machines.clear()
    remote.machines.set(2, { conversations: [] })
    startSessionOnMachine.mockClear()
  })

  it('has that machine make the new worktree and starts the agent in it', async () => {
    await starts().startNewChat(request({ machine: 2, machineName: 'kingdom', folder: '/srv/app', branch: { name: 'quiet-otter', create: true, worktree: true } }))
    expect(daemon.addWorktree).toHaveBeenCalledWith('/srv/app', 'quiet-otter', 2, undefined)
    expect(startSessionOnMachine).toHaveBeenCalledWith(2, '/srv/app-quiet-otter')
  })

  it('refuses to switch that checkout\'s branch, and starts nothing', async () => {
    await expect(starts().startNewChat(request({ machine: 2, machineName: 'kingdom', branch: { name: 'dev', create: false, worktree: false } }))).rejects.toThrow(/new worktree/)
    expect(daemon.addWorktree).not.toHaveBeenCalled()
    expect(startSessionOnMachine).not.toHaveBeenCalled()
  })
})

describe('handing a session off to another agent', () => {
  const from = { machine: LOCAL_MACHINE, machineName: null, cwd: '/dev/app' } as unknown as SessionView

  it("starts the agent's own terminal in the Terminal view", async () => {
    await starts().handoffSession(from, 'codex')
    expect(daemon.startAgentSession).toHaveBeenCalled()
    expect(daemon.startChatSession).not.toHaveBeenCalled()
  })
})
