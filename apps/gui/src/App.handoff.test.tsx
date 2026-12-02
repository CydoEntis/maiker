import { LOCAL_MACHINE } from '@/api/machines'
import { act, cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import type { Conversation } from '@/data/preview'
import { Root } from './Root'
import { APP_NAME, DAEMON_NAME } from '@/brand'
import { FOUND_FOR_MS, OFFLINE_AFTER_MS } from './features/workspace/model/serviceState'

const daemon = vi.hoisted(() => ({
  connectAgent: vi.fn(() => Promise.resolve()),
  loadAgentModels: vi.fn(() => Promise.resolve([] as { id: string; label: string; blurb: string }[])),
  // Not a mock: a chat asks for its agent's commands as it opens, whatever a test resets.
  loadAgentCommands: () => Promise.resolve([] as { name: string; description: string; hint: string; aliases: string[] }[]),
  // The service is the app's own release: nothing to say and nothing to restart.
  loadDaemonUpdateStatus: () => Promise.resolve({ daemonVersion: null, behind: false, canRestart: false, sessionCount: 0, activeTurnCount: 0 }),
  restartStaleDaemon: () => Promise.resolve(),
  loadConversations: vi.fn<() => Promise<Conversation[]>>(),
  // The daemon numbers no list here and says no session left: a row a list misses is held.
  localListRevision: () => 0,
  daemonSaidRemoved: vi.fn<(id: string) => boolean>(() => false),
  daemonSaidEnded: vi.fn<(id: string) => boolean>(() => false),
  listenSessionsChanged: vi.fn(() => Promise.resolve(() => {})),
  defaultSessionFolder: vi.fn<() => Promise<string>>(),
  startShellSession: vi.fn<(folder: string) => Promise<void>>(),
  startAgentSession: vi.fn<(folder: string, agent: string, flags: readonly string[]) => Promise<void>>(),
  startAcpChat: vi.fn<(folder: string, agent: string) => Promise<{ id: number; generation: number }>>(),
  startChatSession: vi.fn<(folder: string, agent: string, branch: string | null, permissions: string) => Promise<{ id: number; generation: number }>>(),
  archiveConversationOnDaemon: vi.fn<(conversation: { id: string }, archived: boolean) => Promise<void>>(),
  closeSession: vi.fn<(conversation: { id: string }) => Promise<void>>(),
  renameConversationOnDaemon: vi.fn<(conversation: { id: string }, title: string) => Promise<void>>(),
  submitMessage: vi.fn<(conversation: { id: string; generation: number }, operation: number, text: string) => Promise<null>>(),
  markSeenOnDaemon: vi.fn<(conversation: { id: string }) => Promise<void>>(),
  loadDaemonRestartStatus: vi.fn(),
  restartMismatchedDaemon: vi.fn<(protocol: number) => Promise<void>>(),
  openDaemonLog: vi.fn<() => Promise<void>>(),
  agentsInstalled: vi.fn<() => Promise<string[]>>(() => Promise.resolve([])),
  sendTerminalInput: vi.fn<(conversation: { id: string; generation: number }, input: string | Uint8Array) => Promise<void>>(),
  answerHelpers: vi.fn<(conversation: { id: string }, choice: 'allow' | 'always' | 'no') => Promise<void>>(),
  answerSecret: vi.fn<(id: number, machine: number, value: string | null) => Promise<void>>(),
  prewarmAgentSession: vi.fn<(folder: string, agent: string, flags: readonly string[]) => Promise<boolean>>(() => Promise.resolve(true)),
  dropPrewarmedAgent: vi.fn<() => Promise<void>>(() => Promise.resolve()),
  loadMachines: vi.fn(() => Promise.resolve({ names: [], error: null })),
}))

vi.mock('@/api/daemon', () => ({
  ...daemon,
  isDesktop: () => true,
  terminalOf: (id: string) => {
    const match = /^t(\d+)$/.exec(id)
    return match?.[1] === undefined ? null : Number(match[1])
  },
}))

const terminal = vi.hoisted(() => ({
  pasted: [] as Array<[string, string]>,
  drop: { current: null as null | ((paths: string[], at: { x: number; y: number }) => void) },
}))

// The window follows other machines through the host; there are none here.
const alerts = vi.hoisted(() => ({ emit: null as ((attention: { machine: number; term: number; status: 'blocked' | 'done' }) => void) | null }))

vi.mock('@/api/machines', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/api/machines')>()),
  loadMachinesOverview: () => Promise.resolve([]),
  listenMachineState: () => Promise.resolve(() => undefined),
  listenMachineSessions: () => Promise.resolve(() => undefined),
  listenMachineError: () => Promise.resolve(() => undefined),
  listenMachineRemoved: () => Promise.resolve(() => undefined),
  listenMachineNotice: () => Promise.resolve(() => undefined),
  listenAttention: (onAttention: (attention: { machine: number; term: number; status: 'blocked' | 'done' }) => void) => {
    alerts.emit = onAttention
    return Promise.resolve(() => undefined)
  },
  listenMachineClipboard: () => Promise.resolve(() => undefined),
}))

vi.mock('@/features/terminal/useFileDrop', () => ({
  useFileDrop: (onDrop: (paths: string[], at: { x: number; y: number }) => void) => { terminal.drop.current = onDrop },
}))

vi.mock('./TerminalView', () => ({
  TerminalView: ({ conversation, label, focused, inputDisabled, onHandle }: { conversation: Conversation; label: string; focused: boolean; inputDisabled: boolean; onHandle?: (handle: { find: () => boolean; clearFind: () => void; focus: () => void; paste: (text: string) => void } | null) => void }) => (
    <div ref={() => { onHandle?.({ find: () => false, clearFind: () => {}, focus: () => {}, paste: (text) => { terminal.pasted.push([conversation.id, text]) } }) }} className="terminal-screen" role="region" aria-label={label} data-focused={String(focused)} data-input-disabled={String(inputDisabled)} tabIndex={0}>
      Pane {conversation.nativePane}
    </div>
  ),
}))

const HOME = '/home/casey'
/** About one frame: when the web view runs a glide's change. */
const GLIDE_FRAME_MS = 20

function term(pane: number, cwd: string, extra: Partial<Conversation> = {}): Conversation {
  return {
    id: `t${String(pane)}`,
    generation: 0,
    execution: 'Native',
    kind: 'terminal',
    title: `Shell ${String(pane)}`,
    project: 'project',
    folder: cwd,
    cwd,
    repo: null,
    branch: 'working tree',
    provider: 'Codex',
    status: 'idle',
    updated: null,
    model: 'Provider default',
    permission: 'Terminal session',
    context: null,
    nativePane: pane,
    hasDiff: false,
    agent: null,
    ...extra,
  }
}

const inRepo = (pane: number, root: string, cwd: string, extra: Partial<Conversation> = {}) =>
  term(pane, cwd, { folder: root, repo: root.split('/').at(-1) ?? null, branch: 'main', ...extra })

const TERMINAL_VIEW = { openSessionsIn: 'terminal' }
/** The window as it was left: these sessions side by side in one arrangement, the last one focused. */
const seedArrangement = (...sessionIds: string[]) => {
  const panes = sessionIds.map((sessionId, col) => ({ id: `pane-${sessionId}`, sessionId, col }))
  window.localStorage.setItem('maiker.gui.layout.v3', JSON.stringify({ arrangements: [{ id: 'tab-1', panes, focus: panes.at(-1)?.id, max: null }], activeId: 'tab-1' }))
}
const setSettings = (extra: Record<string, unknown> = {}) => { window.localStorage.setItem('maiker.gui.settings.v1', JSON.stringify({ ...TERMINAL_VIEW, ...extra })) }

