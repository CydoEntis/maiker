import { renderHook, waitFor } from '@testing-library/react'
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

import { forgetComposers, peekComposer, updateComposer } from '@/features/chat/composerStore'
import { turnDraftPage } from './model/newSessionDraft'
import { useSessionStarts } from './useSessionStarts'
import { useRecentSessions } from './useRecentSessions'
import type { ClosedSession } from '@/api/daemon'
import type { SessionView } from './model/session'
import { LOCAL_MACHINE } from '@/api/machines'
import type { NewChatRequest } from './components/NewChatPage'

const ID = '0d0f5c1e-1111-4222-8333-444455556666'

type Watch = { /** Bypass Permissions off for these; every agent unless a test says otherwise. */ bypassOff?: readonly string[]; /** Settings' view for the whole app; the Terminal view unless a test says otherwise. */ openSessionsIn?: 'chat' | 'terminal'; setLayout?: () => void; setNewChatOpen?: (open: boolean) => void; setStartedFrom?: (change: unknown) => void }
function starts(watch: Watch = {}) {
  return renderHook(() => useSessionStarts(propsFor(watch))).result.current
}

function propsFor(watch: Watch = {}) {
  const { bypassOff, openSessionsIn } = watch
  const setter = vi.fn()
  return {
    queryClient: new QueryClient(), sessions: [], setWorktreeFrom: setter, setLayout: watch.setLayout ?? setter, flash: setter, focusedSession: undefined,
    setNewChatOpen: watch.setNewChatOpen ?? setter, online: true, starting: false, setStarting: setter, setStartedFrom: watch.setStartedFrom ?? setter, sessionMap: new Map([['old', {}]]),
    preferences: { bypassOff: bypassOff ?? ['claude', 'codex', 'gemini'], openSessionsIn: openSessionsIn ?? 'terminal', startFolder: '' }, setExpectedAgents: setter,
    setSettingsSection: setter, setNewChatMachine: setter, setNewChatSeed: setter, home: '/home/me', machinesRef: { current: remote.machines },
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

  it('leaves the window and the page as they are', async () => {
    const setLayout = vi.fn()
    const setNewChatOpen = vi.fn()
    await starts({ setLayout, setNewChatOpen }).startNewChat(request({ message: 'quietly' }), { background: true })
    expect(daemon.startAgentSession).toHaveBeenCalledTimes(1)
    expect(setLayout).not.toHaveBeenCalled()
    expect(setNewChatOpen).not.toHaveBeenCalled()
  })

  it('opens a chat started the plain way and closes the page, as before', async () => {
    const setLayout = vi.fn()
    const setNewChatOpen = vi.fn()
    await starts({ setLayout, setNewChatOpen }).startNewChat(request({ message: 'open it' }))
    expect(setLayout).toHaveBeenCalled()
    expect(setNewChatOpen).toHaveBeenCalledWith(false)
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

describe('the New session page behind which a session is', () => {
  it('stays open when that session ends, and closes when another is chosen', () => {
    const setNewChatOpen = vi.fn()
    const props = propsFor({ setNewChatOpen })
    const focusing = (id: string | undefined, listedNow: string[]) => ({ ...props, focusedSession: id === undefined ? undefined : { id }, sessionMap: new Map(listedNow.map((each) => [each, {}])) }) as unknown as typeof props
    const hook = renderHook((now: typeof props) => useSessionStarts(now), { initialProps: focusing('a', ['a', 'b', 'c']) })
    hook.rerender(focusing(undefined, ['b', 'c']))
    hook.rerender(focusing('b', ['b', 'c']))
    hook.rerender(focusing('c', ['c']))
    expect(setNewChatOpen).not.toHaveBeenCalled()
    hook.rerender(focusing('d', ['c', 'd']))
    expect(setNewChatOpen).toHaveBeenCalledWith(false)
  })
})

describe('a start from the New session page', () => {
  it('rejects, so the page keeps the message, when another start runs or nothing was started', async () => {
    daemon.startAgentSession.mockImplementationOnce(() => Promise.resolve())
    await expect(starts().startNewChat(request({ message: 'x' }))).rejects.toThrow()
    daemon.startAgentSession.mockImplementationOnce(() => Promise.reject(new Error('claude was not found')))
    await expect(starts().startNewChat(request({ message: 'x' }))).rejects.toThrow('claude was not found')
  })

  it('opens nothing over a page opened after it', async () => {
    const setLayout = vi.fn()
    const setNewChatOpen = vi.fn()
    const start = starts({ setLayout, setNewChatOpen, openSessionsIn: 'chat' }).startNewChat(request({ message: 'first' }))
    turnDraftPage()
    await start
    expect(daemon.submitMessage).toHaveBeenCalledTimes(1)
    expect(setLayout).not.toHaveBeenCalled()
    expect(setNewChatOpen).not.toHaveBeenCalled()
  })

  it('sends the message of a chat that started though the list could not be read', async () => {
    toast.failed.mockClear()
    listFailure.now = new Error('the line went')
    await starts({ openSessionsIn: 'chat' }).startNewChat(request({ message: 'first' }))
    listFailure.now = null
    expect(daemon.startChatSession).toHaveBeenCalledTimes(1)
    expect(daemon.submitMessage).toHaveBeenCalledTimes(1)
    expect(toast.failed).toHaveBeenCalledTimes(1)
  })

  it('puts a first message that failed ahead of what was typed since', async () => {
    forgetComposers()
    updateComposer(44, (state) => ({ ...state, draft: 'and the tests' }))
    daemon.submitMessage.mockImplementationOnce(() => Promise.reject(new Error('gone')))
    await starts({ openSessionsIn: 'chat' }).startNewChat(request({ message: 'fix the build' }))
    expect(peekComposer(44).draft).toBe('fix the build\n\nand the tests')
    forgetComposers()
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

// ADR 0020 on another machine: its own daemon runs the chat, and no shell is started there for it.
describe('starting a chat on another machine in the Chat view', () => {
  /** Machine 2 is `build`; the chat its daemon starts shows in its next list. */
  const lists = (id: string) => () => {
    remote.machines.get(2)?.conversations.push({ id })
    return Promise.resolve({ id: 44, generation: 1 })
  }
  const onBuild = (patch: Partial<NewChatRequest>) => request({ machine: 2, machineName: 'build', folder: '/srv/app', ...patch })

  beforeEach(() => {
    localStorage.clear()
    remote.machines.clear()
    remote.machines.set(2, { state: { name: 'build' }, conversations: [] })
    startSessionOnMachine.mockClear()
    for (const call of Object.values(daemon)) call.mockClear()
  })

  it('has that machine\'s daemon start the chat, opens it once the machine lists it, and sends the first message there', async () => {
    daemon.startChatSession.mockImplementationOnce(lists('build/c44'))
    const setLayout = vi.fn()

    await starts({ openSessionsIn: 'chat', setLayout }).startNewChat(onBuild({ message: 'hello' }))

    expect(daemon.startChatSession).toHaveBeenCalledWith('/srv/app', 'claude', null, 'workspace-write', 2)
    expect(startSessionOnMachine).not.toHaveBeenCalled()
    expect(daemon.sendTerminalInput).not.toHaveBeenCalled()
    expect(setLayout).toHaveBeenCalled()
    // The send names the machine in its key: machine 2 above 32 bits, conversation 44 below.
    expect(daemon.submitMessage).toHaveBeenLastCalledWith({ id: String(2 * 4_294_967_296 + 44), generation: 1 }, expect.any(Number), 'hello', { effort: 'medium' })
    expect(daemon.renameConversationOnDaemon).toHaveBeenCalledWith({ id: 'build/c44' }, 'hello')
  })

  it('starts an agent with no adapter of its own over ACP there, in a worktree that machine made first', async () => {
    daemon.startAcpChat.mockImplementationOnce(lists('build/c44'))

    await starts({ openSessionsIn: 'chat' }).startNewChat(onBuild({ agent: 'gemini', branch: { name: 'quiet-otter', create: true, worktree: true } }))

    expect(daemon.addWorktree).toHaveBeenCalledWith('/srv/app', 'quiet-otter', 2, undefined)
    expect(daemon.startAcpChat).toHaveBeenCalledWith('/srv/app-quiet-otter', 'gemini', 2, null)
    expect(daemon.switchBranch).not.toHaveBeenCalled()
  })

  it('refuses to switch that checkout\'s branch, and to resume a conversation saved on this computer', async () => {
    const hook = starts({ openSessionsIn: 'chat' })

    await expect(hook.startNewChat(onBuild({ branch: { name: 'dev', create: false, worktree: false } }))).rejects.toThrow(/new worktree/)
    await expect(hook.startNewChat(onBuild({ resume: ID }))).rejects.toThrow('on the computer that saved it')

    expect(daemon.startChatSession).not.toHaveBeenCalled()
    expect(daemon.resumeChatSession).not.toHaveBeenCalled()
  })
})

// ADR 0020: what the Chat view starts is a chat the daemon owns, with no terminal behind it.
describe('starting a chat from the draft in the Chat view', () => {
  beforeEach(() => { localStorage.clear() })

  it('starts Claude through its own adapter, in the folder, and sends the first message with the model and effort picked', async () => {
    const setNewChatOpen = vi.fn()

    await starts({ openSessionsIn: 'chat', setNewChatOpen }).startNewChat(request({ model: 'opus', reasoning: 'high', message: 'Fix the login redirect' }))

    expect(daemon.startChatSession).toHaveBeenCalledWith('/dev/app', 'claude', null, 'workspace-write', 0)
    expect(daemon.startAcpChat).not.toHaveBeenCalled()
    expect(daemon.startAgentSession).not.toHaveBeenCalled()
    expect(daemon.submitMessage).toHaveBeenCalledWith({ id: '44', generation: 1 }, expect.any(Number), 'Fix the login redirect', { model: 'opus', effort: 'high' })
    expect(daemon.renameConversationOnDaemon).toHaveBeenCalledWith({ id: '44' }, expect.stringContaining('Fix'))
    expect(setNewChatOpen).toHaveBeenCalledWith(false)
  })

  it('starts in the mode picked, and without questions while the agent\'s Bypass Permissions switch is on', async () => {
    await starts({ openSessionsIn: 'chat' }).startNewChat(request({ mode: 'plan' }))
    expect(daemon.startChatSession).toHaveBeenLastCalledWith('/dev/app', 'claude', null, 'read-only', 0)
    await starts({ openSessionsIn: 'chat', bypassOff: [] }).startNewChat(request({ agent: 'codex', mode: 'codexAuto' }))
    expect(daemon.startChatSession).toHaveBeenLastCalledWith('/dev/app', 'codex', null, 'full-access', 0)
    await starts({ openSessionsIn: 'chat', bypassOff: [] }).startNewChat(request({ bypass: false }))
    expect(daemon.startChatSession).toHaveBeenLastCalledWith('/dev/app', 'claude', null, 'workspace-write', 0)
  })

  it('starts an agent with no adapter of its own over ACP, by its name, and sends its first message as written', async () => {
    await starts({ openSessionsIn: 'chat' }).startNewChat(request({ agent: 'gemini', model: 'pro', message: 'hello' }))

    expect(daemon.startAcpChat).toHaveBeenCalledWith('/dev/app', 'gemini', 0, null)
    expect(daemon.startChatSession).not.toHaveBeenCalled()
    expect(daemon.startAgentSession).not.toHaveBeenCalled()
    expect(daemon.submitMessage).toHaveBeenLastCalledWith({ id: '44', generation: 1 }, expect.any(Number), 'hello', undefined)
  })

  it('starts another agent picked for the session over ACP by its id, in place of the draft\'s own', async () => {
    await starts({ openSessionsIn: 'chat' }).startNewChat(request({ agent: 'claude', acp: 'opencode', message: 'hello' }))

    expect(daemon.startAcpChat).toHaveBeenCalledWith('/dev/app', 'opencode', 0, null)
    expect(daemon.startChatSession).not.toHaveBeenCalled()
    expect(daemon.submitMessage).toHaveBeenLastCalledWith({ id: '44', generation: 1 }, expect.any(Number), 'hello', undefined)
  })

  it('refuses another agent in the Terminal view, where it has no chat to run in', async () => {
    await expect(starts({ openSessionsIn: 'terminal' }).startNewChat(request({ acp: 'opencode' }))).rejects.toThrow('only in the Chat view')

    expect(daemon.startAcpChat).not.toHaveBeenCalled()
    expect(daemon.startAgentSession).not.toHaveBeenCalled()
  })

  it('sends nothing when the draft has no message, and picks nothing the person left alone', async () => {
    await starts({ openSessionsIn: 'chat' }).startNewChat(request({ reasoning: 'default' }))
    expect(daemon.submitMessage).not.toHaveBeenCalled()

    await starts({ openSessionsIn: 'chat' }).startNewChat(request({ reasoning: 'default', message: 'hello' }))
    expect(daemon.submitMessage).toHaveBeenLastCalledWith({ id: '44', generation: 1 }, expect.any(Number), 'hello', undefined)
  })

  it('refuses a mode the daemon has no chat for, and starts nothing', async () => {
    await expect(starts({ openSessionsIn: 'chat' }).startNewChat(request({ mode: 'acceptEdits' }))).rejects.toThrow('cannot start a chat in this permission mode')
    expect(daemon.startChatSession).not.toHaveBeenCalled()
  })

  it('leaves the page open with its message when the chat cannot start', async () => {
    const setNewChatOpen = vi.fn()
    daemon.startChatSession.mockRejectedValueOnce(new Error('Claude Code is not installed'))

    await expect(starts({ openSessionsIn: 'chat', setNewChatOpen }).startNewChat(request({ message: 'hello' }))).rejects.toThrow('not installed')

    expect(setNewChatOpen).not.toHaveBeenCalled()
    expect(daemon.submitMessage).not.toHaveBeenCalled()
  })

  it('opens a saved conversation as a chat on the agent\'s own session, never as a terminal', async () => {
    await starts({ openSessionsIn: 'chat' }).startNewChat(request({ resume: ID }))
    await starts({ openSessionsIn: 'chat' }).startNewChat(request({ agent: 'codex', resume: ID }))

    expect(daemon.resumeChatSession).toHaveBeenNthCalledWith(1, '/dev/app', 'claude', ID, expect.any(String))
    expect(daemon.resumeChatSession).toHaveBeenNthCalledWith(2, '/dev/app', 'codex', ID, expect.any(String))
    expect(daemon.startChatSession).not.toHaveBeenCalled()
    expect(daemon.startAgentSession).not.toHaveBeenCalled()
  })

  it('starts anything in the Terminal view as the agent\'s own session, a saved conversation included', async () => {
    await starts({ openSessionsIn: 'terminal' }).startNewChat(request({ resume: ID }))
    await starts({ openSessionsIn: 'terminal' }).startNewChat(request({}))

    expect(daemon.startAgentSession).toHaveBeenCalledTimes(2)
    expect(daemon.startChatSession).not.toHaveBeenCalled()
    expect(daemon.resumeChatSession).not.toHaveBeenCalled()
    expect(daemon.startAcpChat).not.toHaveBeenCalled()
  })

  it('starts no agent ahead of the first message for a chat that has no terminal', () => {
    starts({ openSessionsIn: 'chat' }).warmNewChat({ agent: 'claude', folder: '/dev/app', model: 'default', reasoning: 'default', mode: 'default', bypass: undefined } as never)

    expect(daemon.prewarmAgentSession).not.toHaveBeenCalled()
  })
})

// The panel's Open (and Recent sessions) has the service make a removed worktree again, then starts the session there
// through the same start as any resume, so the view Settings picks decides how it opens.
describe('reopening a saved session whose worktree the service makes again', () => {
  const saved = (agent: string): ClosedSession => ({ agent, session: ID, cwd: '/dev/app-wt', branch: 'feat/parser', title: 'Fix the parser', at: 1, folder_present: false, worktree: '/dev/app-wt', repo: '/dev/app' })

  async function reopen(openSessionsIn: 'chat' | 'terminal', agent: string) {
    const { startNewChat } = starts({ openSessionsIn })
    const opener = renderHook(() => useRecentSessions(startNewChat, false, openSessionsIn === 'chat')).result
    opener.current.openSaved([saved(agent)], 'app')
    await waitFor(() => { expect(toast.success).toHaveBeenCalledWith('Opened 1 session', { context: 'app' }) })
    toast.success.mockClear()
  }

  it('opens a remade Claude or Codex session as a chat when chats are the default', async () => {
    await reopen('chat', 'claude')
    await reopen('chat', 'codex')

    expect(daemon.readyClosedFolder).toHaveBeenCalledWith('claude', ID)
    expect(daemon.resumeChatSession).toHaveBeenNthCalledWith(1, '/dev/app-wt', 'claude', ID, expect.any(String))
    expect(daemon.resumeChatSession).toHaveBeenNthCalledWith(2, '/dev/app-wt', 'codex', ID, expect.any(String))
    expect(daemon.startAgentSession).not.toHaveBeenCalled()
    expect(daemon.reopenClosedSession).not.toHaveBeenCalled()
  })

  it('opens it in its terminal, resuming its conversation, when the terminal is the default', async () => {
    await reopen('terminal', 'claude')

    expect(daemon.startAgentSession).toHaveBeenCalledWith('/dev/app-wt', 'claude', expect.arrayContaining(['--resume', ID]))
    expect(daemon.resumeChatSession).not.toHaveBeenCalled()
    expect(daemon.reopenClosedSession).not.toHaveBeenCalled()
  })

  async function reopenWithNote(openSessionsIn: 'chat' | 'terminal', agent: string, note: string) {
    const { startNewChat } = starts({ openSessionsIn })
    const opener = renderHook(() => useRecentSessions(startNewChat, false, openSessionsIn === 'chat')).result
    opener.current.openSaved([saved(agent)], 'app')
    await waitFor(() => { expect(toast.warning).toHaveBeenCalledWith('Opened 1 session, 1 as a new conversation', { context: 'app', description: `“Fix the parser” started a new conversation: ${note}.` }) })
  }

  it('loads a chat over ACP by its id, in the folder the service made again', async () => {
    await reopen('chat', 'opencode')

    expect(daemon.startAcpChat).toHaveBeenCalledWith('/dev/app-wt', 'opencode', 0, ID)
    expect(daemon.startAgentSession).not.toHaveBeenCalled()
  })

  it('starts a new chat with that ACP agent there, and says so, when the agent cannot load its conversation', async () => {
    daemon.startAcpChat.mockImplementationOnce(() => Promise.reject(new Error('The agent did not continue the saved conversation')))

    await reopenWithNote('chat', 'opencode', 'The agent did not continue the saved conversation')

    expect(daemon.startAcpChat).toHaveBeenNthCalledWith(1, '/dev/app-wt', 'opencode', 0, ID)
    expect(daemon.startAcpChat).toHaveBeenNthCalledWith(2, '/dev/app-wt', 'opencode', 0, null)
  })

  it('starts Gemini in its terminal with a new conversation even when chats are the default, and says so', async () => {
    await reopenWithNote('chat', 'gemini', 'Gemini cannot continue a conversation from here')

    expect(daemon.startAgentSession).toHaveBeenCalledWith('/dev/app-wt', 'gemini', expect.not.arrayContaining(['--resume']))
    expect(daemon.startAcpChat).not.toHaveBeenCalled()
  })
})

describe('handing a session off to another agent', () => {
  const from = { machine: LOCAL_MACHINE, machineName: null, cwd: '/dev/app' } as unknown as SessionView

  it('starts a chat with the brief in the Chat view, as every start there does', async () => {
    await starts({ openSessionsIn: 'chat' }).handoffSession(from, 'codex')
    expect(daemon.startChatSession).toHaveBeenCalledWith('/dev/app', 'codex', null, expect.any(String), LOCAL_MACHINE)
    expect(daemon.submitMessage).toHaveBeenCalledWith(expect.anything(), expect.anything(), 'What was done so far', undefined)
    expect(daemon.startAgentSession).not.toHaveBeenCalled()
  })

  it("starts the agent's own terminal in the Terminal view", async () => {
    await starts({ openSessionsIn: 'terminal' }).handoffSession(from, 'codex')
    expect(daemon.startAgentSession).toHaveBeenCalled()
    expect(daemon.startChatSession).not.toHaveBeenCalled()
  })
})
