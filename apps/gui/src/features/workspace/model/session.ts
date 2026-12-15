import { machineLabel } from '@/data/machineNicknames'
import { terminalOf } from '@/api/daemon'
import type { Conversation, PermissionAsk, TerminalDetails } from '@/data/preview'
import type { Check } from '@/features/inspect/checks'
import type { PullRequest } from './pullRequest'
import { listedSubagents, runningSubagents, toSubagentView, type SubagentView } from './subagents'

/** The status vocabulary of the desktop app. Each one has its own shape, never colour alone. */
export type SessionStatus = 'working' | 'needs' | 'limited' | 'done' | 'error' | 'idle' | 'unknown'

/** One daemon-owned shell as the window shows it. Every view reads this model, not the wire shape. */
export type SessionView = {
  id: string
  /** The daemon's pane number; it only grows, so it is also the creation order. Each machine numbers its own. */
  pane: number
  /** The number the host gave the machine this session lives on; 0 for this computer. */
  machine: number
  /** The machine's name; null for this computer. */
  machineName: string | null
  cwd: string
  /** The current folder with the home folder written as `~`. */
  cwdLabel: string
  repoRoot: string | null
  repoName: string | null
  branch: string | null
  /** The branch at a checkout's root, the folder deeper in (`crates/maitty-core`), or the `~` path outside a repo. */
  title: string
  /** The name you gave the session; null until you rename it. The daemon keeps it for every app. */
  name: string | null
  /** It runs in a linked worktree, as the daemon says for the pane. */
  worktree: boolean
  /** The top folder of the checkout (main or a linked worktree) it works in; null when the daemon did not say. */
  checkout: string | null
  /** Marked with a pin glyph. A pin never reorders the list. */
  pinned: boolean
  /** Lines added and removed in the session's checkout against HEAD; zero outside git. */
  diffAdded: number
  diffRemoved: number
  /** Put away from the project lists and tabs. It keeps running in the daemon. */
  archived: boolean
  /** The daemon no longer lists it, but its pane stays on screen until you close or restart it. */
  ended: boolean
  /** The repo name and folder within it, or the `~` path: what a prompt would show. */
  promptPath: string
  /** What runs in the shell. The daemon reports agents only, so anything else reads as `shell`. */
  process: string
  /** The last prompt the agent in this session was given; empty for a plain shell. */
  lastPrompt: string
  /** The name given in the agent, else the first prompt it was sent. */
  agentTitle?: string
  /** What a stopped agent is asking (the exact command and choices); empty when it is not stopped on a choice. */
  asking: string
  /** The permission prompt the agent's own hook says it is stopped on. */
  ask: PermissionAsk | null
  interrupted: TerminalDetails['interrupted']
  /** A chat a service restart cut mid-reply, waiting for the person to continue it; absent or false otherwise. */
  chatCutOff?: boolean
  /** The agent's own conversation id; null when unknown. */
  agentSession?: string | null
  /** The agent's own hooks have reported in (the daemon's `TermInfo.hooked`); absent for a session that is not a terminal. */
  hooked?: boolean
  /** Why the agent's hooks never report (the daemon's `TermInfo.hook_problem`); null when it found nothing. */
  hookProblem?: { file: string; why: string; repaired: boolean } | null
  /** The effort the agent's own files say it runs at; null when they do not say. */
  agentEffort?: string | null
  /** The model its agent answers with, short; empty when it has not said. */
  agentModel: string
  /** When the status last changed, in milliseconds, as the daemon says; null when it did not say. */
  statusSince: number | null
  /** What set the status, in the daemon's own words (`hook: Stop`); empty when it gave no reason. */
  statusWhy: string
  /** When the daemon tells it to continue after its plan limit, in milliseconds, as the daemon last listed it; null when it was not limited. */
  resumeAt: number | null
  /** When a snooze ends, in milliseconds; null when it is awake or the time has passed (`TermInfo.snoozed_until`). */
  snoozedUntil: number | null
  timeline: TerminalDetails['timeline']
  /** Status reports the daemon refused, oldest first: the status history shows them as ignored. */
  ignoredReports: NonNullable<TerminalDetails['ignored']>
  /** The ports the worktree it runs in was given, in its project's order; empty outside such a worktree. */
  ports: NonNullable<TerminalDetails['ports']>
  usage: TerminalDetails['usage']
  /** The plan limits of its agent, as last reported; empty when it reported none. */
  limits: NonNullable<TerminalDetails['limits']>
  /** The pull request of its branch, as the daemon polls it; null when the branch has none. */
  pr: PullRequest | null
  /** What its agent asked the person to give it with `maiker_request_secret`; empty when it asked for nothing. */
  secretAsk: readonly SecretAsk[]
  /** The checks that ran for its last turns; empty when none did. */
  checks: readonly Check[]
  /** The messages its daemon holds for the working agent, oldest first: each is typed in when a turn ends. */
  queued: readonly string[]
  /** The tasks of the helpers the session asked to start and waits on the person for; empty when it asked for none. */
  helperAsk: readonly string[]
  /** The session whose agent started this one (`TermInfo.started_by`); null when a person did. It may no longer be listed. */
  startedBy: string | null
  /** A helper past its starter's limit: the daemon holds its start for a free slot and reports it working (`TermInfo.waiting_for_slot`). */
  waitingForSlot: boolean
  /** The agent stopped while background work it started still runs, and carries on by itself when that ends: paused, not finished (`TermInfo.waiting_on_background`). */
  waitingOnBackground: boolean
  /** The agent's subagents, in the order its runtime reported them. */
  subagents: SubagentView[]
  /**
   * How many helpers keep the session working after the agent's own turn ended: it is at its prompt and takes a
   * message meanwhile. Zero while the agent itself works, or when nothing runs.
   */
  helpersOnly: number
  status: SessionStatus
  /** The status before the daemon disconnected. */
  lastKnownStatus: SessionStatus | null
  conversation: Conversation
}

