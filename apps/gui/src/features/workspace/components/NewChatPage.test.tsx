import { render, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { toast } from '@/lib/toast'

const host = vi.hoisted(() => ({
  installed: ['claude', 'codex', 'gemini'] as string[],
  branches: null as null | { current: string | null; branches: { name: string; current: boolean; when: number | null }[]; worktrees: { path: string; branch: string | null; main: boolean; when: number | null }[] },
  openAgentDocs: vi.fn(() => Promise.resolve()),
  /** What `git_sync_state` answers; null is a folder that is no repository. `fetch` asks tell whether the remote was asked. */
  sync: null as null | { branch: string | null; upstream: string | null; behind: number; ahead: number; dirty: boolean; fetched: boolean },
  syncCalls: [] as boolean[],
  /** Holds the answer to a fetch ask until it is released. */
  hold: null as null | Promise<void>,
  pull: vi.fn<(folder: string) => Promise<void>>(() => Promise.resolve()),
}))

vi.mock('@/api/folderGit', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/api/folderGit')>()),
  loadFolderBranches: () => Promise.resolve(host.branches === null ? null : { ...host.branches, branches: host.branches.branches.map((entry) => ({ ...entry, remote: false })) }),
}))

vi.mock('@/api/acpAgents', () => ({
  loadAcpAgents: () => Promise.resolve([{ id: 'opencode', name: 'OpenCode', version: '2.3.2', description: '', source: 'registry', installed: '2.3.2', unavailable: null }]),
  installAcpAgent: () => Promise.resolve(),
  removeAcpAgent: () => Promise.resolve(),
}))
vi.mock('@/api/daemon', () => ({
  loadAgentModels: () => Promise.resolve([]),
  agentsInstalled: () => Promise.resolve(host.installed),
  folderBranches: () => Promise.resolve(host.branches),
  loadAgentCommands: () => Promise.resolve([]),
  openAgentDocs: host.openAgentDocs,
  folderSyncState: async (_folder: string, fetch: boolean) => {
    host.syncCalls.push(fetch)
    if (fetch && host.hold !== null) await host.hold
    return host.sync === null ? null : { ...host.sync, fetched: fetch }
  },
  pullFolder: (folder: string) => host.pull(folder),
}))

import { NewChatPage, type NewChatRequest } from './NewChatPage'
import type { BusyBranches } from '../model/newSession'
import type { NewChatSeed, RepoCloner } from './NewChatPage'
import type { PickedFolder } from '../model/folderPick'
import { discardDraft, parkDraft, parkedDraft } from '../model/newSessionDraft'

const PROJECTS = [{ folder: '/dev/growth', name: 'growth', color: 'teal', sessions: 6 }, { folder: '/dev/api', name: 'api', color: 'blue', sessions: 2 }]
const HERE = [{ machine: 0, label: 'This computer', local: true }]
/** Another chat, "Fix login", already works on dev in growth. */
const DEV_BUSY: BusyBranches = new Map([['/dev/growth', new Map([['dev', 'Fix login']])]])

type Extra = {
  busy?: BusyBranches
  onCancel?: () => void
  cloner?: RepoCloner
  machines?: { machine: number; label: string; local: boolean; down?: string | null }[]
  onWarm?: (spec: unknown) => void
  pickFolder?: (machine: number) => Promise<PickedFolder | null>
  defaultAgent?: 'claude' | 'codex' | 'gemini'
  bypassOff?: readonly ('claude' | 'codex' | 'gemini')[]
  seed?: NewChatSeed
  onOpenProject?: () => void
  projects?: typeof PROJECTS
  onAddMachine?: () => void
  onOtherMachine?: (machine: number) => void
  otherAgents?: boolean
}

/** Bypass Permissions switched off for every agent, so a mode is picked as before it was on by default. */
const ALL_OFF = ['claude', 'codex', 'gemini'] as const

function dialog(onStart: (request: NewChatRequest) => Promise<void> = () => Promise.resolve(), extra: Extra = {}) {
  const { pickFolder = null, onCancel = () => undefined, onOtherMachine = () => undefined, defaultAgent = 'claude', projects = PROJECTS, bypassOff = ALL_OFF, machines = HERE, ...rest } = extra
  return render(
    <NewChatPage machine={0} machines={machines} projects={projects} defaultAgent={defaultAgent} bypassOff={bypassOff} pickFolder={pickFolder} onStart={onStart} onOtherMachine={onOtherMachine} onCancel={onCancel} {...rest} />,
    { container: windowRoot() },
  )
}

/** The window's root exists before the dialog opens, as it does in the app: the dialog and its lists mount into it. */
function windowRoot(): HTMLElement {
  const root = document.createElement('div')
  root.className = 'mx-app'
  document.body.appendChild(root)
  return root
}

/** The folder chip, by the project it names. Its name is the folder's path (or Folder, before one is chosen) and the project. */
const folderName = (name: string) => new RegExp(`^([~/][^:]*|Folder): ${name}$`)

/** Waits until the draft has picked this project: the folder chip names it. */
async function pickedProject(name: string) {
  expect(await screen.findByRole('button', { name: folderName(name) })).toBeInTheDocument()
}

/** Waits until git has answered for the folder: the branch chip shows. */
async function ready() {
  await screen.findByRole('button', { name: /^Branch(?! unavailable)/ })
}

/** The list opened last. */
async function lastPopup() {
  const open = await screen.findAllByRole('dialog')
  const last = open.at(-1)
  if (last === undefined) throw new Error('no list is open')
  return last
}

const agentTab = (name: string) => within(screen.getByRole('tablist', { name: 'Agents' })).getByRole('tab', { name })
const level = (name: string) => within(screen.getByRole('radiogroup', { name: 'Reasoning' })).getByRole('radio', { name: new RegExp(`^${name}`) })

