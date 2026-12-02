import { inCreationOrder, type SessionView } from './session'

/**
 * A project the person has opened: a folder on one machine. The same folder on two machines is two projects, because
 * each machine has its own checkout. `machineName` is null for this computer, as on `SessionView`.
 */
export type OpenedProject = { readonly machineName: string | null; readonly folder: string }

/**
 * A project with its sessions. `loose` marks a machine's one group that is no project: this computer's sessions in the
 * start folder (Settings), another machine's in its home folder. They belong to no opened project and are never saved
 * as one (`groupByProject`).
 */
export type ProjectSessions = { readonly project: OpenedProject; readonly sessions: readonly SessionView[]; readonly loose?: true }

export type MachineProjects = { readonly machineName: string | null; readonly projects: readonly ProjectSessions[] }

export type ProjectGrouping = {
  /** This computer first, then the other machines by name. A machine with no opened project is not listed. */
  readonly machines: readonly MachineProjects[]
  /**
   * The opened projects after adding the ones a session needed. The same array as the one passed in when nothing was
   * added, so a caller saves only when it differs.
   */
  readonly opened: readonly OpenedProject[]
}

const NONE_KEPT: ReadonlySet<string> = new Set()

export type CloseRefusal = { readonly code: 'sessions-running'; readonly running: readonly SessionView[] }

export type CloseResult =
  | { readonly ok: true; readonly value: readonly OpenedProject[] }
  | { readonly ok: false; readonly error: CloseRefusal }

/** A drive (`C:\`, `c:/`) or a share (`\\server`): such a path is compared the way Windows compares it. */
const WINDOWS_PATH = /^(?:[A-Za-z]:[\\/]|\\\\)/
/** A folder of macOS's own layout: its usual volumes keep a name's case and ignore it when they look one up. */
const MACOS_PATH = /^\/(?:Users|Volumes)(?:\/|$)/
const WINDOWS_SEPARATOR = '\\'
const POSIX_SEPARATOR = '/'
const BARE_DRIVE = /^[A-Za-z]:$/

/**
 * One spelling per folder for comparing, never for showing. macOS ignores case, read from the path itself because a
 * remote folder comes with no system. Windows takes either slash and ignores case, and git writes a main checkout as
 * `C:/dev/x` while a shell reports `C:\dev\x`.
 */
function pathKey(folder: string): string {
  const windows = WINDOWS_PATH.test(folder)
  const separator = windows ? WINDOWS_SEPARATOR : POSIX_SEPARATOR
  const spelled = windows ? folder.replaceAll(POSIX_SEPARATOR, WINDOWS_SEPARATOR).toLowerCase() : MACOS_PATH.test(folder) ? folder.toLowerCase() : folder
  const trimmed = spelled.replace(/[\\/]+$/, '')
  // A root keeps its separator, so `/` and `C:\` still contain what is under them.
  if (trimmed === '' || BARE_DRIVE.test(trimmed)) return `${trimmed}${separator}`
  return trimmed
}

function contains(outer: string, inner: string): boolean {
  if (outer === inner) return true
  const separator = WINDOWS_PATH.test(outer) ? WINDOWS_SEPARATOR : POSIX_SEPARATOR
  return inner.startsWith(outer.endsWith(separator) ? outer : `${outer}${separator}`)
}

/** Machine names are compared without regard to case, as the host registers them (`api/machines.ts`). */
export function sameMachine(a: string | null, b: string | null): boolean {
  return a === null || b === null ? a === b : a.toLowerCase() === b.toLowerCase()
}

export function sameProject(a: OpenedProject, b: OpenedProject): boolean {
  return sameMachine(a.machineName, b.machineName) && pathKey(a.folder) === pathKey(b.folder)
}

/** `path` is `folder` or under it, in any spelling the machine's file system takes for the same folder. */
export function inFolder(folder: string, path: string): boolean {
  return contains(pathKey(folder), pathKey(path))
}

/** `a` and `b` name the same folder, in any spelling the machine's file system takes for it. */
export function samePath(a: string, b: string): boolean {
  return pathKey(a) === pathKey(b)
}

/**
 * The opened project a session belongs to, or the folder that would be opened for it when none fits. A session in git
 * belongs to its repository's main checkout (`repoRoot`, which the daemon gives as the main checkout for a linked
 * worktree too), so every worktree of a repository is one project. Outside git it belongs to the deepest opened folder
 * around its own, else its own folder.
 */
function placeOf(session: SessionView, opened: readonly OpenedProject[]): OpenedProject {
  const own: OpenedProject = { machineName: session.machineName, folder: session.repoRoot ?? session.cwd }
  if (session.repoRoot !== null) return opened.find((project) => sameProject(project, own)) ?? own
  const folder = pathKey(session.cwd)
  let deepest: OpenedProject | null = null
  for (const project of opened) {
    if (!sameMachine(project.machineName, session.machineName) || !contains(pathKey(project.folder), folder)) continue
    if (deepest === null || pathKey(project.folder).length > pathKey(deepest.folder).length) deepest = project
  }
  return deepest ?? own
}