/** A secret an agent is waiting for. The value is never here: it only goes from the person to the daemon. */
export type SecretAsk = { id: number; label: string; reason: string }

export const SHELL_PROCESS = 'shell'
const MS_PER_SECOND = 1000

/** What leads the name of a session on another machine, so it is never taken for one here. */
export function machinePrefix(machineName: string | null | undefined): string {
  return machineName ? `${machineLabel(machineName)} · ` : ''
}

/** The agents a person knows by name, as they write them; the process name is how the system writes them. */
const AGENT_NAMES: Readonly<Record<string, string>> = { claude: 'Claude', codex: 'Codex', gemini: 'Gemini', opencode: 'OpenCode' }

/** An agent's name as a person writes it ("Claude", not the process's "claude"); another program keeps its own. */
export function agentLabel(process: string): string {
  return AGENT_NAMES[process.toLowerCase()] ?? process
}

/** What each of the agent's own tools does, as the plain verb a permission ask is said with. */
const ASK_VERB: Readonly<Record<string, string>> = { Bash: 'run', Edit: 'edit', MultiEdit: 'edit', Write: 'write', NotebookEdit: 'edit', Read: 'read', WebFetch: 'open' }

/**
 * A permission ask in plain words: "Wants to run npm test", "Wants to edit src/a.ts". A tool with no plain verb is named,
 * as the agent names it, so nothing is hidden.
 */
export function askWords(ask: Pick<PermissionAsk, 'tool' | 'detail'>): string {
  const verb = ASK_VERB[ask.tool]
  const detail = ask.detail.trim()
  if (verb !== undefined) return detail === '' ? `Wants to ${verb} something` : `Wants to ${verb} ${detail}`
  return detail === '' ? `Wants to use ${ask.tool}` : `Wants to use ${ask.tool}: ${detail}`
}

/** What a row calls a session: the name you gave it, else where it is, led by its machine when it is not this computer. */
export function displayName(session: Pick<SessionView, 'name' | 'title'> & { machineName?: string | null }): string {
  const name = isSplitMark(session.name) ? null : session.name
  const title = name ?? (isSplitMark(session.title) ? 'Terminal' : session.title)
  return `${machinePrefix(session.machineName)}${title}`
}

const SPLIT_MARK = /^Split [0-9a-f]{12}$/

/** Whether a name is the mark a split's shell carries on the daemon (`useSessionSplits`): the app's own, never shown. */
export const isSplitMark = (name: string | null): boolean => name !== null && SPLIT_MARK.test(name)

/** The longest name a session may be given. */
export const MAX_SESSION_NAME_LENGTH = 60

/** The most characters of a prompt a popover shows before it ends the line with an ellipsis. */
const PROMPT_PREVIEW_CHARS = 160

/** A prompt on one line, cut to a readable length. */
export function truncatePrompt(text: string, limit = PROMPT_PREVIEW_CHARS): string {
  // Agents sometimes quote their own markup (`<task-notification>`); a card never shows it.
  const line = text.replace(/<\/?[a-z][\w-]*(?:\s[^>]*)?>/gi, ' ').replace(/\s+/g, ' ').trim()
  return line.length <= limit ? line : `${line.slice(0, limit - 1).trimEnd()}…`
}