/** Opens the picker, picks the agent on its rail and closes it with Esc. */
async function chooseAgent(name: string) {
  await userEvent.click(screen.getByRole('button', { name: /^Agent, model and reasoning/ }))
  await userEvent.click(agentTab(name))
  await userEvent.keyboard('{Escape}')
}
const box = () => screen.getByRole('textbox', { name: /^Message / })
const startButton = () => screen.getByRole('button', { name: 'Send message' })
const branchChip = () => screen.getByRole('button', { name: /^Branch(?! unavailable)/ })
/** Turns the branch menu's Own worktree switch on or off, and closes the menu. */
async function chooseMode(name: 'This folder' | 'New worktree') {
  await userEvent.click(branchChip())
  const own = within(await lastPopup()).getByRole('switch', { name: 'Own worktree' })
  if ((own.getAttribute('aria-checked') === 'true') !== (name === 'New worktree')) await userEvent.click(own)
  await userEvent.keyboard('{Escape}')
}
/** Whether the branch menu's Own worktree switch is on, as the Work in row it stands for. */
async function workingIn(): Promise<string> {
  await userEvent.click(branchChip())
  const on = within(await lastPopup()).getByRole('switch', { name: 'Own worktree' }).getAttribute('aria-checked') === 'true'
  await userEvent.keyboard('{Escape}')
  return on ? 'New worktree' : 'This folder'
}
const worktree = () => chooseMode('New worktree')
const folderMode = () => chooseMode('This folder')

beforeEach(() => {
  host.installed = ['claude', 'codex', 'gemini']
  host.branches = { current: 'dev', branches: [{ name: 'dev', current: true, when: 10 }, { name: 'feature/refunds', current: false, when: 20 }], worktrees: [{ path: '/dev/growth', branch: 'dev', main: true, when: 10 }] }
  host.openAgentDocs.mockClear()
  host.sync = { branch: 'dev', upstream: 'origin/dev', behind: 0, ahead: 0, dirty: false, fetched: false }
  host.syncCalls = []
  host.hold = null
  host.pull.mockClear()
  host.pull.mockResolvedValue(undefined)
  window.localStorage.clear()
  discardDraft()
})

