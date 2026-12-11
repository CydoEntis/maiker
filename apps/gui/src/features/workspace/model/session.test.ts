import { describe, expect, it, vi } from 'vitest'
import type { Conversation } from '@/data/preview'
import { hasFault, displayName, folderNameOf, helpersOnly, inCreationOrder, keepLabels, limitedWord, nextResumeAt, processName, takesKeys, tildePath, toSessionView, truncatePrompt } from './session'
import { markSeen, START_SETTLE_MS, trackSessions } from './tracking'
import { bypassFor, knownStartFolder, resolveStartFolder } from './startFolder'

vi.mock('@/api/daemon', () => ({
  terminalOf: (id: string) => Number(id.slice(1)),
}))

const HOME = '/home/casey'

function conversation(pane: number, cwd: string, extra: Partial<Conversation> = {}): Conversation {
  return { id: `t${String(pane)}`, generation: 0, kind: 'terminal', title: '', project: '', folder: cwd, cwd, repo: null, branch: 'working tree', provider: 'Codex', status: 'idle', updated: null, model: '', permission: '', context: null, nativePane: pane, hasDiff: false, agent: null, ...extra }
}

const repo = (pane: number, root: string, cwd: string, extra: Partial<Conversation> = {}) => conversation(pane, cwd, { folder: root, repo: root.split('/').at(-1) ?? null, branch: 'main', ...extra })

describe('session view', () => {
  it('counts the helpers that keep a session working only once the agent itself is at its prompt', () => {
    const helper = (id: string, state: 'Working' | 'Completed') => ({ id, name: 'maiker:builder', state, task: null, startedAt: 1, updatedAt: 1, latest: null, result: null })
    const pane = (ownTurnOver: boolean) => conversation(1, HOME, { agent: 'claude', details: { ownTurnOver, subagents: [helper('a', 'Working'), helper('b', 'Working'), helper('c', 'Completed')] } } as Partial<Conversation>)
    expect(helpersOnly(pane(true), 'working')).toBe(2)
    expect(helpersOnly(pane(false), 'working')).toBe(0)
    expect(helpersOnly(pane(true), 'done')).toBe(0)
  })

  it('writes the home folder as ~', () => {
    expect(tildePath(HOME, HOME)).toBe('~')
    expect(tildePath(`${HOME}/code/`, HOME)).toBe('~/code')
    expect(tildePath('/etc', HOME)).toBe('/etc')
    expect(tildePath('C:\\Users\\casey\\dev', 'C:\\Users\\casey')).toBe('~/dev')
  })

  it('names a shell by where it is within its repo, or by its ~ path outside one', () => {
    expect(toSessionView(repo(1, `${HOME}/maiker`, `${HOME}/maiker`), HOME)).toMatchObject({ title: 'main', promptPath: 'maiker', repoName: 'maiker', branch: 'main', process: 'shell' })
    expect(toSessionView(repo(1, `${HOME}/maiker`, `${HOME}/maiker/crates/maitty-core/src`), HOME)).toMatchObject({ title: 'maitty-core/src', promptPath: 'maiker/crates/maitty-core/src' })
    expect(toSessionView(conversation(1, `${HOME}/Downloads`, { agent: 'codex' }), HOME)).toMatchObject({ title: '~/Downloads', repoName: null, branch: null, process: 'codex' })
    // The worktree mark follows the pane the daemon says is in a linked worktree.
    expect(toSessionView(conversation(1, `${HOME}/wt`, { linked: true }), HOME).worktree).toBe(true)
    expect(toSessionView(conversation(1, `${HOME}/wt`), HOME).worktree).toBe(false)
  })

  it('calls a session by the name you gave it, else by where it is', () => {
    const unnamed = toSessionView(conversation(1, `${HOME}/maiker`), HOME)
    const named = toSessionView(conversation(2, `${HOME}/maiker`, { named: true, title: '  Login fix ' }), HOME)
    expect(unnamed.name).toBeNull()
    expect(displayName(unnamed)).toBe('~/maiker')
    expect(named.name).toBe('Login fix')
    expect(displayName(named)).toBe('Login fix')
    expect(toSessionView(conversation(3, HOME, { named: true, title: '   ' }), HOME).name).toBeNull()
  })

  it('shortens a prompt to one readable line', () => {
    expect(truncatePrompt('  Fix   the login\n redirect  ')).toBe('Fix the login redirect')
    expect(truncatePrompt('a'.repeat(300))).toHaveLength(160)
    expect(truncatePrompt('a'.repeat(300)).endsWith('…')).toBe(true)
    expect(truncatePrompt('short')).toBe('short')
    expect(toSessionView(conversation(1, HOME, { summary: '  Add tests ' }), HOME).lastPrompt).toBe('Add tests')
    expect(toSessionView(conversation(2, HOME), HOME).lastPrompt).toBe('')
  })

  it('names a session after what it is using, and a bare shell as shell', () => {
    expect(processName('deepseek', 'node')).toBe('deepseek')
    expect(processName(null, '/usr/bin/zsh')).toBe('shell')
    expect(processName(null, '-bash')).toBe('shell')
    expect(processName(null, 'pwsh.exe')).toBe('shell')
    expect(processName(null, 'cargo')).toBe('cargo')
    expect(processName(null, 'Node.exe')).toBe('node')
    expect(processName(null, undefined)).toBe('shell')
    expect(processName(null, '')).toBe('shell')
  })

  it('lists sessions in creation order whatever their status, and a pin changes nothing', () => {
    const sessions = [conversation(3, HOME, { status: 'needs-you' }), conversation(1, HOME, { status: 'done', pinned: true }), conversation(2, HOME, { status: 'working' })].map((item) => toSessionView(item, HOME))
    expect(inCreationOrder(sessions).map((session) => session.id)).toEqual(['t1', 't2', 't3'])
  })

  it('badges the folder by the repo root when there is one, else the shell folder', () => {
    expect(folderNameOf(toSessionView(repo(1, `${HOME}/maiker`, `${HOME}/maiker/crates`), HOME))).toBe('maiker')
    expect(folderNameOf(toSessionView(conversation(2, `${HOME}/personal/dynamic-ui`), HOME))).toBe('dynamic-ui')
  })

  it('carries the diff counts the daemon sends, zero when it sends none', () => {
    expect(toSessionView(conversation(1, HOME, { diffAdded: 104, diffRemoved: 61 }), HOME)).toMatchObject({ diffAdded: 104, diffRemoved: 61 })
    expect(toSessionView(conversation(1, HOME), HOME)).toMatchObject({ diffAdded: 0, diffRemoved: 0 })
  })
})

