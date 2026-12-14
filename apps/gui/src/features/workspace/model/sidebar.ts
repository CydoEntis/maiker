import { AUTOMATIC_COLOURS, colourChoice, machineColourKey, projectColourKey } from '@/data/colourChoices'
import { markOf, type StatusMarkKind } from '@/lib/statusMark'
import { agentLabel, displayName, folderNameOf, inCreationOrder, isSplitMark, limitedWord, SHELL_PROCESS, type SessionView, STATUS_WORD } from './session'

/**
 * The most urgent first, by the state each is shown as (`markOf`): what needs you, what is working, what finished, then
 * what is idle, which is where a stopped, limited or unreachable session is. Within a rank the sessions keep their
 * creation order, so a row only moves when its state changes.
 */
export const URGENCY: Record<StatusMarkKind, number> = { needs: 0, working: 1, done: 2, idle: 3 }

/** The most urgent of `marks`; idle when there are none. */
export const mostUrgent = (marks: readonly StatusMarkKind[]): StatusMarkKind =>
  marks.reduce<StatusMarkKind>((most, mark) => (URGENCY[mark] < URGENCY[most] ? mark : most), 'idle')

export function byUrgency(sessions: readonly SessionView[]): SessionView[] {
  return inCreationOrder(sessions).sort((a, b) => URGENCY[markOf(a.status)] - URGENCY[markOf(b.status)])
}

/** The project a row names on its second line: the repository's folder, else the folder it is in. */
export function projectOf(session: SessionView): string {
  return session.repoName ?? folderNameOf(session)
}

/** Where a session works: `project / branch`, with `· worktree` when it has a checkout of its own. */
export function placeLine(session: SessionView): string {
  const where = session.branch === null ? projectOf(session) : `${projectOf(session)} / ${session.branch}`
  return session.worktree ? `${where} · worktree` : where
}

/**
 * What a toast about one session says: its name as the sidebar calls it (a shell by its path, which is its name) and, under
 * it, where it works. The second line is left out when it would only say the name again.
 */
export function sessionWords(session: SessionView): { title: string; description?: string } {
  const title = isShell(session) ? displayName(session) : rowTitle(session)
  const place = placeLine(session)
  return place === title ? { title } : { title, description: place }
}

/**
 * The square before a project's name: the colour picked for it, else one chosen from its name so a project is always
 * the same colour. They are CSS variables (`--proj-…`). One set to no colour is grey.
 */
const HASH_SEED = 5381
const HASH_SHIFT = 5
const NO_COLOUR = 'var(--muted)'

function colourOf(key: string, hashed: string): string {
  const choice = colourChoice(key)
  if (choice === 'none') return NO_COLOUR
  if (choice !== undefined) return `var(--proj-${choice})`
  let hash = HASH_SEED
  for (let index = 0; index < hashed.length; index += 1) hash = ((hash << HASH_SHIFT) + hash + hashed.charCodeAt(index)) | 0
  return `var(--proj-${String((Math.abs(hash) % AUTOMATIC_COLOURS) + 1)})`
}

export function projectColor(project: string): string {
  return colourOf(projectColourKey(project), project)
}

/**
 * A remote machine's colour, so its tag in the sidebar and its chip over a pane match. The same colours as projects,
 * hashed with a prefix so a machine and a project of one name need not match.
 */
export function machineColor(machine: string): string {
  return colourOf(machineColourKey(machine), `machine:${machine}`)
}

/**
 * Whether this session has work in it that a closed pane must not take away: it has not ended, and it is an agent,
 * a chat, or a shell with a program running in it. A plain idle shell has none.
 */
export function keepsRunningUnseen(session: SessionView): boolean {
  return !session.ended && !isShell(session)
}

export function isShell(session: Pick<SessionView, 'process'>): boolean {
  return session.process === SHELL_PROCESS
}

/** What a row calls an agent session that has no name and has not been sent a message: nothing in it says more. */
export const NEW_SESSION = 'New session'