describe('the New session draft', () => {

  it('swaps the project from the list under its token, which is searchable', async () => {
    dialog()
    await userEvent.click(await screen.findByRole('button', { name: folderName('growth') }))
    const list = await lastPopup()
    await userEvent.type(within(list).getByRole('textbox', { name: /^Find a project/ }), 'api')
    expect(within(list).queryByRole('radio', { name: /^growth/ })).not.toBeInTheDocument()
    await userEvent.click(within(list).getByRole('radio', { name: /^api/ }))
    await pickedProject('api')
  })

  it('opens a pasted path as the folder when there is no project yet', async () => {
    dialog(undefined, { projects: [] })
    await userEvent.type(box(), 'hello')
    expect(startButton()).toBeDisabled()
    await userEvent.click(screen.getByRole('button', { name: folderName('Choose a project') }))
    await userEvent.type(screen.getByRole('textbox', { name: /^Find a project/ }), '/srv/new-app')
    await userEvent.click(screen.getByRole('radio', { name: 'Use /srv/new-app' }))
    await pickedProject('new-app')
    expect(startButton()).toBeEnabled()
  })

  it('opens the clone window on its link view or on the account\'s repositories, and takes the folder it answers with', async () => {
    const cloner = fakeCloner()
    cloner.open.mockResolvedValueOnce('/dev/widgets').mockResolvedValueOnce(null)
    dialog(undefined, { cloner })
    await userEvent.click(await screen.findByRole('button', { name: folderName('growth') }))
    await userEvent.click(within(await lastPopup()).getByRole('button', { name: 'Clone from link…' }))
    expect(cloner.open).toHaveBeenCalledWith({ start: 'link' })
    await pickedProject('widgets')
    await userEvent.click(screen.getByRole('button', { name: folderName('widgets') }))
    await userEvent.click(within(await lastPopup()).getByRole('button', { name: 'My GitHub repos…' }))
    expect(cloner.open).toHaveBeenLastCalledWith({ start: 'repos' })
    await pickedProject('widgets')
  })

  it('opens on the agent a seed asks for, over the last one used', async () => {
    dialog(undefined, { seed: { folder: '/dev/growth', message: '', agent: 'codex' } })
    expect(await screen.findByRole('button', { name: /^Agent, model and reasoning: Codex/ })).toBeInTheDocument()
  })

  it('makes a pasted GitHub link the top row, Clone owner/name to the default folder, and clones it in place', async () => {
    const cloner = fakeCloner()
    dialog(undefined, { cloner })
    await userEvent.click(await screen.findByRole('button', { name: folderName('growth') }))
    await userEvent.type(screen.getByRole('textbox', { name: 'Find a project, or paste a GitHub link' }), 'https://github.com/octo/widgets/tree/main?tab=1')
    const rows = within(await lastPopup()).getAllByRole('radio')
    expect(rows[0]).toHaveTextContent('Clone octo/widgets to ~/Projects/widgets')
    await userEvent.click(rows[0] as HTMLElement)
    expect(cloner.run).toHaveBeenCalledWith('https://github.com/octo/widgets.git', '~/Projects')
    await pickedProject('widgets')
    expect(cloner.remember).toHaveBeenCalledWith('~/Projects')
  })

  it('never carries a pasted user name or token: the row refuses it and nothing is cloned', async () => {
    const cloner = fakeCloner()
    dialog(undefined, { cloner })
    await userEvent.click(await screen.findByRole('button', { name: folderName('growth') }))
    await userEvent.type(screen.getByRole('textbox', { name: /^Find a project/ }), 'https://me:ghp_secret@github.com/octo/widgets.git')
    const row = within(await lastPopup()).getAllByRole('radio')[0] as HTMLElement
    expect(row).toHaveTextContent('Remove the user name and password from that link first')
    await userEvent.click(row)
    expect(cloner.run).not.toHaveBeenCalled()
  })

  it('offers Use it and Pick another folder when the folder is already there', async () => {
    const cloner = fakeCloner()
    cloner.run.mockRejectedValue(new Error('/home/me/Projects/widgets is already there'))
    dialog(undefined, { cloner })
    await userEvent.click(await screen.findByRole('button', { name: folderName('growth') }))
    await userEvent.type(screen.getByRole('textbox', { name: /^Find a project/ }), 'octo/widgets')
    await userEvent.click(within(await lastPopup()).getAllByRole('radio')[0] as HTMLElement)
    expect(await screen.findByText('There is already a folder called widgets there. Use it, or pick another folder.')).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Pick another folder' })).toBeInTheDocument()
    await userEvent.click(screen.getByRole('button', { name: 'Use it' }))
    await pickedProject('widgets')
  })

  it('keeps the draft in sight and its text while the folder picker is open, and takes the folder it chose', async () => {
    let choose: (picked: PickedFolder | null) => void = () => undefined
    const pickFolder = vi.fn(() => new Promise<PickedFolder | null>((resolve) => { choose = resolve }))
    dialog(undefined, { pickFolder })
    await userEvent.type(await screen.findByRole('textbox', { name: /^Message / }), 'keep this')
    await userEvent.click(screen.getByRole('button', { name: folderName('growth') }))
    await userEvent.click(within(await lastPopup()).getByRole('button', { name: 'Open folder…' }))
    expect(pickFolder).toHaveBeenCalledWith(0)
    expect(screen.getByRole('region', { name: 'New session' })).toBeInTheDocument()
    choose({ machine: 0, folder: '/home/me/code/widgets' })
    await pickedProject('widgets')
    expect(box()).toHaveValue('keep this')
  })

  it('moves to another machine when the picker chose a folder there', async () => {
    const onOtherMachine = vi.fn()
    const pickFolder = vi.fn(() => Promise.resolve({ machine: 2, folder: '/srv/app' }))
    dialog(undefined, { pickFolder, onOtherMachine })
    await userEvent.click(await screen.findByRole('button', { name: folderName('growth') }))
    await userEvent.click(within(await lastPopup()).getByRole('button', { name: 'Open folder…' }))
    await waitFor(() => { expect(onOtherMachine).toHaveBeenCalledWith(2) })
  })

  it('works in the checkout by default, so it starts the agent ahead; a worktree stops that, and so does leaving', async () => {
    const onWarm = vi.fn()
    const { unmount } = dialog(undefined, { onWarm })
    await ready()
    await waitFor(() => { expect(onWarm).toHaveBeenLastCalledWith({ folder: '/dev/growth', agent: 'claude', model: 'default', reasoning: 'medium', mode: 'default', bypass: false }) })
    await worktree()
    await waitFor(() => { expect(onWarm).toHaveBeenLastCalledWith(null) })
    unmount()
    expect(onWarm).toHaveBeenLastCalledWith(null)
  })

  it('starts another agent picked from Other agents over ACP, and offers that only where it can run', async () => {
    const onStart = vi.fn<(request: NewChatRequest) => Promise<void>>().mockResolvedValue(undefined)
    const { unmount } = dialog(onStart)
    await ready()
    expect(screen.queryByRole('button', { name: 'Other agents…' })).not.toBeInTheDocument()
    unmount()

    dialog(onStart, { otherAgents: true })
    await ready()
    await userEvent.click(screen.getByRole('button', { name: 'Other agents…' }))
    await userEvent.click(await screen.findByRole('button', { name: 'Use OpenCode' }))
    expect(screen.getByRole('status')).toHaveTextContent('This session starts OpenCode over ACP')
    await userEvent.type(box(), 'hello')
    await userEvent.click(startButton())

    await waitFor(() => { expect(onStart).toHaveBeenCalled() })
    expect(onStart.mock.calls[0]?.[0]).toMatchObject({ acp: 'opencode', message: 'hello' })
  })

  it('puts the agents that are ready to run over ACP on the picker\'s rail, and picks one from there', async () => {
    dialog(undefined, { otherAgents: true })
    await ready()
    await userEvent.click(screen.getByRole('button', { name: /^Agent, model and reasoning/ }))
    await userEvent.click(await screen.findByRole('tab', { name: 'OpenCode' }))
    expect(screen.getByRole('status')).toHaveTextContent('This session starts OpenCode over ACP')
    // A built-in agent's mark takes the session back.
    await userEvent.click(agentTab('Claude'))
    expect(screen.queryByRole('status')).toBeNull()
  })

  it('starts in the folder on its branch, with no new branch, when no other chat is on it', async () => {
    const onStart = vi.fn<(request: NewChatRequest) => Promise<void>>().mockResolvedValue(undefined)
    dialog(onStart)
    await ready()
    await userEvent.type(box(), 'hello')
    await userEvent.click(startButton())
    await waitFor(() => { expect(onStart).toHaveBeenCalled() })
    expect(onStart.mock.calls[0]?.[0]).toMatchObject({ branch: null, message: 'hello', machine: 0 })
  })

  it('gives the session a worktree of its own when another chat works on that branch here, and says why', async () => {
    const onStart = vi.fn<(request: NewChatRequest) => Promise<void>>().mockResolvedValue(undefined)
    dialog(onStart, { busy: DEV_BUSY })
    await ready()
    expect(await workingIn()).toBe('New worktree')
    expect(screen.getByText('Fix login is already on dev here, so this session gets its own worktree. Your checkout stays untouched.')).toBeInTheDocument()
    await userEvent.type(box(), 'hello')
    await userEvent.click(startButton())
    await waitFor(() => { expect(onStart).toHaveBeenCalled() })
    expect(onStart.mock.calls[0]?.[0].branch).toMatchObject({ create: true, worktree: true, name: 'hello' })
  })

  it('starts a new worktree off a branch that is open in another folder, as a copy of it on a branch of its own', async () => {
    host.branches = { current: 'feat/x', branches: [{ name: 'feat/x', current: true, when: 10 }, { name: 'dev', current: false, when: 20 }], worktrees: [{ path: '/dev/growth', branch: 'feat/x', main: true, when: 10 }, { path: '/dev/growth-dev', branch: 'dev', main: false, when: 20 }] }
    const onStart = vi.fn<(request: NewChatRequest) => Promise<void>>().mockResolvedValue(undefined)
    dialog(onStart)
    await ready()
    await userEvent.click(branchChip())
    const dev = await within(await lastPopup()).findByRole('radio', { name: /^dev/ })
    expect(dev).toHaveTextContent('open elsewhere: a new worktree off it')
    expect(dev).toBeEnabled()
    await userEvent.click(dev)
    await userEvent.type(box(), 'hello')
    expect(screen.queryByText('A copy of dev on its own branch, hello. Your checkout stays untouched.')).not.toBeNull()
    await userEvent.click(startButton())
    await waitFor(() => { expect(onStart).toHaveBeenCalled() })
    expect(onStart.mock.calls[0]?.[0].branch).toEqual({ name: 'hello', create: true, worktree: true, base: 'dev' })
  })

  it('lets Work in put a busy branch back to the folder as it is', async () => {
    const onStart = vi.fn<(request: NewChatRequest) => Promise<void>>().mockResolvedValue(undefined)
    dialog(onStart, { busy: DEV_BUSY })
    await ready()
    await folderMode()
    expect(await workingIn()).toBe('This folder')
    await userEvent.type(box(), 'hello')
    await userEvent.click(startButton())
    await waitFor(() => { expect(onStart).toHaveBeenCalled() })
    expect(onStart.mock.calls[0]?.[0].branch).toBeNull()
  })

  it('starts on a branch typed into the branch list, made from where the checkout is', async () => {
    const onStart = vi.fn<(request: NewChatRequest) => Promise<void>>().mockResolvedValue(undefined)
    dialog(onStart)
    await userEvent.click(await screen.findByRole('button', { name: 'Branch dev: dev' }))
    await userEvent.type(await screen.findByRole('textbox', { name: 'Find or switch branch' }), 'my-own')
    await userEvent.click(screen.getByRole('radio', { name: 'Create branch “my-own”' }))
    expect(screen.getByRole('button', { name: 'Branch my-own: my-own' })).toBeInTheDocument()
    await userEvent.type(box(), 'Fix the login bug')
    await userEvent.click(startButton())
    await waitFor(() => { expect(onStart.mock.calls[0]?.[0].branch).toEqual({ name: 'my-own', create: true, worktree: false }) })
  })

  it('picks another branch from the branch menu, kept for the start: git is not touched before it', async () => {
    const onStart = vi.fn<(request: NewChatRequest) => Promise<void>>().mockResolvedValue(undefined)
    dialog(onStart)
    await userEvent.click(await screen.findByRole('button', { name: 'Branch dev: dev' }))
    await userEvent.click(await screen.findByRole('radio', { name: /^feature\/refunds/ }))
    expect(screen.getByRole('button', { name: 'Branch feature/refunds: feature/refunds' })).toBeInTheDocument()
    await userEvent.type(box(), 'hello')
    await userEvent.click(startButton())
    await waitFor(() => { expect(onStart.mock.calls[0]?.[0].branch).toEqual({ name: 'feature/refunds', create: false, worktree: false }) })
  })

  it('opens with Own worktree on when its seed asks for a worktree, as a project\'s New worktree does', async () => {
    dialog(undefined, { seed: { folder: '/dev/growth', message: '', worktree: true } })
    await ready()
    expect(await workingIn()).toBe('New worktree')
  })

  it('shows the permission mode as the small control and changes it for this session from its menu', async () => {
    const onStart = vi.fn<(request: NewChatRequest) => Promise<void>>().mockResolvedValue(undefined)
    dialog(onStart, { bypassOff: [] })
    await ready()
    const mode = screen.getByRole('button', { name: 'Permission mode: Bypass permissions. Pick another.' })
    expect(mode).toHaveClass('is-danger')
    // Off the agent's usual mode the shield has the mode's name beside it; on it, the shield alone.
    expect(mode.textContent).not.toBe('')
    await userEvent.click(mode)
    await userEvent.click(await screen.findByRole('menuitemradio', { name: /^Ask before edits/ }))
    const usual = screen.getByRole('button', { name: 'Permission mode: Ask before edits. Pick another.' })
    expect(usual).not.toHaveClass('is-danger')
    expect(usual.textContent).toBe('')
    await userEvent.type(box(), 'hello')
    await userEvent.click(startButton())
    await waitFor(() => { expect(onStart).toHaveBeenCalledWith(expect.objectContaining({ agent: 'claude', mode: 'default', bypass: false })) })
  })

  it('starts on Enter and keeps Shift+Enter as a new line', async () => {
    const onStart = vi.fn<(request: NewChatRequest) => Promise<void>>().mockResolvedValue(undefined)
    dialog(onStart)
    await ready()
    await userEvent.type(box(), 'one{Shift>}{Enter}{/Shift}two')
    expect(box()).toHaveValue('one\ntwo')
    expect(onStart).not.toHaveBeenCalled()
    await userEvent.keyboard('{Enter}')
    await waitFor(() => { expect(onStart).toHaveBeenCalledTimes(1) })
    expect(onStart.mock.calls[0]?.[0].message).toBe('one\ntwo')
  })

  it('opens on the agent it was last started with', async () => {
    const onStart = vi.fn<(request: NewChatRequest) => Promise<void>>().mockResolvedValue(undefined)
    const first = dialog(onStart)
    await ready()
    await chooseAgent('Codex')
    await userEvent.type(box(), 'hello')
    await userEvent.click(startButton())
    await waitFor(() => { expect(onStart).toHaveBeenCalled() })
    first.unmount()
    dialog()
    expect(screen.getByRole('button', { name: /^Agent, model and reasoning: Codex/ })).toBeInTheDocument()
  })

  it('lists a machine that is down with the reason, will not pick it, and will not start on it', async () => {
    const machines = [{ machine: 0, label: 'This computer', local: true }, { machine: 2, label: 'Shipyard', local: false, down: 'ssh: connection refused' }]
    const onOtherMachine = vi.fn()
    dialog(undefined, { machines, onOtherMachine })
    await userEvent.click(screen.getByRole('button', { name: 'Machine: This computer' }))
    const list = await lastPopup()
    const row = within(list).getByRole('radio', { name: /^Shipyard/ })
    expect(row).toHaveTextContent('ssh: connection refused')
    expect(row).toHaveTextContent('not reachable')
    await userEvent.click(row)
    expect(onOtherMachine).not.toHaveBeenCalled()
  })

  it('says why the machine it opened on is down, from its chip and under the boxes, and keeps Start off', async () => {
    const machines = [{ machine: 0, label: 'This computer', local: true, down: 'the service is not running' }]
    dialog(undefined, { machines })
    await ready()
    expect(screen.getByRole('button', { name: 'Machine: This computer, not reachable' })).toBeInTheDocument()
    expect(screen.getByRole('alert')).toHaveTextContent('This computer is not reachable: the service is not running')
    await userEvent.type(box(), 'hello')
    expect(startButton()).toBeDisabled()
  })



  it('gives each agent back the model and effort it was left at', async () => {
    dialog()
    await userEvent.click(screen.getByRole('button', { name: /^Agent, model and reasoning/ }))
    await userEvent.click(level('Max'))
    await userEvent.click(agentTab('Codex'))
    expect(screen.getByRole('button', { name: /^Agent, model and reasoning: Codex · .* · Medium/ })).toBeInTheDocument()
    await userEvent.click(agentTab('Claude'))
    expect(screen.getByRole('button', { name: /^Agent, model and reasoning: Claude · .* · Max/ })).toBeInTheDocument()
  })

  it('offers only the installed agents on the rail, and sends a draft that opened on one that is not to its setup page', async () => {
    host.installed = ['claude']
    dialog(undefined, { defaultAgent: 'codex' })
    await pickedProject('growth')
    await userEvent.click(screen.getByRole('button', { name: /^Agent, model and reasoning/ }))
    // The draft's own agent stays on the rail; one that is neither installed nor picked is not offered.
    await waitFor(() => { expect(screen.queryByRole('tab', { name: 'Gemini' })).toBeNull() })
    expect(agentTab('Codex')).toHaveAttribute('aria-selected', 'true')
    expect(agentTab('Claude')).toBeInTheDocument()
    await userEvent.keyboard('{Escape}')
    expect(await screen.findByText(/Codex is not installed on this computer/)).toBeInTheDocument()
    await userEvent.type(box(), 'hello')
    expect(startButton()).toBeDisabled()
    await userEvent.click(screen.getByRole('button', { name: 'set it up' }))
    expect(host.openAgentDocs).toHaveBeenCalledWith('codex')
  })

  it('starts Claude in Bypass permissions by default', async () => {
    const onStart = vi.fn(() => Promise.resolve())
    dialog(onStart, { bypassOff: [] })
    await pickedProject('growth')
    await userEvent.type(box(), 'hello')
    await userEvent.click(startButton())
    await waitFor(() => { expect(onStart).toHaveBeenCalledWith(expect.objectContaining({ agent: 'claude', mode: 'bypassPermissions' })) })
  })

  it('keeps Claude on its usual mode while its Bypass Permissions is off', async () => {
    const onStart = vi.fn(() => Promise.resolve())
    dialog(onStart, { bypassOff: ['claude'] })
    await pickedProject('growth')
    await userEvent.type(box(), 'hello')
    await userEvent.click(startButton())
    await waitFor(() => { expect(onStart).toHaveBeenCalledWith(expect.objectContaining({ agent: 'claude', mode: 'default' })) })
  })

  it('sends no mode of its own for a Codex chat while its Bypass Permissions is on: its flag already gives full access', async () => {
    const onStart = vi.fn(() => Promise.resolve())
    dialog(onStart, { defaultAgent: 'codex', bypassOff: [] })
    await pickedProject('growth')
    await userEvent.type(box(), 'hello')
    await userEvent.click(startButton())
    await waitFor(() => { expect(onStart).toHaveBeenCalledWith(expect.objectContaining({ agent: 'codex', mode: 'default' })) })
  })
})