describe('desktop terminal multiplexer', () => {
  beforeEach(() => {
    vi.clearAllMocks()
    daemon.agentsInstalled.mockResolvedValue([])
    window.localStorage.clear()
    setSettings()
    daemon.defaultSessionFolder.mockResolvedValue(HOME)
    daemon.loadConversations.mockResolvedValue([])
    daemon.startShellSession.mockResolvedValue(undefined)
    daemon.archiveConversationOnDaemon.mockResolvedValue(undefined)
    daemon.closeSession.mockResolvedValue(undefined)
    daemon.renameConversationOnDaemon.mockResolvedValue(undefined)
    daemon.markSeenOnDaemon.mockResolvedValue(undefined)
    daemon.loadDaemonRestartStatus.mockResolvedValue({ daemonProtocol: 49, guiProtocol: 59, canRestart: false, sessionCount: 2, activeTurnCount: 1 })
  })

  it('starts a plain shell in the home folder from New terminal and shows it', async () => {
    const user = userEvent.setup()
    renderDesktopApp()
    await screen.findByRole('heading', { name: 'Nothing running' })
    daemon.loadConversations.mockResolvedValue([term(5, HOME)])

    await user.keyboard('{Control>}{Shift>}`{/Shift}{/Control}')

    await waitFor(() => { expect(daemon.startShellSession).toHaveBeenCalledWith(HOME) })
    expect(daemon.startAcpChat).not.toHaveBeenCalled()
    expect(await screen.findByRole('region', { name: 'Shell in ~' })).toHaveTextContent('Pane 5')
    expect(screen.getByRole('region', { name: /^Terminal 1: ~/ })).toBeInTheDocument()
  })

  it('opens the draft in the start folder as No project from New session (Ctrl+Shift+T) when no project is open, and starts nothing', async () => {
    setSettings({ openSessionsIn: 'chat' })
    const user = userEvent.setup()
    renderDesktopApp()
    await screen.findByRole('heading', { name: 'Nothing running' })

    await user.keyboard('{Control>}{Shift>}t{/Shift}{/Control}')

    const draft = await screen.findByRole('region', { name: 'New session' })
    expect(await within(draft).findByRole('button', { name: 'Project: No project' })).toBeInTheDocument()
    expect(within(draft).getByRole('heading', { name: 'What are we building today?' })).toBeInTheDocument()
    expect(screen.queryByRole('dialog', { name: 'Open a project' })).not.toBeInTheDocument()
    expect(screen.queryByRole('menu', { name: 'Start' })).not.toBeInTheDocument()
    expect(daemon.startShellSession).not.toHaveBeenCalled()
    expect(daemon.startAcpChat).not.toHaveBeenCalled()
    expect(daemon.startChatSession).not.toHaveBeenCalled()
  })

  it('opens the draft as No project from New session (Ctrl+Shift+T) while projects are open but none is in front, asking for no project', async () => {
    setSettings({ openSessionsIn: 'chat' })
    window.localStorage.setItem('maiker.gui.opened-projects.v1', JSON.stringify({ 'this computer': [`${HOME}/shop`] }))
    const user = userEvent.setup()
    renderDesktopApp()
    await screen.findByRole('heading', { name: 'Nothing running' })

    await user.keyboard('{Control>}{Shift>}t{/Shift}{/Control}')

    const draft = await screen.findByRole('region', { name: 'New session' })
    expect(await within(draft).findByRole('button', { name: 'Project: No project' })).toBeInTheDocument()
    expect(screen.queryByRole('dialog', { name: 'Open a project' })).not.toBeInTheDocument()
    expect(daemon.startAcpChat).not.toHaveBeenCalled()
  })

  it('opens the draft as No project with the agent a number key names, from the empty state, though a project is open', async () => {
    setSettings({ openSessionsIn: 'chat' })
    window.localStorage.setItem('maiker.gui.opened-projects.v1', JSON.stringify({ 'this computer': [`${HOME}/shop`] }))
    daemon.agentsInstalled.mockResolvedValue(['claude', 'codex'])
    const user = userEvent.setup()
    renderDesktopApp()
    const empty = await screen.findByRole('region', { name: 'Nothing running' })
    const agents = await within(empty).findAllByRole('button', { name: /^Start .+ in No project$/ })
    expect(agents).toHaveLength(2)

    // A number typed while Settings is open is not the empty state's.
    await user.keyboard('{Control>},{/Control}')
    await user.keyboard('2')
    await user.keyboard('{Escape}')
    expect(screen.queryByRole('region', { name: 'New session' })).not.toBeInTheDocument()

    await user.keyboard('2')

    const draft = await screen.findByRole('region', { name: 'New session' })
    expect(await within(draft).findByRole('button', { name: 'Project: No project' })).toBeInTheDocument()
    const picked = agents[1]?.getAttribute('aria-label')?.replace(/^Start (.+) in No project$/, '$1') ?? ''
    expect(within(draft).getByRole('textbox', { name: `Message ${picked}` })).toBeInTheDocument()
    expect(daemon.startAgentSession).not.toHaveBeenCalled()
    expect(daemon.startChatSession).not.toHaveBeenCalled()
  })

  it('starts the picked agent at once in the Terminal view, with no chat draft, from the empty state', async () => {
    setSettings({ openSessionsIn: 'terminal' })
    window.localStorage.setItem('maiker.gui.opened-projects.v1', JSON.stringify({ 'this computer': [`${HOME}/shop`] }))
    daemon.agentsInstalled.mockResolvedValue(['claude', 'codex'])
    const user = userEvent.setup()
    renderDesktopApp()
    const empty = await screen.findByRole('region', { name: 'Nothing running' })
    await within(empty).findAllByRole('button', { name: /^Start .+ in No project$/ })

    await user.keyboard('1')

    await waitFor(() => { expect(daemon.startAgentSession).toHaveBeenCalled() })
    expect(daemon.startAgentSession.mock.calls[0]).toContain(HOME)
    expect(screen.queryByRole('region', { name: 'New session' })).not.toBeInTheDocument()
  })

  it('starts a terminal in a project\'s folder from the project\'s menu in the Terminal view', async () => {
    const user = userEvent.setup()
    daemon.loadConversations.mockResolvedValue([term(2, `${HOME}/a`)])
    renderDesktopApp()
    await screen.findByRole('region', { name: 'Shell in ~/a' })

    await user.click(screen.getByRole('button', { name: 'New session or worktree in a' }))
    await user.click(await screen.findByRole('menuitem', { name: 'Terminal' }))

    await waitFor(() => { expect(daemon.startShellSession).toHaveBeenCalledWith(`${HOME}/a`) })
  })

  it('renames a session in its row from the row menu, and the name shows on the row', async () => {
    const user = userEvent.setup()
    daemon.loadConversations.mockResolvedValue([term(2, `${HOME}/a`)])
    renderDesktopApp()
    const sidebar = await screen.findByRole('navigation', { name: 'Sessions' })
    fireEvent.contextMenu(await within(sidebar).findByRole('button', { name: /, shell, / }))
    await user.click(await screen.findByRole('menuitem', { name: /^Rename/ }))

    // The name is typed where it is shown; no dialog asks for it.
    const field = await within(sidebar).findByRole('textbox', { name: 'Session name' })
    await waitFor(() => { expect(field).toHaveFocus() })
    expect(screen.queryByRole('dialog', { name: 'Rename session' })).not.toBeInTheDocument()
    // Once saved, the daemon reports the name, and every place that shows the session uses it.
    daemon.loadConversations.mockResolvedValue([term(2, `${HOME}/a`, { named: true, title: 'Login fix' })])
    await user.keyboard('Login fix{Enter}')

    await waitFor(() => { expect(daemon.renameConversationOnDaemon).toHaveBeenCalledWith({ id: 't2' }, 'Login fix') })
    await within(sidebar).findByRole('button', { name: /^Login fix, shell, / })
  })

  it('cancels the rename dialog of a pane and sends nothing, and an empty name clears it', async () => {
    const user = userEvent.setup()
    daemon.loadConversations.mockResolvedValue([term(2, `${HOME}/a`, { named: true, title: 'Login fix' })])
    renderDesktopApp()
    const pane = await screen.findByRole('region', { name: /^Terminal 1/ })
    fireEvent.contextMenu(pane)
    await user.click(await screen.findByRole('menuitem', { name: /^Rename/ }))
    const field = await within(await screen.findByRole('dialog', { name: 'Rename session' })).findByRole('textbox', { name: 'Session name' })
    expect(field).toHaveValue('Login fix')
    await waitFor(() => { expect(field).toHaveFocus() })

    await user.click(screen.getByRole('button', { name: 'Cancel' }))
    await waitFor(() => { expect(screen.queryByRole('dialog', { name: 'Rename session' })).not.toBeInTheDocument() })
    expect(daemon.renameConversationOnDaemon).not.toHaveBeenCalled()

    fireEvent.contextMenu(pane)
    await user.click(await screen.findByRole('menuitem', { name: /^Rename/ }))
    await user.clear(await screen.findByRole('textbox', { name: 'Session name' }))
    await user.keyboard('{Enter}')
    await waitFor(() => { expect(daemon.renameConversationOnDaemon).toHaveBeenCalledWith({ id: 't2' }, '') })
  })

  it('starts a new terminal in the start folder from Settings, with ~ meaning the home folder', async () => {
    const user = userEvent.setup()
    setSettings({ startFolder: '~/code' })
    renderDesktopApp()
    await screen.findByRole('heading', { name: 'Nothing running' })

    await user.keyboard('{Control>}{Shift>}`{/Shift}{/Control}')

    await waitFor(() => { expect(daemon.startShellSession).toHaveBeenCalledWith(`${HOME}/code`) })
  })

  it('lists the project opened last first, each with all its sessions in the order they were made, each named by its folder', async () => {
    daemon.loadConversations.mockResolvedValue([
      term(9, `${HOME}/Downloads`),
      inRepo(3, `${HOME}/code/maiker`, `${HOME}/code/maiker/crates/maitty-core`, { agent: 'codex', status: 'working' }),
      inRepo(2, `${HOME}/code/maiker`, `${HOME}/code/maiker`),
      inRepo(4, `${HOME}/code/docs`, `${HOME}/code/docs`, { status: 'needs-you' }),
    ])
    renderDesktopApp()

    const sidebar = await screen.findByRole('navigation', { name: 'Sessions' })
    await within(sidebar).findByRole('button', { name: 'maiker, shell, idle' })
    const rows = within(sidebar).getAllByRole('button', { name: /, (shell|codex), / }).map((row) => row.getAttribute('aria-label'))
    expect(rows).toEqual(['Downloads, shell, idle', 'docs, shell, needs you', 'maiker, shell, idle', 'maiker, codex, working'])
    expect(within(sidebar).getAllByRole('list').map((list) => list.getAttribute('aria-label'))).toEqual(['Downloads', 'docs', 'maiker'])
    expect(sidebar).not.toHaveTextContent(`${DAEMON_NAME} ·`)
  })

  it('opens the first session on launch, and a sidebar session that is open nowhere gets a layout of its own', async () => {
    const user = userEvent.setup()
    daemon.loadConversations.mockResolvedValue([term(2, `${HOME}/a`), term(3, `${HOME}/b`)])
    renderDesktopApp()

    expect(await screen.findByRole('region', { name: 'Shell in ~/a' })).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: 'b, shell, idle' }))

    expect(screen.getByRole('region', { name: 'Shell in ~/b' })).toBeInTheDocument()
    expect(screen.queryByRole('region', { name: 'Shell in ~/a' })).not.toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'b, shell, idle' })).toHaveAttribute('aria-current', 'page')
    expect(screen.queryByRole('tab')).not.toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: 'a, shell, idle' }))
    expect(screen.getByRole('region', { name: 'Shell in ~/a' })).toBeInTheDocument()
  })

  it('keeps the terminal of the session you left mounted out of sight, and shows that same one when you go back', async () => {
    const user = userEvent.setup()
    daemon.loadConversations.mockResolvedValue([term(2, `${HOME}/a`), term(3, `${HOME}/b`)])
    renderDesktopApp()
    const first = await screen.findByRole('region', { name: 'Shell in ~/a' })

    await user.click(screen.getByRole('button', { name: 'b, shell, idle' }))

    expect(first).toBeInTheDocument()
    const kept = first.closest('.mx-panes')
    expect(kept).toHaveClass('is-kept')
    expect(kept).toHaveAttribute('aria-hidden', 'true')
    expect(kept).toHaveAttribute('inert')
    expect(first).toHaveAttribute('data-focused', 'false')

    await user.click(screen.getByRole('button', { name: 'a, shell, idle' }))

    expect(screen.getByRole('region', { name: 'Shell in ~/a' })).toBe(first)
    expect(first.closest('.mx-panes')).not.toHaveClass('is-kept')
    expect(first).toHaveAttribute('data-focused', 'true')
    expect(screen.getByText('Pane 3').closest('.mx-panes')).toHaveClass('is-kept')
  })

  it('splits the focused pane into a shell of the session, in its folder and out of the sidebar, and Ctrl+Shift+W closes only that split', async () => {
    const user = userEvent.setup()
    const owner = inRepo(2, `${HOME}/code/maiker`, `${HOME}/code/maiker/apps`)
    daemon.loadConversations.mockResolvedValue([owner])
    renderDesktopApp()
    await screen.findByRole('region', { name: 'Shell in ~/code/maiker/apps' })
    daemon.loadConversations.mockResolvedValue([owner, inRepo(7, `${HOME}/code/maiker`, `${HOME}/code/maiker/apps`)])

    await user.keyboard('{Alt>}{Shift>}={/Shift}{/Alt}')

    await waitFor(() => { expect(daemon.startShellSession).toHaveBeenCalledWith(`${HOME}/code/maiker/apps`) })
    const split = await screen.findByRole('region', { name: 'Split 1: ~/code/maiker/apps, focused' })
    for (const name of ['Split right', 'Split down', 'Close split']) expect(within(split).getByRole('button', { name })).toBeInTheDocument()
    expect(screen.getByRole('separator', { name: 'Resize panes' })).toBeInTheDocument()
    expect(within(screen.getByRole('navigation', { name: 'Sessions' })).getAllByRole('button', { name: /, shell, idle$/ })).toHaveLength(1)
    await user.keyboard('{Shift>}{F6}{/Shift}')
    expect(screen.getByRole('region', { name: 'Terminal 1: ~/code/maiker/apps, focused' })).toBeInTheDocument()
    await user.keyboard('{F6}')
    expect(screen.getByRole('region', { name: 'Split 1: ~/code/maiker/apps, focused' })).toBeInTheDocument()

    await user.keyboard('{Control>}{Shift>}w{/Shift}{/Control}')
    await user.click(within(await screen.findByRole('alertdialog')).getByRole('button', { name: 'Close terminal' }))
    await waitFor(() => { expect(screen.queryByRole('region', { name: /^Split 1:/ })).not.toBeInTheDocument() })
    expect(screen.getByRole('region', { name: /^Terminal 1/ })).toBeInTheDocument()
    expect(daemon.closeSession).toHaveBeenCalledTimes(1)
    expect(daemon.closeSession).toHaveBeenCalledWith(expect.objectContaining({ id: 't7' }))
    expect(daemon.archiveConversationOnDaemon).not.toHaveBeenCalled()
  })

  it('ends a session’s splits with it, and shows them again when the session is shown again', async () => {
    const user = userEvent.setup()
    const a = term(2, `${HOME}/a`)
    const other = term(3, `${HOME}/b`)
    daemon.loadConversations.mockResolvedValue([a, other])
    renderDesktopApp()
    await screen.findByRole('region', { name: 'Shell in ~/a' })
    daemon.loadConversations.mockResolvedValue([a, other, term(7, `${HOME}/a`)])
    await user.click(within(screen.getByRole('region', { name: /^Terminal 1/ })).getByRole('button', { name: 'Split down' }))
    await screen.findByRole('region', { name: /^Split 1:/ })

    await user.click(screen.getByRole('button', { name: 'b, shell, idle' }))
    await user.click(screen.getByRole('button', { name: 'a, shell, idle' }))
    expect(await screen.findByRole('region', { name: /^Split 1:/ })).toBeInTheDocument()

    await user.click(within(screen.getByRole('region', { name: /^Terminal 1/ })).getByRole('button', { name: 'Close terminal' }))
    await user.click(within(await screen.findByRole('alertdialog')).getByRole('button', { name: 'Close terminal' }))
    await waitFor(() => { expect(daemon.closeSession).toHaveBeenCalledWith(expect.objectContaining({ id: 't7' })) })
    expect(daemon.closeSession).toHaveBeenCalledWith(expect.objectContaining({ id: 't2' }))
    expect(daemon.closeSession).not.toHaveBeenCalledWith(expect.objectContaining({ id: 't3' }))
  })

  it('offers a split its own menu, and the session’s pane the rename and the close of the session', async () => {
    const user = userEvent.setup()
    const owner = term(2, `${HOME}/a`, { agent: 'claude' })
    daemon.loadConversations.mockResolvedValue([owner])
    renderDesktopApp()
    const agentPane = await screen.findByRole('region', { name: /^Terminal 1/ })
    daemon.loadConversations.mockResolvedValue([owner, term(7, `${HOME}/a`)])
    await user.click(within(agentPane).getByRole('button', { name: 'Split right' }))
    const split = await screen.findByRole('region', { name: /^Split 1:/ })

    fireEvent.contextMenu(split)
    for (const name of [/^Split right/, /^Split down/, /^Close split/]) expect(await screen.findByRole('menuitem', { name })).toBeInTheDocument()
    expect(screen.queryByRole('menuitem', { name: /^Rename/ })).not.toBeInTheDocument()
    await user.keyboard('{Escape}')

    fireEvent.contextMenu(screen.getByRole('region', { name: /^Terminal 1/ }))
    for (const name of [/^Rename/, /^Split right/, /^Split down/, /^Close session/]) expect(await screen.findByRole('menuitem', { name })).toBeInTheDocument()
    expect(screen.queryByRole('menuitem', { name: /^Close split/ })).not.toBeInTheDocument()
  })

  it('asks before a pane\'s terminal closes from its header, closes it on the answer, and leaves the window\'s keys alone meanwhile', async () => {
    const user = userEvent.setup()
    daemon.loadConversations.mockResolvedValue([term(2, `${HOME}/a`)])
    renderDesktopApp()
    await screen.findByRole('region', { name: 'Shell in ~/a' })

    await user.click(screen.getByRole('button', { name: 'Close terminal' }))
    const question = await screen.findByRole('alertdialog')
    expect(daemon.closeSession).not.toHaveBeenCalled()
    await user.keyboard('{Alt>}{Shift>}={/Shift}{/Alt}')
    expect(daemon.startShellSession).not.toHaveBeenCalled()

    await user.click(within(question).getByRole('button', { name: 'Close terminal' }))
    await waitFor(() => { expect(daemon.closeSession).toHaveBeenCalledWith(expect.objectContaining({ id: 't2' })) })
    await waitFor(() => { expect(screen.queryByRole('region', { name: 'Shell in ~/a' })).not.toBeInTheDocument() })
  })

  it('closes the next one straight away once Don\'t ask again was ticked', async () => {
    const user = userEvent.setup()
    const a = term(2, `${HOME}/a`)
    const b = term(7, `${HOME}/a`)
    daemon.loadConversations.mockResolvedValue([a])
    renderDesktopApp()
    await screen.findByRole('region', { name: 'Shell in ~/a' })
    daemon.loadConversations.mockResolvedValue([a, b])
    await user.keyboard('{Alt>}{Shift>}={/Shift}{/Alt}')
    await screen.findByRole('region', { name: 'Split 1: ~/a, focused' })

    await user.keyboard('{Control>}{Shift>}w{/Shift}{/Control}')
    const question = await screen.findByRole('alertdialog')
    await user.click(within(question).getByRole('checkbox', { name: 'Don’t ask again' }))
    daemon.loadConversations.mockResolvedValue([a])
    await user.click(within(question).getByRole('button', { name: 'Close terminal' }))
    await waitFor(() => { expect(daemon.closeSession).toHaveBeenCalledWith(expect.objectContaining({ id: 't7' })) })
    await waitFor(() => { expect(screen.queryByRole('region', { name: /^Split 1:/ })).not.toBeInTheDocument() })

    await user.keyboard('{Control>}{Shift>}w{/Shift}{/Control}')
    await waitFor(() => { expect(daemon.closeSession).toHaveBeenCalledWith(expect.objectContaining({ id: 't2' })) })
    expect(screen.queryByRole('alertdialog')).not.toBeInTheDocument()
  })

  it('keeps a layout change made while a close was still on its way to the daemon', async () => {
    const user = userEvent.setup()
    const a = term(2, `${HOME}/a`)
    const b = term(7, `${HOME}/a`)
    const c = term(9, `${HOME}/a`)
    daemon.loadConversations.mockResolvedValue([a, b, c])
    seedArrangement('t2', 't7', 't9')
    renderDesktopApp()
    const third = await screen.findByRole('region', { name: 'Terminal 3: ~/a, focused' })
    let ended: () => void = () => undefined
    daemon.closeSession.mockReturnValue(new Promise<void>((resolve) => { ended = resolve }))

    await user.click(within(screen.getByRole('region', { name: 'Terminal 1: ~/a' })).getByRole('button', { name: 'Close terminal' }))
    await user.click(within(await screen.findByRole('alertdialog')).getByRole('button', { name: 'Close terminal' }))
    await waitFor(() => { expect(daemon.closeSession).toHaveBeenCalledWith(expect.objectContaining({ id: 't2' })) })
    fireEvent.contextMenu(third)
    await user.click(await screen.findByRole('menuitem', { name: 'Maximize pane' }))
    fireEvent.contextMenu(third)
    await screen.findByRole('menuitem', { name: 'Restore layout' })
    await user.keyboard('{Escape}')
    await act(async () => { ended(); await Promise.resolve() })

    await waitFor(() => { expect(screen.queryByRole('region', { name: 'Terminal 1: ~/a' })).not.toBeInTheDocument() })
    fireEvent.contextMenu(screen.getAllByRole('region', { name: /^Terminal \d/ }).at(-1) as HTMLElement)
    expect(await screen.findByRole('menuitem', { name: 'Restore layout' })).toBeInTheDocument()
  })

  it('asks about the pane you are in when Ctrl+Shift+W is pressed, and Cancel closes nothing', async () => {
    const user = userEvent.setup()
    const claude = inRepo(2, `${HOME}/code/maiker`, `${HOME}/code/maiker/apps`, { agent: 'claude' })
    daemon.loadConversations.mockResolvedValue([claude, inRepo(7, `${HOME}/code/maiker`, `${HOME}/code/maiker/apps`, { agent: 'codex' })])
    seedArrangement('t2', 't7')
    renderDesktopApp()
    await screen.findByRole('region', { name: /^Terminal 2:.*focused/ })

    await user.keyboard('{Control>}{Shift>}w{/Shift}{/Control}')
    expect(within(await screen.findByRole('alertdialog')).getByRole('button', { name: 'Close session' })).toBeInTheDocument()
    await user.click(within(screen.getByRole('alertdialog')).getByRole('button', { name: 'Cancel' }))
    expect(screen.queryByRole('alertdialog')).not.toBeInTheDocument()
    await user.keyboard('{Shift>}{F6}{/Shift}')
    await user.keyboard('{Control>}{Shift>}w{/Shift}{/Control}')
    expect(within(await screen.findByRole('alertdialog')).getByRole('button', { name: 'Close session' })).toBeInTheDocument()

    expect(daemon.archiveConversationOnDaemon).not.toHaveBeenCalled()
  })

  it('does not pass Esc on to the terminal when it leaves focus mode', async () => {
    daemon.loadConversations.mockResolvedValue([term(2, `${HOME}/a`)])
    renderDesktopApp()
    await screen.findByRole('region', { name: 'Shell in ~/a' })
    fireEvent.keyDown(document.body, { key: '.', ctrlKey: true })
    await waitFor(() => { expect(screen.queryByRole('navigation', { name: 'Sessions' })).not.toBeInTheDocument() })

    const passedOn = fireEvent.keyDown(document.body, { key: 'Escape', cancelable: true })

    expect(passedOn).toBe(false)
    await waitFor(() => { expect(screen.getByRole('navigation', { name: 'Sessions' })).toBeInTheDocument() })
  })

  it('asks before closing a pane that runs an agent', async () => {
    const user = userEvent.setup()
    daemon.loadConversations.mockResolvedValue([term(2, `${HOME}/a`, { agent: 'claude', status: 'idle' })])
    renderDesktopApp()
    await screen.findByRole('region', { name: 'Shell in ~/a' })

    await user.click(screen.getByRole('button', { name: 'Close session' }))
    expect(daemon.closeSession).not.toHaveBeenCalled()
await user.click(within(await screen.findByRole('alertdialog')).getByRole('button', { name: 'Close session' }))

    await waitFor(() => { expect(daemon.closeSession).toHaveBeenCalledWith(expect.objectContaining({ id: 't2' })) })
  })

  it('ends an agent\'s own terminals with it, so none is left behind as a session of its own', async () => {
    const user = userEvent.setup()
    window.localStorage.setItem('maiker.gui.agent-terminals.v1', JSON.stringify({ t2: ['t3'] }))
    daemon.loadConversations.mockResolvedValue([term(2, `${HOME}/a`, { agent: 'claude', status: 'idle' }), term(3, `${HOME}/a`)])
    renderDesktopApp()
    await screen.findByRole('region', { name: 'Shell in ~/a' })

    await user.click(screen.getByRole('button', { name: 'Close session' }))
    await user.click(within(await screen.findByRole('alertdialog')).getByRole('button', { name: 'Close session' }))

    await waitFor(() => { expect(daemon.closeSession.mock.calls.map(([conversation]) => conversation.id).sort()).toEqual(['t2', 't3']) })
  })

  it('keeps a pane when its shell stops being listed, with its name, a restart in its menu and no toast', async () => {
    daemon.loadConversations.mockResolvedValue([term(2, `${HOME}/a`)])
    const { client } = renderDesktopApp()
    await screen.findByRole('region', { name: 'Shell in ~/a' })

    daemon.loadConversations.mockResolvedValue([])
    await act(async () => { await client.refetchQueries({ queryKey: ['conversations'] }) })

    const pane = screen.getByRole('region', { name: /^Terminal 1: ~\/a/ })
    expect(screen.queryByRole('button', { name: 'Restart shell' })).not.toBeInTheDocument()
    fireEvent.contextMenu(pane)
    expect(await screen.findByRole('menuitem', { name: 'Restart shell' })).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: /^Status:/ })).not.toBeInTheDocument()
  })

  it('takes the pane of an agent that ended by itself out of the layout, with the agent\'s own terminals', async () => {
    window.localStorage.setItem('maiker.gui.agent-terminals.v1', JSON.stringify({ t2: ['t3'] }))
    daemon.loadConversations.mockResolvedValue([term(2, `${HOME}/a`, { agent: 'claude', status: 'idle' }), term(3, `${HOME}/b`)])
    const { client } = renderDesktopApp()
    await screen.findByRole('region', { name: 'Shell in ~/a' })

    // `/exit`: the daemon says the agent is gone (the pane is a bare shell for a moment), then ends the pane.
    daemon.loadConversations.mockResolvedValue([term(2, `${HOME}/a`), term(3, `${HOME}/b`)])
    await act(async () => { await client.refetchQueries({ queryKey: ['conversations'] }) })
    // The window shows it as the bare shell it is for that moment, an ordinary row of the sidebar.
    expect(await within(screen.getByRole('navigation', { name: 'Sessions' })).findByRole('button', { name: /^a, (?!claude)/ })).toBeInTheDocument()
    daemon.loadConversations.mockResolvedValue([term(3, `${HOME}/b`)])
    await act(async () => { await client.refetchQueries({ queryKey: ['conversations'] }) })

    await waitFor(() => { expect(screen.queryByRole('region', { name: 'Shell in ~/a' })).not.toBeInTheDocument() })
    expect(screen.queryByRole('button', { name: 'Restart shell' })).not.toBeInTheDocument()
    await waitFor(() => { expect(daemon.closeSession.mock.calls.map(([conversation]) => conversation.id)).toEqual(['t3']) })
  })

  it('keeps the pane of an agent that went without ending its session, and offers a new shell in a toast outside it', async () => {
    const user = userEvent.setup()
    daemon.loadConversations.mockResolvedValue([term(2, `${HOME}/a`, { agent: 'claude', status: 'idle' })])
    const { client } = renderDesktopApp()
    await screen.findByRole('region', { name: 'Shell in ~/a' })

    // The pane died with the agent in it: what it last showed may be why, so it stays to be read.
    daemon.loadConversations.mockResolvedValue([])
    await act(async () => { await client.refetchQueries({ queryKey: ['conversations'] }) })

    const pane = screen.getByRole('region', { name: /^Terminal 1: ~\/a/ })
    const restart = await screen.findByRole('button', { name: 'Restart shell' })
    expect(pane).not.toContainElement(restart)
    daemon.loadConversations.mockResolvedValue([term(9, `${HOME}/a`)])
    await user.click(restart)

    await waitFor(() => { expect(daemon.startShellSession).toHaveBeenCalledWith(`${HOME}/a`) })
    await waitFor(() => { expect(screen.queryByRole('button', { name: 'Restart shell' })).not.toBeInTheDocument() })
  })

  it('closes an ended pane without stopping anything', async () => {
    const user = userEvent.setup()
    daemon.loadConversations.mockResolvedValue([term(2, `${HOME}/a`)])
    const { client } = renderDesktopApp()
    await screen.findByRole('region', { name: 'Shell in ~/a' })
    daemon.loadConversations.mockResolvedValue([])
    await act(async () => { await client.refetchQueries({ queryKey: ['conversations'] }) })

    await user.click(screen.getByRole('button', { name: 'Close terminal' }))

    await waitFor(() => { expect(screen.queryByRole('region', { name: /^Terminal 1:/ })).not.toBeInTheDocument() })
    expect(daemon.archiveConversationOnDaemon).not.toHaveBeenCalled()
    expect(daemon.closeSession).not.toHaveBeenCalled()
  })

  it('restarts an ended pane with a new shell in the same folder, in the same place', async () => {
    const user = userEvent.setup()
    daemon.loadConversations.mockResolvedValue([term(2, `${HOME}/a`)])
    const { client } = renderDesktopApp()
    await screen.findByRole('region', { name: 'Shell in ~/a' })
    daemon.loadConversations.mockResolvedValue([])
    await act(async () => { await client.refetchQueries({ queryKey: ['conversations'] }) })
    daemon.loadConversations.mockResolvedValue([term(9, `${HOME}/a`)])

    fireEvent.contextMenu(screen.getByRole('region', { name: /^Terminal 1: ~\/a/ }))
    await user.click(await screen.findByRole('menuitem', { name: 'Restart shell' }))

    await waitFor(() => { expect(daemon.startShellSession).toHaveBeenCalledWith(`${HOME}/a`) })
    expect(screen.getByRole('region', { name: /^Terminal 1: ~\/a/ })).toBeInTheDocument()
  })

  it('asks outside the pane when a terminal session wants to start helpers, and sends the answer you pick once', async () => {
    const user = userEvent.setup()
    daemon.answerHelpers.mockResolvedValue(undefined)
    const waiting = { asking: '', interrupted: null, timeline: [], usage: { context: null, cost: null, tokens: null }, helperAsk: ['Search the docs', 'Run the tests'] }
    daemon.loadConversations.mockResolvedValue([term(2, `${HOME}/a`, { status: 'needs-you', details: waiting })])
    renderDesktopApp()

    const pane = await screen.findByRole('region', { name: /^Terminal 1: ~\/a/ })
    const review = await screen.findByRole('button', { name: 'Review' })
    expect(pane).not.toContainElement(review)
    expect(within(pane).queryByRole('alert')).not.toBeInTheDocument()
    await user.click(review)
    const dialog = await screen.findByRole('dialog')
    expect(within(dialog).getAllByRole('listitem').map((item) => item.textContent)).toEqual(['Search the docs', 'Run the tests'])
    expect(daemon.answerHelpers).not.toHaveBeenCalled()

    await user.click(within(dialog).getByRole('button', { name: 'No, do it yourself' }))
    expect(daemon.answerHelpers).toHaveBeenCalledTimes(1)
    expect(daemon.answerHelpers).toHaveBeenCalledWith(expect.objectContaining({ id: 't2' }), 'no')
    await waitFor(() => { expect(screen.queryByRole('dialog')).not.toBeInTheDocument() })
    // The request stays said until the daemon says it is answered.
    expect(screen.getByRole('button', { name: 'Review' })).toBeInTheDocument()
  })

  it('takes a secret a terminal session asks for in a dialog outside the pane, and sends it to the daemon only', async () => {
    const user = userEvent.setup()
    daemon.answerSecret.mockResolvedValue(undefined)
    const waiting = { asking: '', interrupted: null, timeline: [], usage: { context: null, cost: null, tokens: null }, secretAsk: [{ id: 7, label: 'NPM_TOKEN', reason: 'To publish' }] }
    daemon.loadConversations.mockResolvedValue([term(2, `${HOME}/a`, { status: 'needs-you', details: waiting })])
    renderDesktopApp()

    const pane = await screen.findByRole('region', { name: /^Terminal 1: ~\/a/ })
    const provide = await screen.findByRole('button', { name: 'Provide…' })
    expect(pane).not.toContainElement(provide)
    await user.click(provide)
    const dialog = await screen.findByRole('dialog')
    const field = within(dialog).getByLabelText('Value for NPM_TOKEN')
    expect(field).toHaveAttribute('type', 'password')
    await user.type(field, 'hunter2')
    await user.click(within(dialog).getByRole('button', { name: 'Give it' }))

    await waitFor(() => { expect(daemon.answerSecret).toHaveBeenCalledWith(7, LOCAL_MACHINE, 'hunter2') })
    expect(daemon.answerSecret).toHaveBeenCalledTimes(1)
    await waitFor(() => { expect(screen.queryByRole('dialog')).not.toBeInTheDocument() })
    expect(daemon.sendTerminalInput).not.toHaveBeenCalled()
    expect(document.body.innerHTML).not.toContain('hunter2')
  })

  it('draws a terminal pane\'s header and nothing of its own in the body', async () => {
    const usage = { context: 61.6, cost: null, tokens: null }
    daemon.loadConversations.mockResolvedValue([term(2, `${HOME}/a`, { agent: 'gemini', status: 'working', details: { asking: 'Run npm test?', interrupted: null, timeline: [], usage } })])
    renderDesktopApp()

    const pane = await screen.findByRole('region', { name: /^Terminal 1: ~\/a/ })
    for (const name of ['Split right', 'Split down', 'Close session']) expect(within(pane).getByRole('button', { name })).toBeInTheDocument()
    expect(within(pane).getByRole('meter', { name: 'Context' })).toHaveAttribute('aria-valuenow', '62')
    expect(within(pane).getByRole('img', { name: /^Permissions/ })).toBeInTheDocument()
    // The header's three buttons are every button in the pane: none is drawn from what the CLI shows.
    expect(within(pane).getAllByRole('button')).toHaveLength(3)
  })

  it('keeps every session as it was after one lost read, and reads again', async () => {
    daemon.loadConversations
      .mockResolvedValueOnce([term(2, `${HOME}/a`, { status: 'working', agent: 'codex' })])
      .mockRejectedValueOnce(new Error('connection refused'))
      .mockResolvedValue([term(2, `${HOME}/a`, { status: 'working', agent: 'codex' })])
    const { client } = renderDesktopApp()
    await screen.findByRole('region', { name: 'Shell in ~/a' })

    await act(async () => { await client.refetchQueries({ queryKey: ['conversations'] }) })

    expect(screen.queryByText('Reconnecting…')).not.toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'a, codex, working' })).toBeInTheDocument()
    expect(screen.getByRole('region', { name: 'Shell in ~/a' })).not.toHaveAttribute('data-input-disabled', 'true')
    await waitFor(() => { expect(daemon.loadConversations).toHaveBeenCalledTimes(3) }, { timeout: 3000 })
    expect(screen.queryByText('Reconnecting…')).not.toBeInTheDocument()
  })

  it('says Reconnecting… in the title bar through a blip, marks every status Unknown and holds input', async () => {
    daemon.loadConversations.mockResolvedValueOnce([term(2, `${HOME}/a`, { status: 'working', agent: 'codex' })]).mockRejectedValue(new Error('connection refused'))
    const { client } = renderDesktopApp()
    await screen.findByRole('region', { name: 'Shell in ~/a' })

    await act(async () => { await client.refetchQueries({ queryKey: ['conversations'] }) })
    await act(async () => { await client.refetchQueries({ queryKey: ['conversations'] }) })

    // A blip is the title bar's chip only: nothing dims and no dialog asks yet.
    expect(await screen.findByText('Reconnecting…')).toBeInTheDocument()
    expect(screen.queryByRole('alertdialog')).toBeNull()
    // The row says only that it is unknown; "last seen working" now lives in its tooltip and hover card.
    expect(screen.getByRole('button', { name: 'a, codex, offline' })).toBeInTheDocument()
    expect(screen.getByRole('region', { name: 'Shell in ~/a' })).toHaveAttribute('data-input-disabled', 'true')
    expect(screen.getByRole('button', { name: 'Open a project' })).toBeDisabled()
    expect(screen.getByRole('button', { name: 'a, codex, offline' })).not.toHaveClass('mx-fx-working')
    // The sidebar's foot never says it a second time.
    expect(screen.queryByText(`Reconnecting to ${DAEMON_NAME}…`)).toBeNull()

    daemon.loadConversations.mockResolvedValue([term(2, `${HOME}/a`)])
    await act(async () => { await client.refetchQueries({ queryKey: ['conversations'] }) })
    await waitFor(() => { expect(screen.queryByText('Reconnecting…')).not.toBeInTheDocument() })
    // Back after a blip: no toast to say so.
    expect(screen.queryByText('Back online')).toBeNull()
  })

  it('dims the window under one dialog once the service has not answered for three seconds, and Start service brings it back', async () => {
    const user = userEvent.setup()
    daemon.loadConversations.mockResolvedValueOnce([term(2, `${HOME}/a`)]).mockRejectedValue(new Error('connection refused'))
    const { client } = renderDesktopApp()
    await screen.findByRole('region', { name: 'Shell in ~/a' })
    await act(async () => { await client.refetchQueries({ queryKey: ['conversations'] }) })
    await act(async () => { await client.refetchQueries({ queryKey: ['conversations'] }) })

    const title = `${APP_NAME} can’t reach its background service`
    const dialog = await screen.findByRole('alertdialog', { name: title }, { timeout: OFFLINE_AFTER_MS + 1000 })
    expect(dialog).toHaveTextContent('your chats are safe and will reconnect on their own')
    expect(document.querySelector('[data-veil="window"]')).not.toBeNull()

    // Not now leaves a red Offline chip in the title bar, which opens the dialog again.
    await user.click(within(dialog).getByRole('button', { name: 'Not now' }))
    expect(screen.queryByRole('alertdialog')).toBeNull()
    await user.click(screen.getByRole('button', { name: /^Offline/ }))
    const again = screen.getByRole('alertdialog', { name: title })

    daemon.loadConversations.mockResolvedValue([term(2, `${HOME}/a`)])
    await user.click(within(again).getByRole('button', { name: 'Start service' }))
    expect(await screen.findByRole('alertdialog', { name: 'Reconnecting…' })).toHaveTextContent('Found the service.')
    expect(await screen.findByText('Back online', undefined, { timeout: FOUND_FOR_MS + 1000 })).toBeInTheDocument()
    expect(screen.queryByRole('alertdialog')).toBeNull()
  }, 10_000)

  it('restarts an older service by itself by default once no agent is working or waiting', async () => {
    daemon.loadConversations.mockRejectedValue('connecting to the local daemon: the running maiker service uses protocol v49, while this GUI needs v62')
    daemon.loadDaemonRestartStatus.mockResolvedValue({ daemonProtocol: 49, guiProtocol: 62, canRestart: true, sessionCount: 2, activeTurnCount: 0 })
    daemon.restartMismatchedDaemon.mockResolvedValue(undefined)
    renderDesktopApp()

    await waitFor(() => { expect(daemon.restartMismatchedDaemon).toHaveBeenCalledExactlyOnceWith(49) })
  })

  it('asks to restart an older service, and Later leaves a chip that asks again', async () => {
    const user = userEvent.setup()
    // The person switched the restart-when-idle setting off.
    setSettings({ serviceIdleEra: 1, restartServiceWhenIdle: false })
    daemon.loadConversations.mockRejectedValue('connecting to the local daemon: the running maiker service uses protocol v49, while this GUI needs v62')
    daemon.loadDaemonRestartStatus.mockResolvedValue({ daemonProtocol: 49, guiProtocol: 62, canRestart: true, sessionCount: 2, activeTurnCount: 0 })
    renderDesktopApp()

    const card = await screen.findByRole('alertdialog', { name: `Restart ${APP_NAME} to finish updating` })
    expect(within(card).getByText('The app updated, but the service behind it is still the older one.')).toBeInTheDocument()
    expect(within(card).getByText('protocol 49 → 62')).toBeInTheDocument()
    // The dialog is the one message: nothing says it is reconnecting.
    expect(screen.queryByText(/Reconnecting/)).toBeNull()
    await user.click(within(card).getByRole('button', { name: 'Later' }))
    expect(screen.queryByRole('alertdialog')).not.toBeInTheDocument()
    // Later leaves a chip in the title bar that asks again.
    await user.click(screen.getByRole('button', { name: 'Restart needed' }))
    expect(await screen.findByRole('button', { name: 'Restart and restore 2 sessions' })).toBeInTheDocument()
  })

  it('leaves an older daemon running while it owns sessions it is not saving', async () => {
    daemon.loadConversations.mockRejectedValue('connecting to the local daemon: the running server is another maiker version (protocol v49, this one v59); run maiker in a terminal to restart it')
    renderDesktopApp()

    expect(await screen.findByRole('button', { name: 'Service in use' })).toBeDisabled()
    expect(screen.getByText('The app updated, but the service behind it is still the older one.')).toBeInTheDocument()
    expect(screen.getByText(/owns 2 sessions but is not saving them, so Maiker leaves it running/)).toBeInTheDocument()
    expect(daemon.restartMismatchedDaemon).not.toHaveBeenCalled()
  })

  it('asks to update the app, not restart the service, when the service is newer than the app', async () => {
    daemon.loadConversations.mockRejectedValue('connecting to the local daemon: the running maiker service uses protocol v77, while this GUI needs v76')
    renderDesktopApp()

    const card = await screen.findByRole('alertdialog', { name: `Update ${APP_NAME} to reconnect` })
    expect(within(card).getByText(/The service behind this app is newer than the app\./)).toBeInTheDocument()
    expect(within(card).getByText('protocol 76 → 77')).toBeInTheDocument()
    // The card shows while the update check is still running; the button says Check again once it finds none.
    expect(await within(card).findByRole('button', { name: 'Check again' })).toBeEnabled()
    expect(screen.queryByRole('alertdialog', { name: `Restart ${APP_NAME} to finish updating` })).not.toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'Service in use' })).not.toBeInTheDocument()
    expect(daemon.restartMismatchedDaemon).not.toHaveBeenCalled()
  })

  it('offers to restart an older daemon that owns saved sessions, says what survives, and asks twice', async () => {
    const user = userEvent.setup()
    daemon.loadConversations.mockRejectedValue('connecting to the local daemon: the running maiker service uses protocol v49, while this GUI needs v62')
    daemon.loadDaemonRestartStatus.mockResolvedValue({ daemonProtocol: 49, guiProtocol: 62, canRestart: true, sessionCount: 4, activeTurnCount: 1 })
    daemon.restartMismatchedDaemon.mockResolvedValue(undefined)
    renderDesktopApp()

    await user.click(await screen.findByRole('button', { name: 'Restart and restore 4 sessions' }))
    expect(screen.getByText('4 sessions reopen in the same folders')).toBeInTheDocument()
    expect(screen.getByText('1 agent was working. It will offer Resume.')).toBeInTheDocument()
    expect(screen.getByText('Running shells and commands stop')).toBeInTheDocument()
    expect(daemon.restartMismatchedDaemon).not.toHaveBeenCalled()
    await user.click(screen.getByRole('button', { name: 'Click again to restart' }))
    expect(daemon.restartMismatchedDaemon).toHaveBeenCalledWith(49)
  })

  it('types the paths of files dropped on a pane into that pane, quoted, and never runs them', async () => {
    terminal.pasted.length = 0
    daemon.loadConversations.mockResolvedValue([term(2, `${HOME}/a`)])
    renderDesktopApp()
    await screen.findByRole('region', { name: 'Shell in ~/a' })
    const pane = document.querySelector('[data-session-id="t2"]')
    expect(pane).not.toBeNull()
    document.elementFromPoint = vi.fn(() => pane)

    act(() => { terminal.drop.current?.([`${HOME}/My Shot.png`, `${HOME}/b.png`], { x: 10, y: 10 }) })

    expect(terminal.pasted).toEqual([['t2', `${HOME}/My\\ Shot.png ${HOME}/b.png `]])
  })

  it('types a drop that lands on no pane into the focused one', async () => {
    terminal.pasted.length = 0
    daemon.loadConversations.mockResolvedValue([term(2, `${HOME}/a`)])
    renderDesktopApp()
    await screen.findByRole('region', { name: 'Shell in ~/a' })
    document.elementFromPoint = vi.fn(() => null)

    act(() => { terminal.drop.current?.([`${HOME}/b.png`], { x: 1, y: 1 }) })

    expect(terminal.pasted).toEqual([['t2', `${HOME}/b.png `]])
  })

  it('types nothing while the service is unreachable', async () => {
    terminal.pasted.length = 0
    daemon.loadConversations.mockResolvedValueOnce([term(2, `${HOME}/a`)]).mockRejectedValue(new Error('connection refused'))
    const { client } = renderDesktopApp()
    await screen.findByRole('region', { name: 'Shell in ~/a' })
    await act(async () => { await client.refetchQueries({ queryKey: ['conversations'] }) })
    await act(async () => { await client.refetchQueries({ queryKey: ['conversations'] }) })
    await screen.findByText('Reconnecting…')
    document.elementFromPoint = vi.fn(() => null)

    act(() => { terminal.drop.current?.([`${HOME}/b.png`], { x: 1, y: 1 }) })

    expect(terminal.pasted).toEqual([])
  })

  it('keeps only its own keys from a focused terminal and passes the rest to the shell', async () => {
    daemon.loadConversations.mockResolvedValue([term(2, `${HOME}/a`)])
    renderDesktopApp()
    const terminal = await screen.findByRole('region', { name: 'Shell in ~/a' })

    expect(fireEvent.keyDown(terminal, { key: 'l', ctrlKey: true })).toBe(true)
    expect(fireEvent.keyDown(terminal, { key: 'c', ctrlKey: true })).toBe(true)
    // Ctrl+\ quits the program in the pane; the window's sidebar key adds Shift. Copy and paste stay the terminal's.
    expect(fireEvent.keyDown(terminal, { key: '\\', code: 'Backslash', ctrlKey: true })).toBe(true)
    for (const key of ['C', 'V']) expect(fireEvent.keyDown(terminal, { key, ctrlKey: true, shiftKey: true })).toBe(true)
    expect(fireEvent.keyDown(terminal, { key: 'Tab', shiftKey: true })).toBe(true)
    expect(fireEvent.keyDown(terminal, { key: '|', code: 'Backslash', ctrlKey: true, shiftKey: true })).toBe(false)

    // Hidden, the sidebar slides out and leaves no rail; the first pane's header offers it back.
    await waitFor(() => { expect(screen.queryByRole('navigation', { name: 'Sessions' })).not.toBeInTheDocument() })
    expect(screen.getByRole('button', { name: 'Show sidebar' })).toBeInTheDocument()
  })

  it('goes to the next session with Alt+Down, but answers no window key while Settings is open', async () => {
    const user = userEvent.setup()
    daemon.loadConversations.mockResolvedValue([term(2, `${HOME}/a`), term(3, `${HOME}/b`)])
    renderDesktopApp()
    await screen.findByRole('region', { name: 'Shell in ~/a' })

    await user.keyboard('{Control>},{/Control}')
    await screen.findByRole('dialog', { name: 'Settings' })
    await user.keyboard('{Control>}{Shift>}p{/Shift}{/Control}')
    await user.keyboard('{Alt>}{ArrowDown}{/Alt}')
    expect(screen.queryByRole('dialog', { name: 'Command palette' })).not.toBeInTheDocument()
    expect(screen.queryByRole('region', { name: 'Shell in ~/b' })).not.toBeInTheDocument()

    await user.keyboard('{Escape}')
    await waitFor(() => { expect(screen.queryByRole('dialog', { name: 'Settings' })).not.toBeInTheDocument() })
    await user.keyboard('{Alt>}{ArrowDown}{/Alt}')
    expect(await screen.findByRole('region', { name: 'Shell in ~/b' })).toBeInTheDocument()
    // The number is the row's in the sidebar, where the project opened last comes first.
    await user.keyboard('{Alt>}2{/Alt}')
    expect(await screen.findByRole('region', { name: 'Shell in ~/a' })).toBeInTheDocument()
  })

  it('gives every button in the window a name, so an icon-only one still has a tooltip', async () => {
    daemon.loadConversations.mockResolvedValue([term(2, `${HOME}/a`)])
    renderDesktopApp()
    await screen.findByRole('region', { name: 'Shell in ~/a' })

    const unnamed = Array.from(document.querySelectorAll<HTMLElement>('button, [role="switch"], [role="radio"]'))
      .filter((control) => (control.getAttribute('aria-label') ?? control.getAttribute('title') ?? control.textContent).trim() === '')
      .map((control) => control.className)
    expect(unnamed).toEqual([])
  })

  it('looks for what needs you with Ctrl+Shift+J, and ignores a bare Ctrl+J', async () => {
    const user = userEvent.setup()
    renderDesktopApp()
    await screen.findByRole('heading', { name: 'Nothing running' })

    await user.keyboard('{Control>}j{/Control}')
    expect(screen.queryByText('Nothing needs you')).not.toBeInTheDocument()
    await user.keyboard('{Control>}{Shift>}j{/Shift}{/Control}')
    expect(await screen.findByText('Nothing needs you')).toBeInTheDocument()
  })

  it('opens Settings with Ctrl+comma, changes page from the nav, traps focus and gives it back on Escape', async () => {
    const user = userEvent.setup()
    renderDesktopApp()
    const addMachine = within(await screen.findByRole('region', { name: 'Nothing running' })).getByRole('button', { name: 'Add a remote machine' })
    addMachine.focus()

    await user.keyboard('{Control>},{/Control}')
    const dialog = screen.getByRole('dialog', { name: 'Settings' })
    expect(dialog).toHaveAttribute('role', 'dialog')
    expect(within(dialog).getByRole('button', { name: /General/ })).toHaveFocus()

    await user.click(within(dialog).getByRole('button', { name: 'Terminal' }))
    expect(within(dialog).getByRole('heading', { name: 'Terminal' })).toBeInTheDocument()
    await user.click(within(dialog).getByRole('button', { name: 'Hotkeys' }))
    expect(within(dialog).getByRole('group', { name: 'Alt Shift −' }).querySelectorAll('kbd')).toHaveLength(3)

    within(dialog).getByRole('button', { name: 'Close settings' }).focus()
    const focusables = dialog.querySelectorAll<HTMLElement>('button:not([disabled]), input:not([disabled])')
    focusables[focusables.length - 1]?.focus()
    await user.tab()
    expect(focusables[0]).toHaveFocus()

    await user.keyboard('{Escape}')
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument()
    expect(addMachine).toHaveFocus()
  })
})

