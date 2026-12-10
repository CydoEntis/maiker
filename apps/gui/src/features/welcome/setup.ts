import type { InstallableAgent } from '@/api/agentInstall'

/*
 * The first run's rules, with no React and no host calls: which folder is offered, how the agents are grouped, and what
 * the button saves.
 */

/** The agent programs the setup lists, by the name `agents_installed` finds them under. */
export const SETUP_AGENTS: ReadonlyArray<{ program: string; label: string; detail: string; vendor: string }> = [
  { program: 'claude', vendor: 'Anthropic', label: 'Claude Code', detail: 'Anthropic’s coding agent' },
  { program: 'codex', vendor: 'OpenAI', label: 'Codex', detail: 'OpenAI’s coding agent' },
  { program: 'gemini', vendor: 'Google', label: 'Gemini', detail: 'Google’s coding agent' },
  { program: 'opencode', vendor: 'Open source', label: 'OpenCode', detail: 'Open-source agent for any model' },
  { program: 'cursor-agent', vendor: 'Cursor CLI', label: 'Cursor', detail: 'Cursor’s agent in your terminal' },
]

export type SetupAgent = (typeof SETUP_AGENTS)[number]

export const agentLabel = (program: string): string => SETUP_AGENTS.find((agent) => agent.program === program)?.label ?? program

/** The agents on the desktop shell's install list (src-tauri/src/agent_install.rs). Any other is listed but never offered an Install. */
const INSTALLABLE: readonly string[] = ['claude', 'codex', 'gemini', 'opencode'] satisfies readonly InstallableAgent[]

/** The agent as the installer names it, or null for one the desktop shell has no install for. */
export const installableAgent = (program: string): InstallableAgent | null => (INSTALLABLE.includes(program) ? (program as InstallableAgent) : null)

/** One decision a screen, in this order. */
export const STEPS = ['agents', 'look', 'folder'] as const
export type Step = (typeof STEPS)[number]

/** The mark drawing itself, then the steps. */
export type Stage = 'intro' | Step

/** A folder that was looked into, with the git projects directly inside it. */
export type FolderFound = { path: string; projects: readonly string[] }

/** Why a folder is the one offered: it was saved before, it holds the most git projects, or nothing better was found. */
export type FolderOrigin = 'saved' | 'detected' | 'home'

/**
 * The projects folder to offer: the saved one, else the looked-into folder with the most git projects (the first of
 * equals), else the home folder.
 */
export function detectProjectsFolder(saved: string, home: string, found: readonly FolderFound[]): { path: string; origin: FolderOrigin } {
  if (saved.trim() !== '') return { path: saved.trim(), origin: 'saved' }
  const best = found.reduce<FolderFound | null>((most, folder) => (folder.projects.length > (most?.projects.length ?? 0) ? folder : most), null)
  return best === null ? { path: home, origin: 'home' } : { path: best.path, origin: 'detected' }
}

export const projectCount = (count: number): string => `${String(count)} git project${count === 1 ? '' : 's'}`

/** One agent in the list, with the version the installer reported when it was installed from here. */
export type AgentRow = { agent: SetupAgent; version: string | null }

/**
 * The agents in their two groups, installed first; null while the scan has not answered. An agent installed from here
 * counts as installed whatever the scan said, so it moves up when its install finishes.
 */
export function agentGroups(found: readonly string[] | null, installedHere: Readonly<Record<string, string | null>>): { installed: readonly AgentRow[]; missing: readonly AgentRow[] } | null {
  if (found === null) return null
  const rows = SETUP_AGENTS.map((agent) => ({ agent, version: installedHere[agent.program] ?? null }))
  const here = (row: AgentRow) => row.agent.program in installedHere || found.includes(row.agent.program)
  return { installed: rows.filter(here), missing: rows.filter((row) => !here(row)) }
}

/** What the first run saves. */
export type SetupSettings = { startFolder: string }

/** What the button saves: the folder terminals start in, empty for the home folder, which is what "no folder set" means. */
export function settingsFromSetup(choice: { folder: string; home: string }): SetupSettings {
  const folder = choice.folder.trim()
  return { startFolder: folder === choice.home ? '' : folder }
}