describe('the New session draft opened from a full chat', () => {
  it('opens on that chat\'s folder with the summary as the first message, ready to edit', async () => {
    dialog(undefined, { seed: { folder: '/dev/api', message: 'This continues an earlier chat' } })
    await pickedProject('api')
    expect(box()).toHaveValue('This continues an earlier chat')
  })
})

describe('starting a session and going on writing', () => {
  type Start = (request: NewChatRequest, options?: { background?: boolean }) => Promise<void>

  it('starts the chat on Ctrl+Enter from the message box', async () => {
    const onStart = vi.fn<Start>(() => new Promise(() => undefined))
    dialog(onStart)
    await ready()
    await userEvent.type(box(), 'open it')
    await userEvent.keyboard('{Control>}{Enter}{/Control}')
    expect(onStart).toHaveBeenCalledTimes(1)
    expect(onStart.mock.calls[0]).toHaveLength(1)
    expect(box()).toHaveValue('')
    expect(screen.getByLabelText('Sending')).toHaveTextContent('open it')
    expect(screen.getByRole('button', { name: 'Claude is working' })).toBeDisabled()
  })

  it('starts the chat in the background on Ctrl+Shift+Enter, and empties the box with every other choice kept', async () => {
    const onStart = vi.fn<Start>().mockResolvedValue(undefined)
    dialog(onStart)
    await ready()
    await chooseAgent('Codex')
    await userEvent.type(box(), 'first task')
    await userEvent.keyboard('{Control>}{Shift>}{Enter}{/Shift}{/Control}')

    expect(onStart).toHaveBeenCalledWith(expect.objectContaining({ folder: '/dev/growth', message: 'first task', agent: 'codex' }), { background: true })
    expect(box()).toHaveValue('')
    await pickedProject('growth')
    expect(screen.getByRole('button', { name: /^Agent, model and reasoning: Codex/ })).toBeInTheDocument()
  })

  it('starts a second while the first is still starting, each in a worktree of its own', async () => {
    const onStart = vi.fn<Start>(() => new Promise(() => undefined))
    dialog(onStart)
    await ready()
    await worktree()
    await userEvent.type(box(), 'first task')
    await userEvent.keyboard('{Control>}{Shift>}{Enter}{/Shift}{/Control}')
    await userEvent.type(box(), 'second task')
    await userEvent.keyboard('{Meta>}{Shift>}{Enter}{/Shift}{/Meta}')

    expect(onStart.mock.calls.map(([request]) => request.message)).toEqual(['first task', 'second task'])
    const [first, second] = onStart.mock.calls.map(([request]) => request.branch)
    expect(first).toMatchObject({ create: true, worktree: true })
    expect(second).toMatchObject({ create: true, worktree: true })
    expect(second?.name).not.toBe(first?.name)
  })

  it('names a start that failed and puts its message back after what was typed since', async () => {
    let fail: (reason: Error) => void = () => undefined
    const onStart = vi.fn<Start>(() => new Promise((_, reject) => { fail = reject }))
    dialog(onStart)
    await ready()
    await userEvent.type(box(), 'fix the login')
    await userEvent.keyboard('{Control>}{Shift>}{Enter}{/Shift}{/Control}')
    await userEvent.type(box(), 'a new draft')
    fail(new Error('The worktree could not be made'))

    expect(await screen.findByRole('alert')).toHaveTextContent(/Could not start “fix the login”\s*The worktree could not be made/)
    expect(box()).toHaveValue('a new draft')
    await userEvent.click(screen.getByRole('button', { name: 'Put back “fix the login”' }))
    expect(box()).toHaveValue('a new draft\n\nfix the login')
    expect(screen.queryByText(/Could not start/)).not.toBeInTheDocument()
  })
})