describe('session tracking', () => {
  const view = (status: Conversation['status'], extra: Partial<Conversation> = {}) => [toSessionView(conversation(1, HOME, { status, ...extra }), HOME)]

  it('starts the clock when this window sees a status change, and not before', () => {
    const first = trackSessions(new Map(), view('working'), new Set(), 1000)
    expect(first.tracks.get('t1')).toMatchObject({ workingSince: null, changedAt: null })
    const idle = trackSessions(first.tracks, view('idle'), new Set(), 2000)
    const working = trackSessions(idle.tracks, view('working'), new Set(), 3000)
    expect(working.tracks.get('t1')).toMatchObject({ workingSince: 3000, changedAt: 3000 })
  })

  it('marks a background session unread when it needs you or finishes, and read once shown', () => {
    const first = trackSessions(new Map(), view('working'), new Set(), 0)
    const done = trackSessions(first.tracks, view('done'), new Set(), 1)
    expect(done.tracks.get('t1')?.unread).toBe(true)
    expect(markSeen(done.tracks, new Set(['t1'])).get('t1')?.unread).toBe(false)
    const shown = trackSessions(first.tracks, view('needs-you'), new Set(['t1']), 1)
    expect(shown.tracks.get('t1')?.unread).toBe(false)
  })

  it('does not take a limit ending for a session finishing again', () => {
    const limited = (status: Conversation['status'], now: number) => [toSessionView(conversation(1, HOME, { agent: 'claude', status, details: { asking: '', interrupted: null, timeline: [], usage: { context: null, cost: null, tokens: null }, resumeAt: 100 } }), HOME, now)]
    const done = trackSessions(trackSessions(new Map(), view('working'), new Set(), 0).tracks, view('done'), new Set(), 1)
    const read = markSeen(done.tracks, new Set(['t1']))
    const held = trackSessions(read, limited('done', 50_000), new Set(), 2)
    expect(held.tracks.get('t1')).toMatchObject({ status: 'limited', unread: false })
    const back = trackSessions(held.tracks, limited('done', 100_000), new Set(), 3)
    expect(back.tracks.get('t1')).toMatchObject({ status: 'done', unread: false, changedAt: 2 })
    const working = trackSessions(held.tracks, limited('working', 100_000), new Set(), 3)
    expect(working.tracks.get('t1')).toMatchObject({ status: 'working', workingSince: 3 })
  })

  it('marks a limited session unread when it starts asking or its command fails', () => {
    const details = { asking: '', interrupted: null, timeline: [], usage: { context: null, cost: null, tokens: null }, resumeAt: 100 }
    const limited = [toSessionView(conversation(1, HOME, { agent: 'claude', status: 'done', details }), HOME, 50_000)]
    const held = trackSessions(trackSessions(new Map(), view('working'), new Set(), 0).tracks, limited, new Set(), 2)
    expect(held.tracks.get('t1')).toMatchObject({ status: 'limited', unread: false })
    const asking = trackSessions(held.tracks, view('needs-you', { agent: 'claude', details }), new Set(), 3)
    expect(asking.tracks.get('t1')).toMatchObject({ status: 'needs', unread: true, changedAt: 3 })
    const failed = trackSessions(held.tracks, view('done', { agent: 'claude', details: { ...details, exit: { code: 2, at: 10 } } }), new Set(), 3)
    expect(failed.tracks.get('t1')).toMatchObject({ status: 'error', unread: true, changedAt: 3 })
  })

  it('notices a shell moving to another repo', () => {
    const first = trackSessions(new Map(), view('idle'), new Set(), 0)
    const later = START_SETTLE_MS + 5
    const moved = trackSessions(first.tracks, [toSessionView(repo(1, `${HOME}/maiker`, `${HOME}/maiker`), HOME)], new Set(), later)
    expect(moved.moves).toEqual([{ id: 't1', from: null, to: `${HOME}/maiker` }])
    expect(moved.tracks.get('t1')?.movedAt).toBe(later)
  })

  it('does not take a new session settling into its folder, its own worktree included, for a move', () => {
    const seen = 1_000
    const first = trackSessions(new Map(), view('idle'), new Set(), seen)
    const inWorktree = [toSessionView(repo(1, `${HOME}/maiker-hi`, `${HOME}/maiker-hi`), HOME)]
    const settling = trackSessions(first.tracks, inWorktree, new Set(), seen + 2_000)
    const settled = trackSessions(settling.tracks, [toSessionView(repo(1, `${HOME}/maiker`, `${HOME}/maiker-hi`), HOME)], new Set(), seen + 4_000)
    expect([...settling.moves, ...settled.moves]).toEqual([])
    expect(settled.tracks.get('t1')).toMatchObject({ repoRoot: `${HOME}/maiker`, movedAt: null })
    // Once it has settled, going elsewhere is a move again.
    const away = trackSessions(settled.tracks, [toSessionView(repo(1, `${HOME}/shop`, `${HOME}/shop`), HOME)], new Set(), seen + START_SETTLE_MS)
    expect(away.moves).toEqual([{ id: 't1', from: `${HOME}/maiker`, to: `${HOME}/shop` }])
  })

  it('keeps what it last saw while the daemon is disconnected', () => {
    const first = trackSessions(new Map(), view('working'), new Set(), 0)
    const offline = trackSessions(first.tracks, view('unknown'), new Set(), 9)
    expect(offline.tracks.get('t1')).toBe(first.tracks.get('t1'))
  })
})

