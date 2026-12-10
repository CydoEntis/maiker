import { useEffect, useState } from 'react'
import { agentsInstalled } from '@/api/daemon'
import { DEFAULT_PICK, type ReasoningPick } from '@/features/agents/agentChoice'
import { BYPASS_MODE, CODEX_FULL_MODE, PICKABLE_MODES } from '@/features/agents/chatMeta'
import type { ChatAgent } from './chatView'

const MODEL_ID = /^[A-Za-z0-9][A-Za-z0-9._:/[\]-]*$/
const CLAUDE_EFFORT = new Set<ReasoningPick>(['low', 'medium', 'high', 'max'])
const CODEX_EFFORT = new Set<ReasoningPick>(['low', 'medium', 'high', 'max'])
/** What each Codex start mode puts on the launch line: its sandbox and when it asks. Auto is absent: it sends nothing, so the settings Codex has stand. */
const CODEX_MODE_FLAGS: Readonly<Record<string, readonly string[]>> = {
  codexReadOnly: ['--sandbox', 'read-only', '--ask-for-approval', 'on-request'],
  [CODEX_FULL_MODE]: ['--sandbox', 'danger-full-access', '--ask-for-approval', 'never'],
}

/**
 * The flags that put a picked permission mode, model and effort on an agent's launch line (the text after its name,
 * with a leading space, or nothing). Claude: `--model`, `--effort`. Codex: `-m`, and the effort as
 * the `model_reasoning_effort` setting. Gemini: `-m` only. A name that is not plain model-id
 * characters is dropped rather than typed into a shell, and so is any level the agent lacks.
 */
export function launchFlags(agent: ChatAgent, model: string, effort: ReasoningPick, mode = 'default'): string {
  const flags: string[] = []
  if (agent === 'claude' && mode !== 'default' && PICKABLE_MODES.includes(mode)) flags.push('--permission-mode', mode)
  const named = model !== DEFAULT_PICK && MODEL_ID.test(model)
  if (agent === 'claude') {
    if (named) flags.push('--model', model)
    if (CLAUDE_EFFORT.has(effort)) flags.push('--effort', effort)
  } else if (agent === 'codex') {
    flags.push(...(CODEX_MODE_FLAGS[mode] ?? []))
    if (named) flags.push('-m', model)
    if (CODEX_EFFORT.has(effort)) flags.push('-c', `model_reasoning_effort=${effort}`)
  } else if (named) {
    // Gemini CLI: `-m`/`--model` takes an alias or a model name. It documents no effort setting and a mode would need
    // `--approval-mode`, whose only wider choices are not offered (docs/adr/0005).
    flags.push('-m', model)
  }
  return flags.length === 0 ? '' : ` ${flags.join(' ')}`
}

/**
 * Each agent's own flag that starts it without permission prompts: the same as the daemon's `BYPASS_FLAGS`
 * (maitty-settings), which tells from it that a resumed session started this way.
 */
export const BYPASS_FLAG: Readonly<Record<ChatAgent, string>> = {
  claude: '--dangerously-skip-permissions',
  codex: '--dangerously-bypass-approvals-and-sandbox',
  gemini: '--yolo',
}
/** Lets Claude switch to Bypass permissions later (Shift+Tab) when it starts in another mode picked for it. */
const CLAUDE_ALLOW_BYPASS = '--allow-dangerously-skip-permissions'
/** `--permission-mode` and the mode it names. */
const MODE_WORDS = 2

/**
 * The words an agent starts with once Bypass Permissions is taken into account (`on`: its switch). Claude started in a
 * picked mode keeps that mode and may switch to Bypass later; picked in Bypass, or with no mode, it starts in it by its
 * own flag. With the switch off nothing is added, and a picked Bypass mode is dropped, since Claude would refuse it.
 * The flag goes first, as the daemon puts it right after the program: Codex reads it there before `resume`.
 */
export function withBypass(agent: ChatAgent, words: readonly string[], on: boolean): string[] {
  const at = words.indexOf('--permission-mode')
  const picked = at === -1 ? null : words[at + 1]
  const withoutMode = at === -1 ? [...words] : [...words.slice(0, at), ...words.slice(at + MODE_WORDS)]
  if (!on) return picked === BYPASS_MODE ? withoutMode : [...words]
  if (agent !== 'claude' || picked === null) return [BYPASS_FLAG[agent], ...words]
  if (picked === BYPASS_MODE) return [BYPASS_FLAG.claude, ...withoutMode]
  return [CLAUDE_ALLOW_BYPASS, ...words]
}

/** Whether these start words run the agent without permission prompts. */
export function startsBypassed(agent: ChatAgent, words: readonly string[]): boolean {
  return words.includes(BYPASS_FLAG[agent])
}

const MINUTE = 60
const HOUR = 3600
const DAY = 86_400
const WEEK = 604_800
const TWO_WEEKS = 1_209_600
const MS_PER_SECOND = 1000

/** Now as Unix seconds, to measure `ageOf` against. */
export const nowSeconds = (): number => Math.floor(Date.now() / MS_PER_SECOND)

/** "4m", "1h", "1d", "3w": how long ago a Unix time was; empty when unknown. */
export function ageOf(when: number | null, now: number): string {
  if (when === null) return ''
  const seconds = Math.max(0, now - when)
  if (seconds < HOUR) return `${String(Math.max(1, Math.floor(seconds / MINUTE)))}m`
  if (seconds < DAY) return `${String(Math.floor(seconds / HOUR))}h`
  if (seconds < TWO_WEEKS) return `${String(Math.floor(seconds / DAY))}d`
  return `${String(Math.floor(seconds / WEEK))}w`
}

/** Which agent programs are on this computer, or null while that is unknown (or could not be read). */
export function useInstalledAgents(): readonly string[] | null {
  const [installed, setInstalled] = useState<readonly string[] | null>(null)
  useEffect(() => {
    const stop = new AbortController()
    void (async () => {
      try {
        const found = await agentsInstalled()
        if (!stop.signal.aborted) setInstalled(found)
      } catch (error) {
        console.warn('Could not look for the installed agents', error)
      }
    })()
    return () => { stop.abort() }
  }, [])
  return installed
}