const LINE_BREAK = /\r?\n/
const firstLine = (text: string): string => text.split(LINE_BREAK, 1)[0]?.trim() ?? ''

/** An agent session with no name, no prompt and nothing happening: its row reads "New session", quietly. */
export function isFreshSession(session: Pick<SessionView, 'name' | 'conversation' | 'lastPrompt' | 'agentTitle' | 'status'>): boolean {
  return session.name === null && Boolean(session.conversation.agent) && session.status === 'idle' && firstLine(session.lastPrompt) === '' && firstLine(session.agentTitle ?? '') === ''
}

/** Where a title taken from a prompt is cut. */
export const TITLE_LENGTH = 34

function shortened(text: string): string {
  const letters = Array.from(text)
  return letters.length <= TITLE_LENGTH ? text : `${letters.slice(0, TITLE_LENGTH).join('').trimEnd()}…`
}

/** The folder name of the linked worktree a session works in; null in the project's own checkout. */
export function worktreeName(session: Pick<SessionView, 'worktree' | 'checkout' | 'cwd'>): string | null {
  return session.worktree ? folderNameOf({ repoRoot: session.checkout, cwd: session.cwd }) : null
}

/**
 * The second line of a detailed row: what runs in it (for an agent) and where it works, as `Claude · maiker / feat/x ·
 * worktree`. A shell has no agent to name, so it is only where it works.
 */
export function detailLine(session: SessionView): string {
  const agent = session.conversation.agent ? agentLabel(session.process === '' ? session.conversation.agent : session.process) : null
  return agent === null ? placeLine(session) : `${agent} · ${placeLine(session)}`
}

/**
 * What a row and a pane header call a session: the name you gave it, else (for an agent) the start of the first thing it was
 * asked, else its worktree's name, else "New session". Never the repository's name, which two sessions in it would share.
 * A shell is named after the folder it was made in. A program running in a shell (`node`, `vim`) is not a name: it comes
 * and goes with each command, and a title that followed it would change under you.
 */
export function rowTitle(session: SessionView): string {
  if (session.name !== null && !isSplitMark(session.name)) return session.name
  // A paused agent's pane is a shell for now, and keeps the agent's title.
  if (!session.conversation.agent && !session.interrupted) return folderNameOf(session)
  const asked = firstLine(session.agentTitle ?? '') || firstLine(session.lastPrompt)
  if (asked !== '') return shortened(asked)
  return isFreshSession(session) ? NEW_SESSION : worktreeName(session) ?? NEW_SESSION
}

/**
 * What happened to a session that is shown as idle though the daemon says more, as the one line its hover card reads:
 * `limited until 14:05`, `stopped (exit code 1)`, `exited`, `offline`. Empty when its status is one of the four states.
 */
export function happenedLine(session: SessionView, now: number = Date.now()): string {
  if (session.status === 'limited') return limitedWord(session.resumeAt, now)
  if (session.status === 'unknown') return STATUS_WORD.unknown
  if (session.status !== 'error') return ''
  if (isShell(session)) return 'exited'
  const code = session.conversation.details?.exit?.code ?? null
  return code === null ? STATUS_WORD.error : `${STATUS_WORD.error} (exit code ${String(code)})`
}

/**
 * Whether a session is paused on background work it started: it stopped, but carries on by itself when that ends, so it is
 * neither finished nor idle. Only while it is not working and asks nothing: those two say more.
 */
export function isWaitingOnBackground(session: Pick<SessionView, 'status' | 'waitingOnBackground'>): boolean {
  const mark = markOf(session.status)
  return session.waitingOnBackground && mark !== 'working' && mark !== 'needs'
}

/**
 * The state a session is listed and counted as (`markOf`), so only a question the person can answer is under needs you. A
 * session paused on background work is counted as idle: it is not done, and nothing is asked of the person.
 */
export function sectionOf(session: Pick<SessionView, 'status' | 'waitingOnBackground'>): StatusMarkKind {
  return isWaitingOnBackground(session) ? 'idle' : markOf(session.status)
}