/** `opened` with `project` in it, and the entry that stands for it: the one already there when the folder is open. */
export function openProject(opened: readonly OpenedProject[], project: OpenedProject): { opened: readonly OpenedProject[]; project: OpenedProject } {
  const existing = opened.find((candidate) => sameProject(candidate, project))
  return existing === undefined ? { opened: [...opened, project], project } : { opened, project: existing }
}

/** What another machine's service reads as its home folder: where a session there starts with no project. */
export const REMOTE_HOME = '~'

/**
 * Where each machine's sessions start with no project: this computer's start folder (Settings, '' while it is not
 * known), and each other machine's home folder by its name in lower case, as far as it has said.
 */
export type LooseFolders = { readonly local: string; readonly homes?: ReadonlyMap<string, string> }

/**
 * Where sessions of `machineName` start with no project: this computer's start folder, another machine's home by its
 * path once it said it, else as `REMOTE_HOME`, which no session's folder reads as, so only a kept one is placed there.
 */
export function looseFolderOf(folders: LooseFolders, machineName: string | null): string {
  return machineName === null ? folders.local : folders.homes?.get(machineName.toLowerCase()) ?? REMOTE_HOME
}

/**
 * Whether a session that fits no opened project is one with no project: in its machine's loose folder (`looseFolderOf`),
 * the folder that usually holds every repository, so opening it as a project would gather them all in one; or one that
 * started there (`keptLoose`) and has moved since, since a folder becomes a project only when the person opens it.
 */
function isLoose(session: SessionView, place: OpenedProject, looseFolder: string, keptLoose: ReadonlySet<string>): boolean {
  if (looseFolder === '') return false
  return keptLoose.has(session.id) || samePath(place.folder, looseFolder) || samePath(session.cwd, looseFolder)
}

/**
 * Every session under exactly one project of its machine, adding a project for a session that fits none. Sessions are
 * placed in creation order, so the first session in a new folder decides what is opened for it, whatever order the list
 * came in; each project's sessions are in creation order too. A project with no session stays listed. A session in its
 * machine's loose folder (`looseFolder`: a string is this computer's alone), or one listed loose before that has moved
 * since (`keptLoose`, by id), that no opened project holds opens nothing: it is listed in its machine's one `loose` group,
 * after that machine's projects, which is there only while it has sessions.
 */
export function groupByProject(sessions: readonly SessionView[], saved: readonly OpenedProject[], looseFolder: string | LooseFolders = '', keptLoose: ReadonlySet<string> = NONE_KEPT): ProjectGrouping {
  const folders: LooseFolders = typeof looseFolder === 'string' ? { local: looseFolder } : looseFolder
  let opened = saved
  const placed = new Map<OpenedProject, SessionView[]>()
  const loose = new Map<string | null, SessionView[]>()
  for (const session of inCreationOrder(sessions)) {
    const place = placeOf(session, opened)
    if (!opened.includes(place) && isLoose(session, place, looseFolderOf(folders, session.machineName), keptLoose)) {
      const key = session.machineName?.toLowerCase() ?? null
      loose.set(key, [...(loose.get(key) ?? []), session])
      continue
    }
    const added = openProject(opened, place)
    opened = added.opened
    const members = placed.get(added.project) ?? []
    members.push(session)
    placed.set(added.project, members)
  }
  const machines = new Map<string | null, { machineName: string | null; projects: ProjectSessions[] }>()
  for (const project of opened) {
    const key = project.machineName?.toLowerCase() ?? null
    const machine = machines.get(key) ?? { machineName: project.machineName, projects: [] }
    machine.projects.push({ project, sessions: placed.get(project) ?? [] })
    machines.set(key, machine)
  }
  for (const [key, members] of loose) {
    const machineName = members[0]?.machineName ?? null
    const machine = machines.get(key) ?? { machineName, projects: [] }
    machine.projects.push({ project: { machineName, folder: looseFolderOf(folders, machineName) }, sessions: members, loose: true })
    machines.set(key, machine)
  }
  return { machines: [...machines.values()].sort(byMachine), opened }
}

function byMachine(a: MachineProjects, b: MachineProjects): number {
  if (a.machineName === null || b.machineName === null) return Number(a.machineName !== null) - Number(b.machineName !== null)
  return a.machineName.localeCompare(b.machineName, undefined, { sensitivity: 'base' })
}

/** The sessions of `sessions` that belong to `project`, by the rule `groupByProject` places them with. */
export function sessionsPlacedIn(project: OpenedProject, sessions: readonly SessionView[], opened: readonly OpenedProject[]): readonly SessionView[] {
  return sessions.filter((session) => sameProject(placeOf(session, opened), project))
}

/**
 * `opened` without `project`. Refused while a session that has not ended is in it: closing the project must not hide a
 * running session, and the session would open it again. A project that is not open closes as a no-op.
 */
export function closeProject(opened: readonly OpenedProject[], project: OpenedProject, sessions: readonly SessionView[]): CloseResult {
  const running = sessionsPlacedIn(project, sessions, opened).filter((session) => !session.ended)
  if (running.length > 0) return { ok: false, error: { code: 'sessions-running', running: inCreationOrder(running) } }
  return { ok: true, value: opened.filter((candidate) => !sameProject(candidate, project)) }
}