/** The programs that are just the user's shell: a session running only one of these reads as "shell". */
const SHELL_PROGRAMS: ReadonlySet<string> = new Set(['sh', 'bash', 'zsh', 'fish', 'dash', 'ksh', 'tcsh', 'csh', 'nu', 'xonsh', 'pwsh', 'powershell', 'cmd'])

/** What a session is using: the agent the daemon detected, else the program running in it, else "shell". */
export function processName(agent: string | null | undefined, program: string | undefined): string {
  if (agent) return agent
  const name = (program ?? '').trim().split(/[\\/]/).at(-1)?.replace(/\.exe$/i, '').replace(/^-/, '').toLowerCase() ?? ''
  return name === '' || SHELL_PROGRAMS.has(name) ? SHELL_PROCESS : name
}
const SEPARATOR = /[\\/]/
// A folder deep in a repo is shown by its last two parts (`crates/maitty-core`).
const TITLE_PARTS = 2

const STATUS_FROM_CONVERSATION: Record<Conversation['status'], SessionStatus> = {
  working: 'working',
  'needs-you': 'needs',
  done: 'done',
  idle: 'idle',
  recovery: 'error',
  unknown: 'unknown',
}

/**
 * When the daemon tells a session stopped by its plan limit to continue, in milliseconds; null when it
 * is not held. The time is the daemon's (`TermInfo.resume_at`) and the window only shows it: nothing
 * else makes a session limited. Only a session the daemon calls idle or done, with no failed command,
 * reads as limited: one that works, asks or failed keeps the status the daemon decided, so a question
 * can still be answered and a failure still shows, and a status that is not known says nothing newer
 * than the list it came from.
 */
function heldUntil(conversation: Conversation, now: number): number | null {
  const resting = conversation.status === 'idle' || conversation.status === 'done'
  if (!resting || conversation.details?.exit != null) return null
  const resumeAt = (conversation.details?.resumeAt ?? 0) * MS_PER_SECOND
  return resumeAt > now ? resumeAt : null
}

/** When the daemon lets a snoozed session back, in milliseconds; null once the time has passed. The daemon owns the snooze and ends it; the window only reads it. */
function snoozedUntilOf(conversation: Conversation, now: number): number | null {
  const until = (conversation.details?.snoozedUntil ?? 0) * MS_PER_SECOND
  return until > now ? until : null
}

/**
 * The daemon's status for a session, with one held by its plan limit shown as limited and a failed
 * last command shown as exited. The daemon sets `exit` (a non-zero code from the shell) and clears it
 * when work starts again, so the window only displays it; a session that is working or needs you
 * shows that instead.
 */
/** The helpers still running once the agent's own turn ended (`TermInfo.own_turn_over`); zero otherwise. */
export function helpersOnly(conversation: Conversation, status: SessionStatus): number {
  if (status !== 'working' || conversation.details?.ownTurnOver !== true) return 0
  return runningSubagents((conversation.details.subagents ?? []).map(toSubagentView)).length
}

/**
 * Whether an errored session has a stop to announce. A chat's daemon says why its agent stopped; one it gives no reason
 * for is only not running, as for a moment after a service restart, or was cut by one, which the chat says itself.
 */
export function hasFault(conversation: Conversation): boolean {
  return conversation.chat === undefined || Boolean(conversation.details?.stopReason)
}

function statusOf(conversation: Conversation, held: boolean): SessionStatus {
  const status = STATUS_FROM_CONVERSATION[conversation.status]
  const failed = conversation.details?.exit != null
  if (failed && (status === 'idle' || status === 'done')) return 'error'
  return held ? 'limited' : status
}

/** The soonest time a limited session continues, in milliseconds; null when none is limited. */
export function nextResumeAt(sessions: readonly Pick<SessionView, 'resumeAt'>[]): number | null {
  const times = sessions.flatMap((session) => (session.resumeAt === null ? [] : [session.resumeAt]))
  return times.length === 0 ? null : Math.min(...times)
}

/**
 * The one word for each status, wherever a session's status is said: its row, its hover card, its notice and what a
 * screen reader hears. `unknown` is a session whose machine or service is out of reach, so its last status is not known
 * to be true.
 */