describe('start folder', () => {
  it('opens the home folder for an empty setting or ~, and expands ~/', () => {
    expect(resolveStartFolder('', HOME)).toBe(HOME)
    expect(resolveStartFolder('~', HOME)).toBe(HOME)
    expect(resolveStartFolder('~/code', HOME)).toBe(`${HOME}/code`)
    expect(resolveStartFolder('~\\dev', 'C:\\Users\\casey')).toBe('C:\\Users\\casey\\dev')
    expect(resolveStartFolder('/srv', HOME)).toBe('/srv')
  })

  it('is not known while it names the home folder and that has not been read', () => {
    expect(knownStartFolder('', '', false)).toBeNull()
    expect(knownStartFolder('~/code', '', false)).toBeNull()
    expect(knownStartFolder('/srv', '', false)).toBe('/srv')
    expect(knownStartFolder('~/code', HOME, true)).toBe(`${HOME}/code`)
  })

  it('starts a session there in the agent\'s usual mode unless one was picked for it', () => {
    expect(bypassFor(undefined, HOME, HOME)).toBe(false)
    expect(bypassFor(undefined, 'c:/Users/Me/', 'C:\\Users\\me')).toBe(false)
    expect(bypassFor(true, HOME, HOME)).toBe(true)
    expect(bypassFor(undefined, `${HOME}/shop`, HOME)).toBeUndefined()
    expect(bypassFor(undefined, HOME, '')).toBeUndefined()
  })

  it('strips markup an agent quotes and collapses whitespace in a quoted line', () => {
    expect(truncatePrompt('<task-notification>\n  <task-id>bel0</task-id>   done </task-notification>')).toBe('bel0 done')
    expect(truncatePrompt('compare a < b and c > d')).toBe('compare a < b and c > d')
  })
})

