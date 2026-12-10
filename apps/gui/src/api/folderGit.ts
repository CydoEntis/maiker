import { invoke } from '@tauri-apps/api/core'
import { z } from 'zod'
import { LOCAL_MACHINE } from './machines'
import { taggedAnswers } from './taggedAnswers'

const BranchSchema = z.object({
  /** A local branch's name, or a remote-tracking branch's with its remote in front (`origin/main`). */
  name: z.string(),
  current: z.boolean(),
  /** Unix seconds of its last commit. */
  when: z.number().nullable(),
  /** A remote-tracking branch: what was last fetched, not a branch to commit to. */
  remote: z.boolean(),
})
const WorktreeSchema = z.object({ path: z.string(), branch: z.string().nullable(), main: z.boolean(), when: z.number().nullable() })
const ListingSchema = z.object({
  current: z.string().nullable(),
  branches: z.array(BranchSchema),
  worktrees: z.array(WorktreeSchema),
})
const AnswerSchema = z.object({
  machine: z.number().int(),
  tag: z.number().int(),
  state: z.enum(['branches', 'not-a-repo', 'switched', 'failed']),
  why: z.string().nullable(),
  listing: ListingSchema.nullable(),
  branch: z.string().nullable(),
})

export type FolderBranch = z.infer<typeof BranchSchema>
/** A folder's branches and worktrees: local branches first, then remote-tracking ones, each newest first. */
export type FolderBranchList = z.infer<typeof ListingSchema>

/**
 * How long a machine has to answer. Its daemon gives git fifteen seconds for each of the two commands a checkout
 * of a remote branch runs, and the answer has to cross.
 */
export const FOLDER_GIT_ANSWER_MS = 60_000

const ask = taggedAnswers('folder-git', AnswerSchema)

type Request = 'Branches' | { Switch: { branch: string } } | { Create: { branch: string } } | { CheckoutRemote: { remote_branch: string } }

async function askFolder(machine: number, folder: string, request: Request) {
  const send = (tag: number) => invoke('folder_git', machine === LOCAL_MACHINE ? { folder, request, tag } : { machine, folder, request, tag })
  const answer = await ask(send, FOLDER_GIT_ANSWER_MS, 'The machine did not answer in time')
  if (answer.state === 'failed') throw new Error(answer.why ?? 'Git could not do that')
  return answer
}

/**
 * A folder's local and remote-tracking branches and its worktrees, on a machine (this computer is machine 0), asked
 * of that machine's own daemon. Null when the folder is not in a git repository. Rejects with the machine's own
 * reason when it could not be read (no such folder, git missing) and when a service older than protocol 119 never
 * answers.
 */
export async function loadFolderBranches(machine: number, folder: string): Promise<FolderBranchList | null> {
  const answer = await askFolder(machine, folder, 'Branches')
  return answer.state === 'branches' ? answer.listing : null
}

/** The branches of a listing that can be committed to. */
export function localBranches(list: FolderBranchList): FolderBranch[] {
  return list.branches.filter((branch) => !branch.remote)
}