export const STATUS_WORD: Record<SessionStatus, string> = {
  working: 'working',
  needs: 'needs you',
  limited: 'limited',
  done: 'done',
  error: 'stopped',
  idle: 'idle',
  unknown: 'offline',
}

const CLOCK_DIGITS = 2
const WEEKDAYS = ['Sun', 'Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat']

/**
 * What a limited session's row says, in this computer's time: `limited until 14:05`, or
 * `limited until Thu 14:05` when that is not today, as a weekly limit resets days away.
 */
export function limitedWord(resumeAt: number | null, now: number): string {
  return resumeAt === null ? STATUS_WORD.limited : `${STATUS_WORD.limited} ${untilWord(resumeAt, now)}`
}

/** `until 14:05`, or `until Thu 14:05` when that is not today, in this computer's time. */
export function untilWord(at: number, now: number): string {
  const time = new Date(at)
  const clock = [time.getHours(), time.getMinutes()].map((part) => String(part).padStart(CLOCK_DIGITS, '0')).join(':')
  const today = time.toDateString() === new Date(now).toDateString()
  return `until ${today ? '' : `${WEEKDAYS[time.getDay()] ?? ''} `}${clock}`
}

function trimTrailingSeparator(path: string): string {
  return path.length > 1 ? path.replace(/[\\/]+$/, '') : path
}

/**
 * One spelling for a Windows path, so the same folder always groups together: git writes a
 * worktree's main checkout as `C:/dev/x` while a shell's own folder reads `C:\dev\x`.
 */
function normalizeRoot(path: string): string {
  const drive = /^([A-Za-z]):[\\/]/.exec(path)
  return drive ? `${(drive[1] ?? '').toUpperCase()}${path.slice(1).replaceAll('/', '\\')}` : path
}

function baseName(path: string): string {
  return path.split(SEPARATOR).filter(Boolean).at(-1) ?? path
}

/** `path` with the home folder written as `~`. */
/** The folders `machine`'s running sessions work in, each its checkout or else its folder: a worktree with one in it is in use. */
export function workingFolders(sessions: readonly SessionView[], machine: number): string[] {
  return sessions.filter((each) => each.machine === machine && !each.ended).map((each) => each.checkout ?? each.cwd)
}

export function tildePath(path: string, home: string): string {
  const clean = trimTrailingSeparator(path)
  const homeClean = home ? trimTrailingSeparator(home) : ''
  if (!homeClean) return clean
  if (clean === homeClean) return '~'
  if (clean.startsWith(`${homeClean}/`) || clean.startsWith(`${homeClean}\\`)) return `~${clean.slice(homeClean.length).replaceAll('\\', '/')}`
  return clean
}

/** A detached checkout is named by a short commit (a rebase or a bisect passing through), never a branch. */
const COMMIT_NAME = /^[0-9a-f]{7,40}$/

/**
 * A row's repository, branch and title once a session has shown them, kept while it stays in the same
 * folder. A `git pull` or rebase makes the branch blank or a bare commit for a moment, and a row that
 * follows it jumps; a switch to another branch is real and is followed at once (two chats must not
 * look free to take the same branch).
 */
export function keepLabels(view: SessionView, before: SessionView | undefined): SessionView {
  if (before === undefined || before.repoName === null || before.branch === null || before.cwd !== view.cwd) return view
  if (view.branch !== null && !COMMIT_NAME.test(view.branch)) return view
  return { ...view, repoName: before.repoName, branch: before.branch, title: before.title, promptPath: before.promptPath }
}