describe('desktop overlays and pane tools', () => {
  const root = `${HOME}/code/maiker`
  const at = (pane: number, extra: Partial<Conversation> = {}) => inRepo(pane, root, `${root}/p${String(pane)}`, extra)

  beforeEach(() => {
    vi.clearAllMocks()
    window.localStorage.clear()
    setSettings()
    daemon.defaultSessionFolder.mockResolvedValue(HOME)
    daemon.startShellSession.mockResolvedValue(undefined)
    daemon.sendTerminalInput.mockResolvedValue(undefined)
    daemon.loadConversations.mockResolvedValue([])
  })

  it('undoes and redoes typing in a text box of the desktop window, where the Linux web view has no undo of its own', async () => {
    const user = userEvent.setup()
    daemon.loadConversations.mockResolvedValue([term(2, `${HOME}/a`)])
    renderDesktopApp()
    await screen.findByRole('region', { name: 'Shell in ~/a' })

    await user.keyboard('{Control>}{Shift>}p{/Shift}{/Control}')
    const box = within(await screen.findByRole('dialog', { name: 'Command palette' })).getByRole('combobox')
    await user.type(box, 'codex')
    await user.keyboard('{Control>}z{/Control}')
    expect(box).toHaveValue('')
    await user.keyboard('{Control>}{Shift>}z{/Shift}{/Control}')
    expect(box).toHaveValue('codex')
  })

  it('opens the palette with Ctrl+Shift+P, finds a session by typing, opens it with Enter and closes with Escape', async () => {
    const user = userEvent.setup()
    daemon.loadConversations.mockResolvedValue([term(2, `${HOME}/a`), term(3, `${HOME}/b`, { agent: 'codex' })])
    renderDesktopApp()
    await screen.findByRole('region', { name: 'Shell in ~/a' })

    await user.keyboard('{Control>}{Shift>}p{/Shift}{/Control}')
    const dialog = await screen.findByRole('dialog', { name: 'Command palette' })
    await user.type(within(dialog).getByRole('combobox'), 'codex')
    await user.click(within(dialog).getByRole('option', { name: /codex · b/ }))

    expect(screen.queryByRole('dialog', { name: 'Command palette' })).not.toBeInTheDocument()
    expect(await screen.findByRole('region', { name: 'Shell in ~/b' })).toBeInTheDocument()

    await user.keyboard('{Control>}{Shift>}p{/Shift}{/Control}')
    expect(await screen.findByRole('dialog', { name: 'Command palette' })).toBeInTheDocument()
    await user.keyboard('{Escape}')
    expect(screen.queryByRole('dialog', { name: 'Command palette' })).not.toBeInTheDocument()
  })

  it('shows a card when a session you are not in needs you, and Allow types the answer', async () => {
    const user = userEvent.setup()
    const focus = vi.spyOn(document, 'hasFocus').mockReturnValue(true)
    try {
      daemon.loadConversations.mockResolvedValueOnce([at(2), at(3, { status: 'working' })])
      const { client } = renderDesktopApp()
      await screen.findByRole('navigation', { name: 'Sessions' })
      daemon.loadConversations.mockResolvedValue([at(2), at(3, { status: 'needs-you', details: { asking: '$ git push origin main', interrupted: null, timeline: [], usage: { context: null, cost: null, tokens: null } } })])
      await act(async () => { await client.refetchQueries({ queryKey: ['conversations'] }) })

      // The window sees the status change and raises the card itself; the daemon's own alert for the same event replaces it, never stacks.
      const card = (await screen.findByText(/needs you$/, { ignore: '.sr-only, script, style' })).closest('.mx-toast')
      expect(card).not.toBeNull()
      act(() => { alerts.emit?.({ machine: LOCAL_MACHINE, term: 3, status: 'blocked' }) })
      expect(screen.getAllByText(/needs you$/, { ignore: '.sr-only, script, style' })).toHaveLength(1)
      expect(card).toHaveTextContent('$ git push origin main')
      expect(within(card as HTMLElement).getAllByRole('button').map((button) => button.getAttribute('aria-label') ?? button.textContent)).toEqual(['Allow', 'Open session', 'Dismiss'])

      await user.click(within(card as HTMLElement).getByRole('button', { name: 'Allow' }))
      expect(daemon.sendTerminalInput).toHaveBeenCalledWith(expect.objectContaining({ id: 't3' }), 'y')
    } finally {
      focus.mockRestore()
    }
  })

  it('Allow on a Claude session sends 1, the key its permission menu takes, not y', async () => {
    const user = userEvent.setup()
    const focus = vi.spyOn(document, 'hasFocus').mockReturnValue(true)
    try {
      daemon.loadConversations.mockResolvedValueOnce([at(2), at(3, { status: 'working', agent: 'claude' })])
      const { client } = renderDesktopApp()
      await screen.findByRole('navigation', { name: 'Sessions' })
      daemon.loadConversations.mockResolvedValue([at(2), at(3, { status: 'needs-you', agent: 'claude', details: { asking: '', ask: { tool: 'Bash', detail: 'git push origin main', answerable: true }, interrupted: null, timeline: [], usage: { context: null, cost: null, tokens: null } } })])
      await act(async () => { await client.refetchQueries({ queryKey: ['conversations'] }) })

      const card = (await screen.findByText(/needs you$/, { ignore: '.sr-only, script, style' })).closest('.mx-toast')
      expect(card).not.toBeNull()
      expect(card).toHaveTextContent('Wants to run git push origin main')
      await user.click(within(card as HTMLElement).getByRole('button', { name: 'Allow' }))
      expect(daemon.sendTerminalInput).toHaveBeenCalledWith(expect.objectContaining({ id: 't3' }), '1')
    } finally {
      focus.mockRestore()
    }
  })

  it('marks a finished session seen once you are in it', async () => {
    daemon.loadConversations.mockResolvedValue([term(2, `${HOME}/a`, { status: 'done' })])
    renderDesktopApp()
    await screen.findByRole('region', { name: 'Shell in ~/a' })
    act(() => { window.dispatchEvent(new Event('focus')) })

    await waitFor(() => { expect(daemon.markSeenOnDaemon).toHaveBeenCalledWith({ id: 't2' }) })
  })

  it('does not mark a needs-you session seen just because you are in it', async () => {
    daemon.loadConversations.mockResolvedValue([term(2, `${HOME}/a`, { status: 'needs-you' })])
    renderDesktopApp()
    await screen.findByRole('region', { name: 'Shell in ~/a' })
    act(() => { window.dispatchEvent(new Event('focus')) })

    expect(daemon.markSeenOnDaemon).not.toHaveBeenCalled()
  })

  it('greets a first launch, saves the choices, ends ready to start with no project and the side-panel tip, and never greets again', async () => {
    const user = userEvent.setup()
    window.localStorage.removeItem('maiker.gui.settings.v1')
    window.localStorage.removeItem('maiker.gui.sidePanelTip.v1')
    daemon.defaultSessionFolder.mockResolvedValue(HOME)
    daemon.agentsInstalled.mockResolvedValue(['claude'])
    const app = renderDesktopApp({ firstRun: true })

    const dialog = await screen.findByRole('dialog', { name: 'Set up Maiker' })
    // The mark draws first; any key skips to the window.
    await user.keyboard('{Enter}')
    expect(await within(dialog).findByRole('heading', { name: 'Welcome to Maiker' })).toBeInTheDocument()
    // Global shortcuts are ignored while it is open.
    await user.keyboard('{Control>}{Shift>}p{/Shift}{/Control}')
    expect(screen.queryByRole('dialog', { name: 'Command palette' })).not.toBeInTheDocument()

    await user.click(within(dialog).getByRole('button', { name: 'Continue' }))
    await user.click(await within(dialog).findByRole('radio', { name: /Terminal/ }))
    await user.click(within(dialog).getByRole('button', { name: 'Start' }))
    expect(screen.queryByRole('dialog', { name: 'Set up Maiker' })).not.toBeInTheDocument()
    const empty = await screen.findByRole('region', { name: 'Nothing running' })
    expect(await within(empty).findByRole('button', { name: /^Start .+ in No project$/ })).toBeInTheDocument()
    expect(screen.queryByRole('dialog', { name: 'Open a project' })).not.toBeInTheDocument()
    expect(screen.getByRole('status', { name: 'Side panel tip', hidden: true })).toBeInTheDocument()
    expect(JSON.parse(window.localStorage.getItem('maiker.gui.settings.v1') ?? '{}')).toMatchObject({ openSessionsIn: 'terminal' })

    app.unmount()
    renderDesktopApp({ firstRun: true })
    await screen.findByRole('heading', { name: 'Nothing running' })
    expect(screen.queryByRole('dialog', { name: 'Set up Maiker' })).not.toBeInTheDocument()
  })

  it('skips the setup with Escape, opening nothing, and does not greet a window that already has settings', async () => {
    const user = userEvent.setup()
    window.localStorage.removeItem('maiker.gui.settings.v1')
    renderDesktopApp({ firstRun: true })
    const dialog = await screen.findByRole('dialog', { name: 'Set up Maiker' })

    // The first Escape is the drawing's; the second is Skip.
    await user.keyboard('{Escape}')
    await within(dialog).findByRole('heading', { name: 'Welcome to Maiker' })
    await user.keyboard('{Escape}')
    expect(screen.queryByRole('dialog', { name: 'Set up Maiker' })).not.toBeInTheDocument()
    expect(screen.queryByRole('dialog', { name: 'Open a project' })).not.toBeInTheDocument()

    window.localStorage.removeItem('maiker.gui.welcomed.v1')
    window.localStorage.setItem('maiker.gui.settings.v1', JSON.stringify({ spinner: 'bars' }))
    cleanup()
    renderDesktopApp({ firstRun: true })
    await screen.findByRole('heading', { name: 'Nothing running' })
    expect(screen.queryByRole('dialog', { name: 'Set up Maiker' })).not.toBeInTheDocument()
  })

  it('hides the sidebar in focus mode and brings it back with Escape', async () => {
    const user = userEvent.setup()
    daemon.loadConversations.mockResolvedValue([at(2), at(3, { status: 'needs-you' })])
    renderDesktopApp()
    await screen.findByRole('navigation', { name: 'Sessions' })

    await user.keyboard('{Control>}.{/Control}')
    const pill = await screen.findByRole('status', { name: '' }, { timeout: 1000 }).catch(() => null)
    expect(pill ?? document.querySelector('.mx-focus-pill')).not.toBeNull()
    expect(screen.queryByRole('navigation', { name: 'Sessions' })).not.toBeInTheDocument()
    expect(document.querySelector('.mx-focus-pill')).toHaveTextContent('1 need you elsewhere')

    await user.keyboard('{Escape}')
    expect(await screen.findByRole('navigation', { name: 'Sessions' })).toBeInTheDocument()
  })

  it('moves a session dragged from the sidebar into a pane, and the old one keeps running', async () => {
    daemon.loadConversations.mockResolvedValue([term(2, `${HOME}/a`), term(3, `${HOME}/b`)])
    renderDesktopApp()
    const pane = await screen.findByRole('region', { name: /^Terminal 1: / })
    const row = screen.getByRole('button', { name: 'b, shell, idle' })
    fireEvent.pointerDown(row, { button: 0, clientX: 5, clientY: 5 })
    fireEvent.pointerMove(window, { clientX: 40, clientY: 40 })
    fireEvent.pointerMove(pane, { clientX: 300, clientY: 200 })
    expect(pane).toHaveClass('is-drop-target')
    fireEvent.pointerUp(pane, { clientX: 300, clientY: 200 })

    expect(await screen.findByRole('region', { name: 'Shell in ~/b' })).toBeInTheDocument()
    expect(daemon.archiveConversationOnDaemon).not.toHaveBeenCalled()
  })

  it('broadcasts typing from one pane to the tab\'s idle panes only', async () => {
    const user = userEvent.setup()
    setSettings()
    daemon.loadConversations.mockResolvedValue([at(2), at(7), at(8, { status: 'working' })])
    seedArrangement('t2', 't7')
    renderDesktopApp()
    await screen.findByRole('region', { name: /^Terminal 2:/ })

    // Broadcast has no key: it is one of the command palette's actions.
    const fromPalette = async () => {
      await user.keyboard('{Control>}{Shift>}p{/Shift}{/Control}')
      const dialog = await screen.findByRole('dialog', { name: 'Command palette' })
      await user.type(within(dialog).getByRole('combobox'), 'broadcast')
      await user.click(within(dialog).getByRole('option', { name: /broadcast/i }))
    }
    await fromPalette()

    expect(await screen.findAllByText('◉ Broadcast')).toHaveLength(2)
    await fromPalette()
    await waitFor(() => { expect(screen.queryByText('◉ Broadcast')).not.toBeInTheDocument() })
  })
})