describe('an exited session', () => {
  const failed = { code: 2, at: 10 }
  it('reads as exited when the daemon reports a failed last command and nothing is running', () => {
    expect(toSessionView(conversation(1, `${HOME}/a`, { status: 'idle', details: { asking: '', interrupted: null, exit: failed, timeline: [], usage: { context: null, cost: null, tokens: null } } }), HOME).status).toBe('error')
    expect(toSessionView(conversation(1, `${HOME}/a`, { status: 'done', details: { asking: '', interrupted: null, exit: failed, timeline: [], usage: { context: null, cost: null, tokens: null } } }), HOME).status).toBe('error')
  })
  it('shows working or needs you before a failure, and idle when nothing failed', () => {
    const details = { asking: '', interrupted: null, exit: failed, timeline: [], usage: { context: null, cost: null, tokens: null } }
    expect(toSessionView(conversation(1, `${HOME}/a`, { status: 'working', details }), HOME).status).toBe('working')
    expect(toSessionView(conversation(1, `${HOME}/a`, { status: 'needs-you', details }), HOME).status).toBe('needs')
    expect(toSessionView(conversation(1, `${HOME}/a`, { status: 'idle', details: { ...details, exit: null } }), HOME).status).toBe('idle')
  })
})

describe('a session stopped by its plan limit', () => {
  const NOW = new Date(2026, 0, 5, 9, 30).getTime()
  const RESUME = new Date(2026, 0, 5, 14, 5).getTime()
  const held = (status: Conversation['status'], resumeAt: number | null, extra: Partial<Conversation> = {}) =>
    conversation(1, `${HOME}/a`, { agent: 'claude', status, details: { asking: '', interrupted: null, timeline: [], usage: { context: null, cost: null, tokens: null }, resumeAt }, ...extra })

  it('reads as limited until the time the daemon says it continues', () => {
    const view = toSessionView(held('idle', RESUME / 1000), HOME, NOW)
    expect(view.status).toBe('limited')
    expect(view.resumeAt).toBe(RESUME)
    expect(toSessionView(held('done', RESUME / 1000), HOME, NOW).status).toBe('limited')
  })

  it('names the day when it continues on another day than today', () => {
    const thursday = new Date(2026, 0, 8, 14, 5).getTime()
    expect(limitedWord(thursday, NOW)).toBe('limited until Thu 14:05')
    expect(limitedWord(new Date(2026, 0, 6, 0, 0).getTime(), new Date(2026, 0, 5, 23, 59).getTime())).toBe('limited until Tue 00:00')
    expect(limitedWord(RESUME, new Date(2026, 0, 5, 0, 0).getTime())).toBe('limited until 14:05')
  })

  it('keeps needs you, which the daemon decided, so its question can still be answered', () => {
    const view = toSessionView(held('needs-you', RESUME / 1000), HOME, NOW)
    expect(view.status).toBe('needs')
    expect(view.resumeAt).toBeNull()
  })

  it('keeps exited for a session whose last command failed', () => {
    const failed = conversation(1, `${HOME}/a`, { agent: 'claude', status: 'idle', details: { asking: '', interrupted: null, timeline: [], usage: { context: null, cost: null, tokens: null }, exit: { code: 2, at: 10 }, resumeAt: RESUME / 1000 } })
    expect(toSessionView(failed, HOME, NOW).status).toBe('error')
  })

  it('returns to the status the daemon gave once that time has passed', () => {
    const view = toSessionView(held('done', RESUME / 1000), HOME, RESUME)
    expect(view.status).toBe('done')
    expect(view.resumeAt).toBeNull()
  })

  it('returns to the status the daemon gave when the daemon clears the time', () => {
    expect(toSessionView(held('idle', null), HOME, NOW).status).toBe('idle')
    expect(toSessionView(conversation(1, `${HOME}/a`, { agent: 'claude', status: 'done' }), HOME, NOW).status).toBe('done')
  })

  it('stays working or unknown, which the daemon’s time does not speak for', () => {
    expect(toSessionView(held('working', RESUME / 1000), HOME, NOW).status).toBe('working')
    expect(toSessionView(held('unknown', RESUME / 1000, { lastKnownStatus: 'idle' }), HOME, NOW).status).toBe('unknown')
  })

  it('finds the next time a limited session continues, and none when nothing is limited', () => {
    const later = toSessionView(held('idle', RESUME / 1000 + 60), HOME, NOW)
    const sooner = toSessionView(held('idle', RESUME / 1000), HOME, NOW)
    expect(nextResumeAt([later, sooner, toSessionView(held('idle', null), HOME, NOW)])).toBe(RESUME)
    expect(nextResumeAt([toSessionView(held('working', RESUME / 1000), HOME, NOW)])).toBeNull()
  })
})

