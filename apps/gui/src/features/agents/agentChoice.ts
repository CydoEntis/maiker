import type { ChatAgent } from '@/features/workspace/model/chatView'

/** How much the model thinks before it answers. */
export type Reasoning = 'low' | 'medium' | 'high' | 'max'
export const REASONING_LEVELS: readonly Reasoning[] = ['low', 'medium', 'high', 'max']
/** Nothing picked: the chat keeps the effort its agent already uses, and nothing is sent. */
export const DEFAULT_PICK = 'default'
export type ReasoningPick = Reasoning | typeof DEFAULT_PICK
export const REASONING_PICKS: readonly ReasoningPick[] = [DEFAULT_PICK, ...REASONING_LEVELS]

export type ModelOption = {
  readonly id: string
  readonly label: string
  readonly blurb: string
  /** The model the agent runs when none is picked, where its own settings name one. */
  readonly isDefault?: boolean | undefined
  /** The effort levels the model takes, where the agent lists them; absent when it does not say. */
  readonly efforts?: readonly string[] | null | undefined
  /** An earlier model: the menu keeps it under "More models". */
  readonly more?: boolean | undefined
}

/**
 * The models each agent's command line accepts by name, as a fixed list: the daemon does not report
 * them. Claude takes these aliases or a full model id (`claude --model`); an alias follows the newest model of its family
 * (`CLAUDE_MODEL_ALIASES` in maitty-shared, which the terminal app offers too). The rest of the account's models are read from
 * Claude Code and added after these. Codex's models depend on the account and the
 * installed version, so only the account's own default is offered until the daemon can list them.
 * The first of each list is "Default", which sends nothing; the rest run strongest first.
 */
export const KNOWN_MODELS: Readonly<Record<ChatAgent, readonly ModelOption[]>> = {
  claude: [
    { id: DEFAULT_PICK, label: 'Default', blurb: 'Whatever Claude Code picks for your account' },
    { id: 'fable', label: 'Fable', blurb: 'The strongest, for the toughest problems' },
    { id: 'opus', label: 'Opus', blurb: 'The most capable, for hard problems' },
    { id: 'sonnet', label: 'Sonnet', blurb: 'Fast and capable for everyday work' },
    { id: 'haiku', label: 'Haiku', blurb: 'The quickest, for small tasks' },
  ],
  codex: [
    { id: DEFAULT_PICK, label: 'Default', blurb: "Your account's model. Others are listed here once Codex has fetched them" },
  ],
  // The aliases of Gemini CLI's reference (docs/cli/cli-reference.md: `--model` takes auto, pro, flash or flash-lite). Default
  // sends nothing, which is `auto`. Read from that page, not from a running Gemini CLI.
  gemini: [
    { id: DEFAULT_PICK, label: 'Default', blurb: "Gemini CLI's own choice (auto). Picked when the session starts; to change it later, run /model, which opens the terminal" },
    { id: 'pro', label: 'Pro', blurb: 'The most capable, for hard problems' },
    { id: 'flash', label: 'Flash', blurb: 'Fast and capable for everyday work' },
    { id: 'flash-lite', label: 'Flash Lite', blurb: 'The quickest, for small tasks' },
  ],
}

/**
 * The model to start an agent with on another machine: one every install takes by name, else the account's default
 * there. A model read from this computer's agent may not exist on that one.
 */
export function everywhereModel(agent: ChatAgent, model: string): string {
  return KNOWN_MODELS[agent].some((known) => known.id === model) ? model : DEFAULT_PICK
}

/** What a chat will use from its next message on. */
export type AgentChoice = { readonly model: string; readonly reasoning: ReasoningPick }