describe('the Chat view, agent starts and the terminal under a chat', () => {
  const claude = (pane: number, cwd: string) => term(pane, cwd, { agent: 'claude', status: 'idle' })

  beforeEach(() => {
    vi.clearAllMocks()
    window.localStorage.clear()
    daemon.defaultSessionFolder.mockResolvedValue(HOME)
    daemon.startShellSession.mockResolvedValue(undefined)
    daemon.startAgentSession.mockResolvedValue(undefined)
    daemon.sendTerminalInput.mockResolvedValue(undefined)
    daemon.agentsInstalled.mockResolvedValue(['claude', 'codex', 'opencode'])
    daemon.loadConversations.mockResolvedValue([])
    daemon.daemonSaidRemoved.mockImplementation(() => false)
  })

  it('leaves a plain Ctrl+letter to the chat box and takes the window\'s own keys from it', async () => {
    setSettings({ openSessionsIn: 'chat' })
    const user = userEvent.setup()
    daemon.loadConversations.mockResolvedValue([claude(5, `${HOME}/a`)])
    renderDesktopApp()
    await screen.findByRole('button', { name: 'a, 1 session' })
    await user.keyboard('{Control>}{Shift>}t{/Shift}{/Control}')
    const box = within(await screen.findByRole('region', { name: 'New session' })).getByRole('textbox', { name: /^Message / })
    await user.click(box)

    for (const letter of ['k', 'o', 'w', 'f']) await user.keyboard(`{Control>}${letter}{/Control}`)
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument()
    expect(screen.getByRole('region', { name: 'New session' })).toBeInTheDocument()
    expect(box).toHaveFocus()

    await user.keyboard('{Control>}{Shift>}p{/Shift}{/Control}')
    expect(await screen.findByRole('dialog', { name: 'Command palette' })).toBeInTheDocument()
  })

  it('opens the draft in the project of the session in front from New session, and starts nothing until the first message is sent', async () => {
    setSettings({ openSessionsIn: 'chat' })
    const user = userEvent.setup()
    daemon.loadConversations.mockResolvedValue([claude(5, `${HOME}/a`)])
    renderDesktopApp()
    await screen.findByRole('button', { name: 'a, 1 session' })

    await user.keyboard('{Control>}{Shift>}t{/Shift}{/Control}')

    const draft = await screen.findByRole('region', { name: 'New session' })
    expect(within(draft).getByRole('heading', { name: 'What should we build in a?' })).toBeInTheDocument()
    expect(within(draft).getByRole('button', { name: `${HOME}/a: a` })).toBeInTheDocument()
    expect(screen.queryByRole('dialog', { name: 'Open a project' })).not.toBeInTheDocument()
    expect(daemon.startAgentSession).not.toHaveBeenCalled()

    // What the daemon lists once it has started the chat: a conversation of its own, with no pane.
    const chat: Conversation = { id: '5', generation: 1, execution: 'Structured', title: 'fix the cart', named: true, project: 'a', folder: `${HOME}/a`, cwd: `${HOME}/a`, repo: null, branch: 'working tree', provider: 'Claude', status: 'idle', updated: null, model: '', permission: '', context: null, nativePane: null, hasDiff: false, agent: 'claude', process: 'claude', chat: { conversation: 5, generation: 1 }, details: { asking: '', interrupted: null, timeline: [], usage: { context: null, cost: null, tokens: null } } }
    daemon.loadConversations.mockResolvedValue([chat])
    daemon.startChatSession.mockResolvedValue({ id: 5, generation: 1 })
    daemon.renameConversationOnDaemon.mockResolvedValue(undefined)
    daemon.submitMessage.mockResolvedValue(null)
    await user.type(within(draft).getByRole('textbox', { name: /^Message / }), 'fix the cart{Enter}')

    // ADR 0020: the Chat view starts a chat the daemon owns, never the agent's terminal program.
    await waitFor(() => { expect(daemon.startChatSession).toHaveBeenCalledWith(`${HOME}/a`, 'claude', null, expect.stringMatching(/^(workspace-write|full-access)$/), 0) })
    expect(daemon.startAgentSession).not.toHaveBeenCalled()
    expect(daemon.startShellSession).not.toHaveBeenCalled()
    // The chat it started is listed and is what the window shows: it must never run where nobody sees it.
    await waitFor(() => { expect(screen.queryByRole('region', { name: 'New session' })).not.toBeInTheDocument() })
    expect(await screen.findByRole('button', { name: /^fix the cart, claude/ })).toBeInTheDocument()
    expect(screen.getByRole('textbox', { name: 'Message Claude' })).toBeInTheDocument()
  })

  // A chat the daemon lists once it has started it from the draft: a conversation of its own, with no pane.
  const startedChat = (id: number, folder: string): Conversation => ({ id: String(id), generation: 1, execution: 'Structured', title: 'fix the cart', named: true, project: 'a', folder, cwd: folder, repo: null, branch: 'working tree', provider: 'Claude', status: 'working', updated: null, model: '', permission: '', context: null, nativePane: null, hasDiff: false, agent: 'claude', process: 'claude', chat: { conversation: id, generation: 1 }, details: { asking: '', interrupted: null, timeline: [], usage: { context: null, cost: null, tokens: null } } })
  /**
   * Panes glide as in the desktop web view: the browser runs the change a frame after it was asked for, and the glide ends
   * after that. Returns the undo.
   */
  const glideLikeTheWebView = () => {
    // Only the part of a View Transition that `movePanes` reads.
    const doc = document as unknown as { startViewTransition?: (update: () => void) => { finished: Promise<void> } }
    // The glide asks whether motion is reduced, which this test window cannot answer on its own.
    const before = Object.getOwnPropertyDescriptor(window, 'matchMedia')
    Object.defineProperty(window, 'matchMedia', { configurable: true, writable: true, value: (query: string) => ({ matches: false, media: query, addEventListener: () => undefined, removeEventListener: () => undefined }) })
    doc.startViewTransition = (update) => ({ finished: new Promise((resolve) => { setTimeout(() => { update(); resolve() }, GLIDE_FRAME_MS) }) })
    return () => {
      delete doc.startViewTransition
      if (before === undefined) delete (window as { matchMedia?: unknown }).matchMedia
      else Object.defineProperty(window, 'matchMedia', before)
    }
  }
  /** Opens the draft beside a running session and sends it; the daemon starts chat 6 and lists it from then on. */
  const sendFromDraft = async (user: ReturnType<typeof userEvent.setup>) => {
    daemon.loadConversations.mockResolvedValue([claude(5, `${HOME}/a`)])
    renderDesktopApp()
    await screen.findByRole('button', { name: 'a, 1 session' })
    await user.keyboard('{Control>}{Shift>}t{/Shift}{/Control}')
    const draft = await screen.findByRole('region', { name: 'New session' })
    daemon.startChatSession.mockImplementation(() => {
      daemon.loadConversations.mockResolvedValue([claude(5, `${HOME}/a`), startedChat(6, `${HOME}/a`)])
      return Promise.resolve({ id: 6, generation: 1 })
    })
    daemon.renameConversationOnDaemon.mockResolvedValue(undefined)
    daemon.submitMessage.mockResolvedValue(null)
    await user.type(within(draft).getByRole('textbox', { name: /^Message / }), 'fix the cart{Enter}')
    await waitFor(() => { expect(screen.queryByRole('region', { name: 'New session' })).not.toBeInTheDocument() })
    const pane = document.querySelector<HTMLElement>('.mx-pane[data-session-id="6"]')
    if (pane === null) throw new Error('the started chat has no pane')
    return pane
  }

  it('keeps the message sent from the draft where it was when the chat takes over, with no skeleton before the history has it', async () => {
    setSettings({ openSessionsIn: 'chat' })
    const pane = await sendFromDraft(userEvent.setup())

    // The draft drew the message and the working line; the chat draws the same at once, not a skeleton and then the message.
    expect(within(pane).getByLabelText('Sending')).toHaveTextContent('fix the cart')
    await new Promise((resolve) => { setTimeout(resolve, 300) })
    expect(within(pane).queryByRole('status', { name: 'Reading the conversation' })).not.toBeInTheDocument()
    expect(within(pane).getByLabelText('Sending')).toHaveTextContent('fix the cart')
    // The start sent it once; the chat does not send it again.
    expect(daemon.submitMessage).toHaveBeenCalledTimes(1)
  })

  it('gives the keys to the draft\'s box when it opens, and to the started chat\'s box once it is shown', async () => {
    setSettings({ openSessionsIn: 'chat' })
    const undo = glideLikeTheWebView()
    try {
      const user = userEvent.setup()
      daemon.loadConversations.mockResolvedValue([claude(5, `${HOME}/a`)])
      renderDesktopApp()
      await screen.findByRole('button', { name: 'a, 1 session' })
      await user.keyboard('{Control>}{Shift>}t{/Shift}{/Control}')
      const draft = await screen.findByRole('region', { name: 'New session' })
      await waitFor(() => { expect(within(draft).getByRole('textbox', { name: /^Message / })).toHaveFocus() })
      daemon.startChatSession.mockImplementation(() => {
        daemon.loadConversations.mockResolvedValue([claude(5, `${HOME}/a`), startedChat(6, `${HOME}/a`)])
        return Promise.resolve({ id: 6, generation: 1 })
      })
      daemon.renameConversationOnDaemon.mockResolvedValue(undefined)
      daemon.submitMessage.mockResolvedValue(null)
      await user.keyboard('fix the cart{Enter}')
      await waitFor(() => { expect(document.querySelector('.mx-pane[data-session-id="6"]')).not.toBeNull() })
      const pane = document.querySelector<HTMLElement>('.mx-pane[data-session-id="6"]')
      if (pane === null) throw new Error('the started chat has no pane')
      await waitFor(() => { expect(within(pane).getByRole('textbox', { name: 'Message Claude' })).toHaveFocus() })
      await user.keyboard('and the tests')
      expect(within(pane).getByRole('textbox', { name: 'Message Claude' })).toHaveValue('and the tests')
    } finally {
      undo()
    }
  })

  it('does not show the empty draft again while the started chat glides in', async () => {
    setSettings({ openSessionsIn: 'chat' })
    const undo = glideLikeTheWebView()
    try {
      let emptyAgain = false
      const watch = new MutationObserver(() => { if (screen.queryByRole('heading', { name: 'What should we build in a?' }) !== null) emptyAgain = true })
      const user = userEvent.setup()
      daemon.loadConversations.mockResolvedValue([claude(5, `${HOME}/a`)])
      renderDesktopApp()
      await screen.findByRole('button', { name: 'a, 1 session' })
      await user.keyboard('{Control>}{Shift>}t{/Shift}{/Control}')
      const draft = await screen.findByRole('region', { name: 'New session' })
      daemon.startChatSession.mockImplementation(() => {
        daemon.loadConversations.mockResolvedValue([claude(5, `${HOME}/a`), startedChat(6, `${HOME}/a`)])
        return Promise.resolve({ id: 6, generation: 1 })
      })
      daemon.renameConversationOnDaemon.mockResolvedValue(undefined)
      daemon.submitMessage.mockResolvedValue(null)
      await user.type(within(draft).getByRole('textbox', { name: /^Message / }), 'fix the cart')
      watch.observe(document.body, { childList: true, subtree: true })
      await user.keyboard('{Enter}')
      await waitFor(() => { expect(document.querySelector('.mx-pane[data-session-id="6"]')).not.toBeNull() })
      watch.disconnect()
      expect(emptyAgain).toBe(false)
    } finally {
      undo()
    }
  })

  it('runs an agent without a chat, OpenCode, in a new shell, typed and entered, from the palette', async () => {
    setSettings({ openSessionsIn: 'chat' })
    const user = userEvent.setup()
    renderDesktopApp()
    await screen.findByRole('heading', { name: 'Nothing running' })
    daemon.loadConversations.mockResolvedValue([term(5, HOME)])

    await user.keyboard('{Control>}{Shift>}p{/Shift}{/Control}')
    const box = within(await screen.findByRole('dialog', { name: 'Command palette' })).getByRole('combobox')
    await user.type(box, 'Start OpenCode{Enter}')

    await waitFor(() => { expect(daemon.sendTerminalInput).toHaveBeenCalledWith({ id: 't5', generation: 0 }, 'opencode\r') })
    expect(daemon.startAgentSession).not.toHaveBeenCalled()
  })

  it('shows no plain shell in the Chat view: not in the sidebar and not as a pane, and it is back in the Terminal view', async () => {
    setSettings({ openSessionsIn: 'chat' })
    daemon.loadConversations.mockResolvedValue([term(2, `${HOME}/a`), claude(3, `${HOME}/b`)])
    renderDesktopApp()

    await screen.findByRole('button', { name: 'New session, claude, idle' })
    expect(screen.queryByRole('region', { name: 'Shell in ~/a' })).not.toBeInTheDocument()
    expect(screen.queryByRole('button', { name: /^a, shell/ })).not.toBeInTheDocument()
    expect(daemon.startShellSession).not.toHaveBeenCalled()
  })

  it('keeps an agent started in a terminal a terminal in the Chat view', async () => {
    setSettings({ openSessionsIn: 'chat' })
    daemon.loadConversations.mockResolvedValue([claude(3, `${HOME}/b`)])
    renderDesktopApp()

    const pane = await screen.findByRole('region', { name: /^Terminal 1: ~\/b/ })
    expect(within(pane).getByRole('region', { name: 'Shell in ~/b' })).toBeInTheDocument()
    expect(within(pane).queryByRole('region', { name: 'Chat' })).not.toBeInTheDocument()
  })

  it('gives a chat pane a header with only its close button, and Rename and Close session on a right-click of it', async () => {
    setSettings({ openSessionsIn: 'chat' })
    const user = userEvent.setup()
    daemon.loadConversations.mockResolvedValue([startedChat(3, `${HOME}/b`)])
    renderDesktopApp()

    const pane = await screen.findByRole('region', { name: /^Terminal 1: ~\/b/ })
    const close = within(pane).getByRole('button', { name: 'Close session' })
    for (const name of ['More pane actions', 'Split right', 'Split down']) expect(within(pane).queryByRole('button', { name })).not.toBeInTheDocument()

    const header = close.parentElement
    if (header === null) throw new Error('the close button has no header')
    fireEvent.contextMenu(header)
    const menu = await screen.findByRole('menu')
    expect(within(menu).getAllByRole('menuitem')).toHaveLength(2)
    expect(within(menu).getByRole('menuitem', { name: /^Close session/ })).toBeInTheDocument()
    await user.click(within(menu).getByRole('menuitem', { name: /^Rename/ }))
    expect(await screen.findByRole('dialog', { name: /Rename/ })).toBeInTheDocument()
  })

  it('offers no terminal in the command palette in the Chat view, and opens the chat\'s own on the Terminal key', async () => {
    setSettings({ openSessionsIn: 'chat' })
    const user = userEvent.setup()
    daemon.loadConversations.mockResolvedValue([claude(2, `${HOME}/a`)])
    renderDesktopApp()
    await screen.findByRole('button', { name: 'New session, claude, idle' })

    await user.click(screen.getByRole('button', { name: /Commands/ }))
    const palette = await screen.findByRole('dialog', { name: 'Command palette' })
    // A loose shell is the Terminal view's; in the Chat view a chat's terminal is its own, on its key.
    expect(within(palette).queryByRole('option', { name: /terminal/i })).not.toBeInTheDocument()
    await user.keyboard('{Escape}')
    await user.keyboard('{Control>}`{/Control}')

    await waitFor(() => { expect(daemon.startShellSession).toHaveBeenCalledWith(`${HOME}/a`) })
  })

  it('shows and hides the side panel from the one title-bar button, which says whether it is showing', async () => {
    setSettings({ openSessionsIn: 'terminal' })
    const user = userEvent.setup()
    daemon.loadConversations.mockResolvedValue([term(2, `${HOME}/a`)])
    renderDesktopApp()
    await screen.findByRole('region', { name: 'Shell in ~/a' })
    const button = screen.getByRole('button', { name: 'Side panel' })
    expect(button).toHaveAttribute('aria-pressed', 'false')

    await user.click(button)
    expect(await screen.findByRole('complementary', { name: 'Side panel' })).toBeInTheDocument()
    expect(button).toHaveAttribute('aria-pressed', 'true')

    await user.click(button)
    await waitFor(() => { expect(screen.queryByRole('complementary', { name: 'Side panel' })).not.toBeInTheDocument() })
    expect(button).toHaveAttribute('aria-pressed', 'false')
  })

  it('opens the command palette and the shortcut sheet from the status bar hints', async () => {
    setSettings({ openSessionsIn: 'terminal' })
    const user = userEvent.setup()
    daemon.loadConversations.mockResolvedValue([term(2, `${HOME}/a`)])
    renderDesktopApp()
    await screen.findByRole('region', { name: 'Shell in ~/a' })
    const bar = within(screen.getByRole('contentinfo', { name: 'Status bar' }))

    await user.click(bar.getByRole('button', { name: /Commands/ }))
    expect(await screen.findByRole('dialog', { name: 'Command palette' })).toBeInTheDocument()
    await user.keyboard('{Escape}')
    await waitFor(() => { expect(screen.queryByRole('dialog', { name: 'Command palette' })).not.toBeInTheDocument() })

    await user.click(bar.getByRole('button', { name: /Shortcuts/ }))
    expect(await screen.findByRole('dialog', { name: 'Keyboard shortcuts' })).toBeInTheDocument()
  })

  it('closes the pane of a session the daemon says has left, instead of keeping it beside an empty sidebar', async () => {
    setSettings({ openSessionsIn: 'terminal' })
    daemon.loadConversations.mockResolvedValue([term(2, `${HOME}/a`)])
    const { client } = renderDesktopApp()
    await screen.findByRole('region', { name: 'Shell in ~/a' })

    daemon.daemonSaidRemoved.mockImplementation((id) => id === 't2')
    daemon.loadConversations.mockResolvedValue([])
    await act(async () => { await client.refetchQueries({ queryKey: ['conversations'] }) })

    await screen.findByRole('heading', { name: 'Nothing running' })
    expect(screen.queryByRole('region', { name: /^Terminal \d/ })).not.toBeInTheDocument()
  })
})

function renderDesktopApp({ firstRun = false }: { firstRun?: boolean } = {}) {
  // Only a first run is greeted; every other test starts as an ordinary launch.
  if (!firstRun) window.localStorage.setItem('maiker.gui.welcomed.v1', '1')
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  // The window's real entry, as `main.tsx` renders it: what is installed there (undo and redo) is under test too.
  const view = render(
    <QueryClientProvider client={client}>
      <Root />
    </QueryClientProvider>,
  )
  return { client, unmount: view.unmount }
}