describe('labels that stay put', () => {
  const root = `${HOME}/maiker`
  const shown = toSessionView(repo(1, root, root, { branch: 'dev' }), HOME)

  it('keeps the branch and title while a pull blanks it or a rebase passes a bare commit', () => {
    const during = toSessionView(repo(1, root, root, { branch: 'working tree' }), HOME)
    expect(keepLabels(during, shown)).toMatchObject({ title: 'dev', branch: 'dev', repoName: 'maiker' })
    const rebasing = toSessionView(repo(1, root, root, { branch: '4ad0632' }), HOME)
    expect(keepLabels(rebasing, shown)).toMatchObject({ title: 'dev', branch: 'dev' })
  })

  it('follows a switch to another branch in the same folder', () => {
    const switched = toSessionView(repo(1, root, root, { branch: 'other' }), HOME)
    expect(keepLabels(switched, shown)).toMatchObject({ title: 'other', branch: 'other' })
  })

  it('follows the session into another folder', () => {
    const moved = toSessionView(repo(1, root, `${root}/crates/core`, { branch: 'dev' }), HOME)
    expect(keepLabels(moved, shown)).toBe(moved)
  })

  it('waits for the first branch instead of keeping a title with none', () => {
    const early = toSessionView(repo(1, root, root, { branch: '' }), HOME)
    const later = toSessionView(repo(1, root, root, { branch: 'dev' }), HOME)
    expect(keepLabels(later, early)).toBe(later)
  })
})

describe('a chat after a restart or with sub agents', () => {
  const chat = (details: Record<string, unknown>) => ({ chat: { conversation: 1, generation: 1 }, details }) as unknown as Parameters<typeof hasFault>[0]

  it('has a stop to announce only when the daemon says why', () => {
    expect(hasFault(chat({ stopReason: null }))).toBe(false)
    expect(hasFault(chat({ stopReason: 'Claude Code exited' }))).toBe(true)
  })
})

describe('whether a pane takes keys', () => {
  it('takes none while the service is away or while the pane is paused, so nothing lands in front of its resume', () => {
    const paused = { interrupted: { agent: 'claude', resume: 'claude --resume abc' } }
    expect(takesKeys({ interrupted: null }, true)).toBe(true)
    expect(takesKeys({ interrupted: null }, false)).toBe(false)
    expect(takesKeys(paused, true)).toBe(false)
  })
})
