import type { AgentChoice } from '@/features/agents/agentChoice'
import type { ChatAgent } from './chatView'

/**
 * The branch a session starts on when it is not the folder's current one: switch to it, or work in a new worktree of it.
 * With `base`, the worktree is a copy of that branch on a new branch of its own, `name`.
 */
export type BranchChoice = { name: string; create: boolean; worktree: boolean; base?: string }

/**
 * What the window is asked to start when it starts an agent itself (a resumed or reopened session): this agent, model
 * and effort, in this folder, and its first message; `resume` names a saved conversation to continue. `bypass` is this
 * session's Bypass Permissions choice over Settings, and `name` a name for it; without one the first message names it.
 */
export type NewChatRequest = { folder: string; agent: ChatAgent; model: string; reasoning: AgentChoice['reasoning']; mode: string; message: string; branch: BranchChoice | null; machine: number; machineName: string; resume: string | null; name?: string; /** When the saved conversation being resumed was last used (unix seconds). */ lastActive?: number; bypass?: boolean | undefined }

/** How a start is asked for: `background` starts the session without opening it; `onPlaced` hears its id. */
export type NewChatStartOptions = { background?: boolean; /** Told the new session's id once it is in the sidebar (this computer's sessions only). */ onPlaced?: (id: string) => void }
