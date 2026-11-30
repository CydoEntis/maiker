import { CODEX_START_MODES, PICKABLE_MODES } from '@/features/chat/chatMeta'
import { ANSWER_KEYS, CODEX_ANSWER_KEYS } from '@/features/chat/permissionAsk'
import type { ChatAgent, StructuredAgent } from './chatView'

/** Where the composer's slash commands come from, and how Codex's differ. */
export type SlashCommands = {
  /** `agent`: the agent lists its own, in its folder. `window`: a fixed list the window keeps. */
  readonly list: 'agent' | 'window'
  /** A `$` and a name opens the list too, with only the agent's skills. */
  readonly skillsAfterDollar: boolean
  /** A typed command is taken only when its Enter comes a moment after it. */
  readonly enterAfterPause: boolean
}

/** A letter the sidebar's answer buttons send. */
export type SidebarAnswer = 'y' | 'a' | 'n'

export type AgentAbilities = {
  readonly slashCommands: SlashCommands | null
  /** The permission modes the agent can be started in; null where it has none. */
  readonly permissionModes: readonly string[] | null
  /** The daemon can run the agent as a chat with no terminal; otherwise it is a terminal, or a chat over ACP. */
  readonly structuredChat: boolean
  readonly moveToWorktree: boolean
  /**
   * The keys the sidebar and a notification's Allow type. A letter with no key here is never sent. For Claude the
   * sidebar sends `n` and `a` as letters, which its menu ignores, and for Gemini it sends unverified letters;
   * Codex gets only its verified keys.
   */
  readonly sidebarAnswerKeys: Readonly<Partial<Record<SidebarAnswer, string>>>
  /** The sidebar answers only a prompt the daemon marked answerable (its screen matched the verified shape). */
  readonly sidebarNeedsAnswerable: boolean
  /** This computer's daemon lists the agent's saved conversations, and one can be resumed from the New chat page. */
  readonly resumeSaved: boolean
  /** The agent can copy its session up to an earlier message, so a chat forks and rewinds there. */
  readonly forks: boolean
  /** The host can ask the agent which models it offers; otherwise the fixed list stands. */
  readonly discoversModels: boolean
  /** The agent reports what it asks through its own hooks, so its screen is never read for the question. */
  readonly hookedAsks: boolean
  /** The models the host reads from the agent are only its extras, so they are added to the fixed ones instead of replacing them. */
  readonly readModelsAreExtras: boolean
  /** Max effort is offered for a model only where the agent lists it; where the agent lists nothing, Max is withheld. */
  readonly maxEffortNeedsListing: boolean
  /** The agent's model has a reasoning effort the chat can set; Gemini CLI documents none, so its picker shows no effort. */
  readonly takesEffort: boolean
  /** The agent's yolo flag cannot be combined with a permission mode, so a chat started under it takes no mode. */
  readonly yoloExcludesMode: boolean
}

const LETTERS: Readonly<Record<SidebarAnswer, string>> = { y: 'y', a: 'a', n: 'n' }

const NONE: AgentAbilities = {
  slashCommands: null,
  permissionModes: null,
  structuredChat: false,
  moveToWorktree: false,
  sidebarAnswerKeys: LETTERS,
  sidebarNeedsAnswerable: false,
  resumeSaved: false,
  forks: false,
  discoversModels: false,
  hookedAsks: false,
  readModelsAreExtras: false,
  maxEffortNeedsListing: false,
  takesEffort: false,
  yoloExcludesMode: false,
}

const AGENT_ABILITIES: Readonly<Record<ChatAgent, AgentAbilities>> = {
  claude: {
    slashCommands: { list: 'agent', skillsAfterDollar: false, enterAfterPause: true },
    permissionModes: PICKABLE_MODES,
    structuredChat: true,
    moveToWorktree: true,
    sidebarAnswerKeys: { ...LETTERS, y: ANSWER_KEYS.approve },
    sidebarNeedsAnswerable: false,
    resumeSaved: true,
    forks: true,
    discoversModels: true,
    hookedAsks: true,
    readModelsAreExtras: true,
    maxEffortNeedsListing: false,
    takesEffort: true,
    yoloExcludesMode: false,
  },
  codex: {
    slashCommands: { list: 'window', skillsAfterDollar: true, enterAfterPause: true },
    permissionModes: CODEX_START_MODES,
    structuredChat: true,
    moveToWorktree: true,
    // Only the verified keys: `a` may pick "don't ask again" and `n` does nothing on Codex's menus.
    sidebarAnswerKeys: { y: CODEX_ANSWER_KEYS.approve, n: CODEX_ANSWER_KEYS.deny },
    sidebarNeedsAnswerable: true,
    resumeSaved: true,
    forks: false,
    discoversModels: true,
    hookedAsks: false,
    readModelsAreExtras: false,
    maxEffortNeedsListing: true,
    takesEffort: true,
    yoloExcludesMode: true,
  },
  // Nothing about Gemini's permission menu has been run, so no mode switch is claimed.
  gemini: { ...NONE, slashCommands: { list: 'window', skillsAfterDollar: false, enterAfterPause: true } },
}

/**
 * What an agent can do, by the name the daemon reports. The name must match exactly, as the checks this
 * replaces compare it; any other agent, and a plain shell, can do none of it. Pass the raw
 * `session.process` or a `ChatAgent` (already trimmed and lower-cased by `chatAgentOf`), never a
 * display label.
 */
export function abilitiesOf(agent: string | null | undefined): AgentAbilities {
  return agent != null && Object.hasOwn(AGENT_ABILITIES, agent) ? AGENT_ABILITIES[agent as ChatAgent] : NONE
}

/** The abilities only a structured agent has, so the daemon calls behind them take a `StructuredAgent`. */
export type StructuredAbility = 'structuredChat' | 'resumeSaved' | 'discoversModels'

/** Whether the agent has the ability, narrowing it to a `StructuredAgent` for the daemon call behind it. */
export function hasAbility(agent: string, ability: StructuredAbility): agent is StructuredAgent {
  return abilitiesOf(agent)[ability]
}

/**
 * Whether Send now goes into the turn that is running, instead of stopping it. The daemon reports it for each chat it
 * runs, since it depends on the agent's version; with no report (an older daemon) no
 * agent is known to, so the turn is said to be interrupted.
 */
export function steersIntoTurn(reported: boolean | undefined): boolean {
  return reported ?? false
}