export function toSessionView(conversation: Conversation, home: string, now: number = Date.now()): SessionView {
  const cwd = trimTrailingSeparator(conversation.cwd ?? conversation.folder)
  const machineName = conversation.machineName ?? null
  // The home folder written as `~` is this computer's; another machine's paths are shown as they are.
  const homeHere = machineName === null ? home : ''
  const repoName = conversation.repo ?? null
  const repoRoot = repoName === null ? null : normalizeRoot(trimTrailingSeparator(conversation.folder))
  const inside = repoRoot !== null && cwd.length > repoRoot.length ? cwd.slice(repoRoot.length + 1).replaceAll('\\', '/') : ''
  const cwdLabel = tildePath(cwd, homeHere)
  const promptPath = repoName === null ? cwdLabel : inside === '' ? repoName : `${repoName}/${inside}`
  const branch = repoName !== null && conversation.branch && conversation.branch !== 'working tree' ? conversation.branch : null
  // At a checkout's root the row says its branch; deeper in, the folder is what tells sessions apart.
  const title = repoName === null ? cwdLabel : inside === '' ? branch ?? repoName : inside.split('/').slice(-TITLE_PARTS).join('/')
  const resumeAt = heldUntil(conversation, now)
  const status = statusOf(conversation, resumeAt !== null)
  const lastKnown = conversation.lastKnownStatus ? STATUS_FROM_CONVERSATION[conversation.lastKnownStatus] : null
  return {
    id: conversation.id,
    pane: conversation.nativePane ?? terminalOf(conversation.id) ?? 0,
    machine: conversation.machine ?? 0,
    machineName,
    cwd,
    cwdLabel,
    repoRoot,
    repoName,
    branch,
    title,
    name: conversation.named ? conversation.title.trim() || null : null,
    worktree: conversation.linked ?? false,
    checkout: conversation.checkout ?? null,
    pinned: conversation.pinned ?? false,
    diffAdded: conversation.diffAdded ?? 0,
    diffRemoved: conversation.diffRemoved ?? 0,
    archived: conversation.archived ?? false,
    ended: false,
    promptPath,
    process: processName(conversation.agent, conversation.process),
    lastPrompt: (conversation.summary ?? '').trim(),
    agentTitle: (conversation.agentTitle ?? '').trim(),
    asking: conversation.details?.asking ?? '',
    ask: conversation.details?.ask ?? null,
    interrupted: conversation.details?.interrupted ?? null,
    chatCutOff: conversation.details?.chatCutOff ?? false,
    agentSession: conversation.details?.agentSession ?? null,
    ...(conversation.details?.hooked === undefined ? {} : { hooked: conversation.details.hooked }),
    hookProblem: conversation.details?.hookProblem ?? null,
    agentEffort: conversation.details?.agentEffort ?? null,
    agentModel: conversation.details?.agentModel ?? '',
    statusSince: (conversation.details?.since ?? 0) > 0 ? (conversation.details?.since ?? 0) * MS_PER_SECOND : null,
    statusWhy: conversation.details?.statusWhy ?? '',
    resumeAt,
    snoozedUntil: snoozedUntilOf(conversation, now),
    timeline: conversation.details?.timeline ?? [],
    ignoredReports: conversation.details?.ignored ?? [],
    ports: conversation.details?.ports ?? [],
    usage: conversation.details?.usage ?? { context: null, cost: null, tokens: null },
    limits: conversation.details?.limits ?? [],
    pr: conversation.details?.pr ?? null,
    checks: conversation.details?.checks ?? [],
    secretAsk: conversation.details?.secretAsk ?? [],
    queued: conversation.details?.queued ?? [],
    helperAsk: conversation.details?.helperAsk ?? [],
    startedBy: conversation.details?.startedBy ?? null,
    waitingForSlot: conversation.details?.waitingForSlot ?? false,
    waitingOnBackground: conversation.details?.waitingOnBackground ?? false,
    // Which helpers a row lists (`listedSubagents`): not one that finished, nor one that stopped once the turn is over.
    subagents: listedSubagents((conversation.details?.subagents ?? []).map(toSubagentView), status === 'working'),
    helpersOnly: helpersOnly(conversation, status),
    status,
    lastKnownStatus: lastKnown,
    conversation,
  }
}

/**
 * The sessions in the sidebar's order: creation order, which is the daemon's pane number (it only
 * counts up). Status, pin and focus never move a row.
 */
export function inCreationOrder(sessions: readonly SessionView[]): SessionView[] {
  return [...sessions].sort((a, b) => a.pane - b.pane || a.machine - b.machine)
}

/** The folder a row's badge shows: its last segment. */
export function folderNameOf(session: Pick<SessionView, 'repoRoot' | 'cwd'>): string {
  const place = session.repoRoot ?? session.cwd
  return baseName(place)
}

/**
 * Whether a pane's terminal takes keys: not while the service is away, and not while it is paused, since a key typed
 * there would land in front of the resume command Resume types and break it.
 */
export function takesKeys(session: Pick<SessionView, 'interrupted'>, online: boolean): boolean {
  return online && session.interrupted === null
}

/**
 * Whether a pane runs an agent on another machine. Its own image-paste key would make it read that machine's clipboard,
 * so the pane reads this computer's first (`TerminalView`'s `agentElsewhere`). A plain shell or another program there
 * (vim's Ctrl+V) is left alone.
 */
export function agentElsewhere(session: Pick<SessionView, 'machineName' | 'conversation'>): boolean {
  return session.machineName !== null && Boolean(session.conversation.agent)
}