describe('the New session draft on another machine', () => {
  const MACHINES = [{ machine: 0, label: 'This computer', local: true }, { machine: 2, label: 'Shipyard', local: false }]
  const folders = [{ folder: '/srv/app', name: 'app', color: 'teal', sessions: 3 }]
  function remote(onStart: (request: { machine: number; machineName: string; branch: unknown; folder: string; message: string }) => Promise<void>, onOtherMachine = vi.fn()) {
    return render(
      <NewChatPage machine={2} machines={MACHINES} projects={folders} defaultAgent="claude" pickFolder={null} onStart={onStart} onOtherMachine={onOtherMachine} onCancel={() => undefined} />,
      { container: windowRoot() },
    )
  }

  it('lists that machine\'s projects and starts there with no branch', async () => {
    const onStart = vi.fn(() => Promise.resolve())
    remote(onStart)
    await pickedProject('app')
    expect(screen.getByRole('button', { name: 'Machine: Shipyard' })).toBeInTheDocument()
    await userEvent.click(screen.getByRole('button', { name: 'Branch: not read here' }))
    expect(within(await lastPopup()).getByText(/Shipyard's branches are not read from here, so the session starts on what is checked out there/)).toBeInTheDocument()
    await userEvent.keyboard('{Escape}')
    await userEvent.type(box(), 'hello')
    await userEvent.click(startButton())
    expect(onStart).toHaveBeenCalledWith(expect.objectContaining({ machine: 2, machineName: 'Shipyard', folder: '/srv/app', message: 'hello', branch: null }))
  })

  it('can start in a new worktree made on that machine, on a new branch, and never the same name twice', async () => {
    const onStart = vi.fn<(request: { branch: unknown }) => Promise<void>>(() => Promise.resolve())
    remote(onStart)
    await pickedProject('app')
    await worktree()
    await userEvent.type(box(), 'hello')
    await userEvent.click(startButton())
    await waitFor(() => { expect(onStart).toHaveBeenCalledTimes(1) })
    expect(onStart).toHaveBeenCalledWith(expect.objectContaining({ machine: 2, folder: '/srv/app', branch: { name: 'hello', create: true, worktree: true } }))
    await userEvent.type(box(), 'hello')
    await userEvent.click(startButton())
    await waitFor(() => { expect(onStart).toHaveBeenCalledTimes(2) })
    const names = onStart.mock.calls.map(([request]) => (request.branch as { name: string }).name)
    expect(names[0]).not.toBe(names[1])
  })

  it('offers the model and effort on the model button, and starts with what was picked', async () => {
    const onStart = vi.fn(() => Promise.resolve())
    remote(onStart)
    await pickedProject('app')
    await userEvent.click(screen.getByRole('button', { name: /^Agent, / }))
    await userEvent.click(within(screen.getByRole('radiogroup', { name: 'Model' })).getByRole('radio', { name: /Opus/ }))
    await userEvent.click(level('High'))
    await userEvent.keyboard('{Escape}')
    await userEvent.type(box(), 'hello')
    await userEvent.click(startButton())
    expect(onStart).toHaveBeenCalledWith(expect.objectContaining({ machine: 2, model: 'opus', reasoning: 'high' }))
  })

  it('offers this computer in the machine list', async () => {
    const onOtherMachine = vi.fn()
    remote(() => Promise.resolve(), onOtherMachine)
    await userEvent.click(await screen.findByRole('button', { name: 'Machine: Shipyard' }))
    const list = await lastPopup()
    expect(within(list).getByRole('radio', { name: /^Shipyard/ })).toBeChecked()
    await userEvent.click(within(list).getByRole('radio', { name: /^This computer/ }))
    expect(onOtherMachine).toHaveBeenCalledWith(0)
  })
})

/** The window's clone for the dialog, with the machine's usual destination. */
function fakeCloner(parent = '~/Projects') {
  return {
    parent,
    run: vi.fn<(address: string, into: string) => Promise<string>>((_address, into) => Promise.resolve(`${into}/widgets`)),
    remember: vi.fn(),
    open: vi.fn<RepoCloner['open']>().mockResolvedValue(null),
    onOpenGitHubSettings: vi.fn(),
  }
}

describe('the New session draft as a chat that has not been sent', () => {
  it('empties the box and shows the message as the chat will while the start runs, then puts it back if it fails', async () => {
    let fail: (reason: Error) => void = () => undefined
    const onStart = vi.fn(() => new Promise<void>((_, reject) => { fail = reject }))
    dialog(onStart)
    await pickedProject('growth')
    await userEvent.type(box(), 'fix the build{Enter}')
    const view = screen.getByRole('region', { name: 'New session' })
    expect(box()).toHaveValue('')
    expect(within(view).getByText('Thinking')).toBeInTheDocument()
    expect(within(view.querySelector<HTMLElement>('.mx-chat-scroller') as HTMLElement).getByLabelText('Sending')).toHaveTextContent('fix the build')
    fail(new Error('no daemon'))
    await waitFor(() => { expect(screen.queryByLabelText('Sending')).not.toBeInTheDocument() })
    expect(box()).toHaveValue('fix the build')
    expect(parkedDraft()).toBe('fix the build')
  })

  it('keeps the same view mounted from the first key to the start', async () => {
    dialog()
    await pickedProject('growth')
    const view = screen.getByRole('region', { name: 'New session' })
    await userEvent.type(box(), 'hello{Enter}')
    expect(screen.getByRole('region', { name: 'New session' })).toBe(view)
  })

  it('keeps its text when it is left and comes back, and drops it on Esc; an empty draft is never kept', async () => {
    const first = dialog()
    await pickedProject('growth')
    await userEvent.type(box(), 'half a thought')
    first.unmount()
    expect(parkedDraft()).toBe('half a thought')
    const second = dialog()
    expect(box()).toHaveValue('half a thought')
    await userEvent.type(box(), '{Escape}')
    expect(parkedDraft()).toBe('')
    second.unmount()
    dialog()
    expect(box()).toHaveValue('')
    await userEvent.type(box(), '   ')
    expect(parkedDraft()).toBe('')
  })

  it('starts the home draft on Ctrl+Shift+Enter as a plain start: there is no session to stay on', async () => {
    const onStart = vi.fn<(request: NewChatRequest) => Promise<void>>().mockResolvedValue(undefined)
    render(<NewChatPage machine={0} machines={HERE} projects={PROJECTS} defaultAgent="claude" bypassOff={ALL_OFF} pickFolder={null} onStart={onStart} onOtherMachine={() => undefined} />, { container: windowRoot() })
    await pickedProject('growth')
    await userEvent.type(box(), 'go')
    await userEvent.keyboard('{Control>}{Shift>}{Enter}{/Shift}{/Control}')
    await waitFor(() => { expect(onStart).toHaveBeenCalledWith(expect.objectContaining({ message: 'go' })) })
  })
})

describe('the empty draft\'s question and where it runs', () => {
  it('names a renamed machine by its nickname in the chip and the list, and starts on its real name', async () => {
    const onStart = vi.fn<(request: NewChatRequest) => Promise<void>>().mockResolvedValue(undefined)
    const machines = [{ machine: 0, label: 'This computer', local: true }, { machine: 2, label: 'kingdom', name: 'server-15', local: false }]
    render(<NewChatPage machine={2} machines={machines} projects={[{ folder: '/srv/app', name: 'app', color: 'teal', sessions: 1 }]} defaultAgent="claude" bypassOff={ALL_OFF} pickFolder={null} onStart={onStart} onOtherMachine={() => undefined} />, { container: windowRoot() })
    await userEvent.click(screen.getByRole('button', { name: /^Runs on: kingdom/ }))
    const list = await lastPopup()
    expect(within(list).getByRole('radio', { name: /^kingdom/ })).toBeChecked()
    expect(within(list).queryByText('The session runs here')).not.toBeInTheDocument()
    expect(document.body).not.toHaveTextContent('server-15')
    await userEvent.keyboard('{Escape}')
    await userEvent.type(box(), 'go')
    await userEvent.keyboard('{Control>}{Enter}{/Control}')
    await waitFor(() => { expect(onStart).toHaveBeenCalledWith(expect.objectContaining({ machine: 2, machineName: 'server-15' })) })
  })

  it('asks about the project, and starts without one in the start folder', async () => {
    const onStart = vi.fn<(request: NewChatRequest) => Promise<void>>().mockResolvedValue(undefined)
    render(<NewChatPage machine={0} machines={HERE} projects={PROJECTS} defaultAgent="claude" bypassOff={ALL_OFF} pickFolder={null} onStart={onStart} onOtherMachine={() => undefined} looseFolder="/home/me" />, { container: windowRoot() })
    expect(screen.getByRole('heading', { name: 'What should we build in growth?' })).toBeInTheDocument()
    expect(screen.getByRole('button', { name: /^Runs on: This computer/ })).toBeInTheDocument()
    await userEvent.click(screen.getByRole('button', { name: 'or start without a project' }))
    expect(screen.getByRole('heading', { name: 'What are we building today?' })).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'or start without a project' })).not.toBeInTheDocument()
    await userEvent.type(box(), 'go')
    await userEvent.keyboard('{Control>}{Enter}{/Control}')
    await waitFor(() => { expect(onStart).toHaveBeenCalledWith(expect.objectContaining({ folder: '/home/me', message: 'go' })) })
  })

  it('offers a chat with no terminal only the modes it can start in', async () => {
    dialog(undefined, { otherAgents: true })
    await ready()
    await userEvent.click(screen.getByRole('button', { name: 'Permission mode: Ask before edits. Pick another.' }))
    expect(await screen.findByRole('menuitemradio', { name: /Plan/ })).toBeInTheDocument()
    expect(screen.queryByRole('menuitemradio', { name: /Accept edits|Auto/ })).not.toBeInTheDocument()
  })

  it('opens in the start folder as No project in the agent\'s usual mode while Bypass Permissions is on, and the shield can still pick it', async () => {
    const onStart = vi.fn<(request: NewChatRequest) => Promise<void>>().mockResolvedValue(undefined)
    render(<NewChatPage machine={0} machines={HERE} projects={[]} defaultAgent="claude" bypassOff={[]} pickFolder={null} onStart={onStart} onOtherMachine={() => undefined} seed={{ folder: '/home/me', message: '' }} looseFolder="/home/me" />, { container: windowRoot() })
    expect(screen.getByRole('heading', { name: 'What are we building today?' })).toBeInTheDocument()
    expect(screen.getByRole('button', { name: /No project/ })).toBeInTheDocument()
    const mode = screen.getByRole('button', { name: 'Permission mode: Ask before edits. Pick another.' })
    expect(mode).not.toHaveClass('is-danger')
    await userEvent.click(mode)
    await userEvent.click(await screen.findByRole('menuitemradio', { name: /^Bypass permissions/ }))
    expect(screen.getByRole('button', { name: 'Permission mode: Bypass permissions. Pick another.' })).toHaveClass('is-danger')
    await userEvent.type(box(), 'go')
    await userEvent.keyboard('{Control>}{Enter}{/Control}')
    await waitFor(() => { expect(onStart).toHaveBeenCalledWith(expect.objectContaining({ folder: '/home/me', mode: 'bypassPermissions', bypass: true })) })
  })

  it('says why a start folder outside git has no branch or worktree', async () => {
    host.branches = null
    host.sync = null
    render(<NewChatPage machine={0} machines={HERE} projects={[]} defaultAgent="claude" bypassOff={ALL_OFF} pickFolder={null} onStart={() => Promise.resolve()} onOtherMachine={() => undefined} seed={{ folder: '/home/me', message: '' }} looseFolder="/home/me" />, { container: windowRoot() })
    const chip = await screen.findByRole('button', { name: 'Branch unavailable: no git repo' })
    expect(chip).toHaveAttribute('title', 'The start folder, /home/me, is not a git repository, so this session has no branch or worktree. Pick a project to work on a branch.')
  })

  it('leaves Bypass permissions for the usual mode on moving from a project to the start folder', async () => {
    const onStart = vi.fn<(request: NewChatRequest) => Promise<void>>().mockResolvedValue(undefined)
    render(<NewChatPage machine={0} machines={HERE} projects={PROJECTS} defaultAgent="claude" bypassOff={[]} pickFolder={null} onStart={onStart} onOtherMachine={() => undefined} looseFolder="/home/me" />, { container: windowRoot() })
    expect(screen.getByRole('button', { name: 'Permission mode: Bypass permissions. Pick another.' })).toBeInTheDocument()
    await userEvent.click(screen.getByRole('button', { name: 'or start without a project' }))
    expect(screen.getByRole('button', { name: 'Permission mode: Ask before edits. Pick another.' })).toBeInTheDocument()
    await userEvent.type(box(), 'go')
    await userEvent.keyboard('{Control>}{Enter}{/Control}')
    await waitFor(() => { expect(onStart).toHaveBeenCalledWith(expect.objectContaining({ folder: '/home/me', mode: 'default', bypass: false })) })
  })
})

