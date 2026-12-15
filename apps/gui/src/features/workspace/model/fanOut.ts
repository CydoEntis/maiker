import { LOCAL_MACHINE } from '@/api/machines'
import { DEFAULT_PICK } from '@/features/agents/agentChoice'
import type { SessionView } from './session'
import type { NewChatRequest } from './startRequest'

/** Most agents one prompt fans out to: more is a bill, not a comparison. */
export const FAN_OUT_MAX = 4
export const FAN_OUT_MIN = 2
/** Words of the prompt a branch name keeps. */
const SLUG_WORDS = 4
const SLUG_MAX_CHARS = 32
/** Where the window keeps its fan-outs, so their comparison is there after a restart. */
const FAN_OUTS_KEY = 'maiker.gui.fan-outs.v1'
const FAN_OUTS_KEPT = 20

/** One prompt given to several agents, each in a worktree of its own, to compare and keep the best. */
export type FanOut = {
  id: string
  prompt: string
  /** The project's folder on this computer. */
  folder: string
  /** Each agent's branch (and so its worktree), in the order they were started. */
  branches: string[]
  /** Unix milliseconds. */
  at: number
}

/** `fan/add-a-dark-mode-1`: words of the prompt a branch name can hold, and the agent's number. */
export function fanOutBranches(prompt: string, count: number, taken: readonly string[] = []): string[] {
  const words = prompt.toLowerCase().match(/[a-z0-9]+/g) ?? []
  let slug = words.slice(0, SLUG_WORDS).join('-').slice(0, SLUG_MAX_CHARS).replace(/-+$/, '')
  if (slug === '') slug = 'try'
  let base = `fan/${slug}`
  for (let n = 2; Array.from({ length: count }, (_, i) => `${base}-${String(i + 1)}`).some((name) => taken.includes(name)); n += 1) base = `fan/${slug}-${String(n)}`
  return Array.from({ length: count }, (_, i) => `${base}-${String(i + 1)}`)
}

type Member = Pick<SessionView, 'id' | 'branch' | 'worktree' | 'checkout' | 'machineName' | 'ended'>

/** The sessions of a fan-out still open, in its branches' order: each agent's, found by its worktree's branch. */
export function membersOf(fan: FanOut, sessions: readonly Member[]): Member[] {
  return fan.branches.flatMap((branch) => sessions.filter((s) => s.worktree && s.machineName === null && !s.ended && s.branch === branch).slice(0, 1))
}

/** Keeping one: the other agents' worktrees, to remove once asked, and their sessions, to close. */
export function othersOf(fan: FanOut, keep: string, sessions: readonly Member[]): { folders: string[]; sessions: string[] } {
  const others = membersOf(fan, sessions).filter((member) => member.id !== keep)
  return { folders: others.flatMap((member) => (member.checkout === null ? [] : [member.checkout])), sessions: others.map((member) => member.id) }
}

function isFanOut(value: unknown): value is FanOut {
  if (typeof value !== 'object' || value === null) return false
  const fan = value as Record<string, unknown>
  return typeof fan.id === 'string' && typeof fan.prompt === 'string' && typeof fan.folder === 'string' && typeof fan.at === 'number'
    && Array.isArray(fan.branches) && fan.branches.every((branch) => typeof branch === 'string')
}

export function readFanOuts(): FanOut[] {
  try {
    const stored: unknown = JSON.parse(localStorage.getItem(FAN_OUTS_KEY) ?? '[]')
    return Array.isArray(stored) ? stored.filter(isFanOut) : []
  } catch (error) {
    console.warn('Ignoring unreadable fan-outs', error)
    return []
  }
}

export function writeFanOuts(fans: readonly FanOut[]): void {
  localStorage.setItem(FAN_OUTS_KEY, JSON.stringify(fans.slice(-FAN_OUTS_KEPT)))
}

/** The agents a fan-out can start: those this window starts with a first prompt on this computer. */
export const FAN_OUT_AGENTS = ['claude', 'codex'] as const
export type FanOutAgent = (typeof FAN_OUT_AGENTS)[number]

/** Each agent's start: the prompt, in a new worktree of its own on its branch, on this computer. */
export function fanOutRequests(folder: string, prompt: string, agents: readonly FanOutAgent[], branches: readonly string[]): NewChatRequest[] {
  return agents.map((agent, i) => ({
    folder, agent, model: DEFAULT_PICK, reasoning: DEFAULT_PICK, mode: 'default', message: prompt,
    branch: { name: branches[i] ?? `fan/try-${String(i + 1)}`, create: true, worktree: true },
    machine: LOCAL_MACHINE, machineName: 'This computer', resume: null,
  }))
}
