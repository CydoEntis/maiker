import { createContext, isValidElement, useSyncExternalStore, type ReactNode } from 'react'

/**
 * The errors this window showed, newest first: what Settings › Problems lists and a report about one of them holds.
 * The parts that draw an error record it here (`components/ui/feedback.tsx`, `lib/toast.ts`), so none is missed. Only the
 * words of the error are kept, never a message.
 */
export type Problem = {
  readonly id: number
  /** When it was last shown, in milliseconds. */
  readonly at: number
  readonly title: string
  readonly reason: string
  /** Short and the same in the window, the app log and, for one the service named, its log. */
  readonly code: string
  /** The machine it happened on, by its number; null for this computer. */
  readonly machine: number | null
  /** How many times it was shown in a row. */
  readonly count: number
}

export type ProblemWords = { title: string; reason: string; machine?: number | null | undefined }

/** The most problems kept. */
export const MAX_PROBLEMS = 100
/** A problem shown again within this is the same one, so a line that stays on screen is one entry. */
export const SAME_PROBLEM_MS = 600_000
const MAX_CHARS = 600
const STORAGE_KEY = 'maiker.gui.problems.v1'
const CODE = /\bE-[0-9A-F]{4}\b/
const HEX = 16
const CODE_DIGITS = 4
// FNV-1a, 32 bit: the same error has the same code wherever it is shown.
const FNV_OFFSET = 0x811c9dc5
const FNV_PRIME = 0x01000193

/** The code in the words, as the service gave it, or one made from them. */
export function problemCode(title: string, reason: string): string {
  const given = CODE.exec(`${title} ${reason}`)
  if (given !== null) return given[0]
  let hash = FNV_OFFSET
  for (const char of `${title}\n${reason}`) hash = Math.imul(hash ^ (char.codePointAt(0) ?? 0), FNV_PRIME) >>> 0
  return `E-${hash.toString(HEX).toUpperCase().padStart(CODE_DIGITS, '0').slice(-CODE_DIGITS)}`
}

/** Whether the words already show the code. */
export const namesItsCode = (words: string): boolean => CODE.test(words)

/** The text a node shows. */
export function textOf(node: ReactNode): string {
  if (typeof node === 'string' || typeof node === 'number') return String(node)
  if (Array.isArray(node)) return node.map((part: ReactNode) => textOf(part)).join('')
  if (isValidElement<{ children?: ReactNode }>(node)) return textOf(node.props.children)
  return ''
}

/** The machine the errors inside are about, for a report to ask its service's log. */
export const ProblemMachineContext = createContext<number | null>(null)

function isProblem(value: unknown): value is Problem {
  const held = value as Partial<Problem> | null
  return typeof held === 'object' && held !== null && typeof held.id === 'number' && typeof held.at === 'number' && typeof held.title === 'string'
    && typeof held.reason === 'string' && typeof held.code === 'string' && typeof held.count === 'number' && (held.machine === null || typeof held.machine === 'number')
}

function readStored(): readonly Problem[] {
  try {
    const value: unknown = JSON.parse(localStorage.getItem(STORAGE_KEY) ?? '[]')
    return Array.isArray(value) ? value.filter(isProblem).slice(0, MAX_PROBLEMS) : []
  } catch {
    return []
  }
}

function writeStored(): void {
  try {
    localStorage.setItem(STORAGE_KEY, JSON.stringify(problems))
  } catch {
    // Without storage the list only lasts this run.
  }
}

let problems: readonly Problem[] = readStored()
let reporting: Problem | null = null
const listeners = new Set<() => void>()
const recorders = new Set<(problem: Problem) => void>()

function publish(): void {
  for (const listener of listeners) listener()
}

const cut = (words: string): string => words.trim().slice(0, MAX_CHARS)

/** Records an error that was shown. */
export function recordProblem({ title, reason, machine = null }: ProblemWords): Problem {
  const words = { title: cut(title), reason: cut(reason), machine, code: problemCode(title, reason) }
  const now = Date.now()
  const again = problems.find((held) => held.title === words.title && held.reason === words.reason && held.machine === machine && now - held.at < SAME_PROBLEM_MS)
  const problem: Problem = again === undefined
    ? { id: Math.max(0, ...problems.map((held) => held.id)) + 1, at: now, count: 1, ...words }
    : { ...again, at: now, count: again.count + 1 }
  problems = [problem, ...problems.filter((held) => held.id !== problem.id)].slice(0, MAX_PROBLEMS)
  writeStored()
  if (again === undefined) for (const recorder of recorders) recorder(problem)
  publish()
  return problem
}

/** Calls `recorder` with each new problem. */
export function onProblem(recorder: (problem: Problem) => void): () => void {
  recorders.add(recorder)
  return () => { recorders.delete(recorder) }
}

export function clearProblems(): void {
  problems = []
  writeStored()
  publish()
}

function subscribe(listener: () => void): () => void {
  listeners.add(listener)
  return () => { listeners.delete(listener) }
}

export const currentProblems = (): readonly Problem[] => problems

export function useProblems(): readonly Problem[] {
  return useSyncExternalStore(subscribe, currentProblems)
}

/** One problem in one line, as the log and a report hold it. */
export function problemLine(problem: Problem): string {
  const times = problem.count > 1 ? ` (shown ${String(problem.count)} times)` : ''
  return `${new Date(problem.at).toISOString()} ${problem.code} ${problem.title}${problem.reason === '' ? '' : `: ${problem.reason}`}${times}`
}

/** Opens the report about an error that is on screen, or about one of the list. */
export function reportProblem(words: ProblemWords | Problem): void {
  reporting = 'id' in words ? words : recordedAs(words) ?? recordProblem(words)
  publish()
}

function recordedAs({ title, reason, machine = null }: ProblemWords): Problem | undefined {
  return problems.find((held) => held.title === cut(title) && held.reason === cut(reason) && held.machine === machine)
}

export function closeReport(): void {
  reporting = null
  publish()
}

/** The problem a report is open about. */
export function useReporting(): Problem | null {
  return useSyncExternalStore(subscribe, () => reporting)
}