describe('starting from a checkout: sync with origin, branch names and worktree failures', () => {
  const openBranches = async () => {
    await userEvent.click(await screen.findByRole('button', { name: /^Branch(?! unavailable)/ }))
    return lastPopup()
  }

  it('asks origin once when it opens', async () => {
    dialog()
    await ready()
    await waitFor(() => { expect(host.syncCalls.filter(Boolean)).toHaveLength(1) })
  })



  it('shows who has a branch in use', async () => {
    host.sync = { branch: 'dev', upstream: 'origin/dev', behind: 3, ahead: 0, dirty: false, fetched: false }
    dialog(undefined, { busy: DEV_BUSY })
    const list = await openBranches()
    const row = await within(list).findByRole('radio', { name: /^dev/ })
    expect(row).toHaveTextContent('in use')
    expect(row).toHaveTextContent('In use by \u201cFix login\u201d')
    expect(within(list).getByRole('radio', { name: /^feature\/refunds/ })).not.toHaveTextContent('in use')
  })

  it('offers Update first when the checkout is behind origin, and says when it is done', async () => {
    host.sync = { branch: 'dev', upstream: 'origin/dev', behind: 2, ahead: 0, dirty: false, fetched: false }
    let finish: () => void = () => undefined
    host.pull.mockImplementation(() => new Promise<void>((resolve) => { finish = resolve }))
    dialog()
    await ready()
    expect(await screen.findByText(/is 2 behind origin\./)).toHaveTextContent('dev is 2 behind origin.')
    await userEvent.click(screen.getByRole('button', { name: 'Update first' }))
    expect(host.pull).toHaveBeenCalledWith('/dev/growth')
    expect(await screen.findByText(/Updating/)).toBeInTheDocument()
    host.sync = { branch: 'dev', upstream: 'origin/dev', behind: 0, ahead: 0, dirty: false, fetched: false }
    finish()
    expect(await screen.findByText(/is up to date with origin\./)).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'Update first' })).not.toBeInTheDocument()
  })

  it('shows a refused update as the start\'s error line', async () => {
    host.sync = { branch: 'dev', upstream: 'origin/dev', behind: 2, ahead: 0, dirty: false, fetched: false }
    host.pull.mockRejectedValue('Not possible to fast-forward, aborting.')
    dialog()
    await ready()
    await userEvent.click(await screen.findByRole('button', { name: 'Update first' }))
    expect(await screen.findByText('Could not update dev')).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Update first' })).toBeInTheDocument()
  })

  it('offers a worktree instead of an update when it is behind and holds uncommitted changes', async () => {
    host.sync = { branch: 'dev', upstream: 'origin/dev', behind: 2, ahead: 0, dirty: true, fetched: false }
    dialog()
    await ready()
    expect(await screen.findByText(/has changes that aren't committed, so it can't be updated cleanly\./)).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'Update first' })).not.toBeInTheDocument()
    await userEvent.click(screen.getByRole('button', { name: 'Use a worktree' }))
    expect(await workingIn()).toBe('New worktree')
    expect(screen.queryByText(/behind origin/)).not.toBeInTheDocument()
  })

  it('explains a worktree folder that is already there, with Pick another branch that opens the branch list', async () => {
    const onStart = vi.fn<(request: NewChatRequest) => Promise<void>>().mockRejectedValue("fatal: '/srv/trees/quiet-otter' already exists")
    dialog(onStart)
    await ready()
    await worktree()
    await userEvent.type(box(), 'hello')
    await userEvent.click(startButton())
    const title = await screen.findByText(/^Could not make a worktree for branch hello/)
    expect(title).toBeInTheDocument()
    expect(screen.getByText('Its folder /srv/trees/quiet-otter is already there. Remove that folder, or pick another branch name.')).toBeInTheDocument()
    expect(screen.getByRole('button', { name: /Copy details/ })).toBeInTheDocument()
    await userEvent.click(screen.getByRole('button', { name: 'Pick another branch' }))
    expect(await screen.findByRole('textbox', { name: 'Find or switch branch' })).toBeInTheDocument()
  })
})

describe('a start whose page was left', () => {
  it('says that it failed, and keeps its message unless another is being written', async () => {
    const failed = vi.spyOn(toast, 'failed').mockReturnValue('1')
    let fail: (reason: Error) => void = () => undefined
    const first = dialog(vi.fn(() => new Promise<void>((_, reject) => { fail = reject })))
    await pickedProject('growth')
    await userEvent.type(box(), 'fix the build{Enter}')
    first.unmount()
    fail(new Error('no daemon'))
    await waitFor(() => { expect(failed).toHaveBeenCalledTimes(1) })
    expect(parkedDraft()).toBe('fix the build')

    const second = dialog(vi.fn(() => new Promise<void>((_, reject) => { fail = reject })))
    await userEvent.type(box(), '{Enter}')
    second.unmount()
    parkDraft('something newer')
    fail(new Error('no daemon'))
    await waitFor(() => { expect(failed).toHaveBeenCalledTimes(2) })
    expect(parkedDraft()).toBe('something newer')
    failed.mockRestore()
  })
})
